//! Named pipes that only administrators can create and that carry one request and its answer.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HANDLE,
    INVALID_HANDLE_VALUE,
};
use windows::Win32::Security::RevertToSelf;
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAGS_AND_ATTRIBUTES, PIPE_ACCESS_DUPLEX,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, ImpersonateNamedPipeClient,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES,
    PIPE_WAIT, PeekNamedPipe,
};
use windows::Win32::System::RemoteDesktop::{
    ProcessIdToSessionId, WTSClientProtocolType, WTSFreeMemory, WTSQuerySessionInformationW,
};
use windows::core::{HSTRING, PWSTR};

use crate::security::Descriptor;

/// Read, write and wait, without the right to serve the pipe, which plain write access includes.
const USE: u32 = 0x0012_019b;
/// The system, administrators, and people signed in at the computer or through Remote Desktop.
/// Nobody from another computer.
const MEMBERS: &str = "D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;0x12019b;;;IU)";
const SECURITY_IMPERSONATION: u32 = 2 << 16;
const BUFFER: u32 = 64 * 1024;
const PAUSE: Duration = Duration::from_millis(2);

/// One end of a pipe. Reading gives up after the patience runs out.
pub struct Stream {
    file: File,
    deadline: Instant,
}

/// Opens a pipe. The service behind it may act as this user, so only name pipes that
/// administrators create.
pub fn connect(name: &str, patience: Duration) -> io::Result<Stream> {
    let deadline = Instant::now() + patience;
    loop {
        let opened = OpenOptions::new()
            .access_mode(USE)
            .security_qos_flags(SECURITY_IMPERSONATION)
            .open(name);
        match opened {
            Ok(file) => return Ok(Stream { file, deadline }),
            // Every waiting end is taken; the service makes another at once.
            Err(error)
                if error.raw_os_error() == Some(ERROR_PIPE_BUSY.0.cast_signed())
                    && Instant::now() < deadline =>
            {
                std::thread::sleep(PAUSE);
            }
            Err(error) => return Err(error),
        }
    }
}

impl Stream {
    fn handle(&self) -> HANDLE {
        HANDLE(self.file.as_raw_handle())
    }

    /// Bytes that can be read without waiting, or nothing once the other end is gone.
    fn waiting(&self) -> io::Result<Option<u32>> {
        let mut bytes = 0;
        // SAFETY: the handle is open and the out pointer valid for the call.
        match unsafe { PeekNamedPipe(self.handle(), None, 0, None, Some(&mut bytes), None) } {
            Ok(()) => Ok(Some(bytes)),
            Err(error)
                if error.code() == ERROR_BROKEN_PIPE.to_hresult()
                    || error.code() == ERROR_NO_DATA.to_hresult() =>
            {
                Ok(None)
            }
            Err(error) => Err(error.into()),
        }
    }
}

impl Read for Stream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            match self.waiting()? {
                None => return Ok(0),
                Some(0) if Instant::now() >= self.deadline => {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                Some(0) => std::thread::sleep(PAUSE),
                Some(_) => return self.file.read(buffer),
            }
        }
    }
}

impl Write for Stream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.file.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The service's side of a pipe that members may use.
pub struct Listener {
    name: HSTRING,
    descriptor: Descriptor,
    next: File,
}

impl Listener {
    pub fn bind(name: &str) -> io::Result<Self> {
        let name = HSTRING::from(name);
        let descriptor = Descriptor::parse(MEMBERS)?;
        let next = instance(&name, &descriptor, FILE_FLAG_FIRST_PIPE_INSTANCE)?;
        Ok(Self {
            name,
            descriptor,
            next,
        })
    }

    /// Waits for a client. It has `patience` to send its request.
    pub fn accept(&mut self, patience: Duration) -> io::Result<Connection> {
        // SAFETY: the handle is an open pipe that nothing else waits on.
        match unsafe { ConnectNamedPipe(HANDLE(self.next.as_raw_handle()), None) } {
            Ok(()) => {}
            Err(error) if error.code() == ERROR_PIPE_CONNECTED.to_hresult() => {}
            // The client left before it was seen: a new end takes its place below.
            Err(error) if error.code() == ERROR_NO_DATA.to_hresult() => {}
            Err(error) => return Err(error.into()),
        }
        let other = FILE_FLAGS_AND_ATTRIBUTES(0);
        let next = instance(&self.name, &self.descriptor, other)?;
        Ok(Connection {
            stream: Stream {
                file: std::mem::replace(&mut self.next, next),
                deadline: Instant::now() + patience,
            },
        })
    }
}

fn instance(
    name: &HSTRING,
    descriptor: &Descriptor,
    first: FILE_FLAGS_AND_ATTRIBUTES,
) -> io::Result<File> {
    // SAFETY: the name and the descriptor outlive the call.
    let handle = unsafe {
        CreateNamedPipeW(
            name,
            PIPE_ACCESS_DUPLEX | first,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            BUFFER,
            BUFFER,
            0,
            Some(&descriptor.attributes()),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the handle is new, open and owned by nobody else.
    Ok(unsafe { File::from_raw_handle(handle.0) })
}

/// A client of the service.
pub struct Connection {
    pub stream: Stream,
}

impl Connection {
    /// Whether the client runs in the session at the computer's own screen: not in a Remote
    /// Desktop session, and not in the services' session, where SSH logins run too.
    pub fn at_the_computer(&self) -> bool {
        let (mut process, mut session) = (0, 0);
        // SAFETY: the handle is an open pipe and the out pointers are valid for the calls.
        let found = unsafe {
            GetNamedPipeClientProcessId(self.stream.handle(), &mut process)
                .and_then(|()| ProcessIdToSessionId(process, &mut session))
        };
        found.is_ok() && session != 0 && protocol(session) == Some(0)
    }

    /// Does `work` as the client's user. The client must have sent its request already.
    pub fn as_client<T>(&self, work: impl FnOnce() -> T) -> io::Result<T> {
        struct Revert;
        impl Drop for Revert {
            fn drop(&mut self) {
                // SAFETY: the call takes no arguments.
                if unsafe { RevertToSelf() }.is_err() {
                    // This thread would go on as someone else.
                    std::process::abort();
                }
            }
        }
        // SAFETY: the handle is an open pipe.
        unsafe { ImpersonateNamedPipeClient(self.stream.handle()) }?;
        let _revert = Revert;
        Ok(work())
    }
}

/// How a session is shown: 0 on the computer's own screen.
fn protocol(session: u32) -> Option<u16> {
    let mut data = PWSTR::null();
    let mut length = 0;
    // SAFETY: the out pointers are valid for the call.
    unsafe {
        WTSQuerySessionInformationW(None, session, WTSClientProtocolType, &mut data, &mut length)
    }
    .ok()?;
    // SAFETY: Windows returned `length` bytes at `data`, which are ours to free.
    unsafe {
        let protocol = (length >= 2).then(|| data.0.read_unaligned());
        WTSFreeMemory(data.0.cast());
        protocol
    }
}
