//! The Mac: no service and no firewall. The app runs `ztnet`, which is next to it in the bundle,
//! once for each request, and one more that pauses the network on trusted networks.

use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::thread;
use std::time::Duration;

pub const NOT_ALLOWED: &str =
    "macOS does not let ZTNET start its own ztnet command. Install the app again.";

/// How long to wait before starting `ztnet watch` again.
const AGAIN: Duration = Duration::from_secs(10);

/// One `ztnet desktop`, spoken to over its standard input and output.
pub struct Helper {
    child: Child,
    input: ChildStdin,
    output: ChildStdout,
}

impl Read for Helper {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.output.read(buffer)
    }
}

impl Write for Helper {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.input.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.input.flush()
    }
}

/// It has answered, or never will.
impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn ztnet(command: &str) -> io::Result<Command> {
    let mut ztnet = Command::new(std::env::current_exe()?.with_file_name("ztnet"));
    ztnet
        .arg(command)
        .stdin(Stdio::piped())
        .stderr(Stdio::null());
    Ok(ztnet)
}

/// `ztnet` itself gives up on a Tailscale that does not answer.
pub fn network(_patience: Duration) -> io::Result<Helper> {
    let mut child = ztnet("desktop")?.stdout(Stdio::piped()).spawn()?;
    match (child.stdin.take(), child.stdout.take()) {
        (Some(input), Some(output)) => Ok(Helper {
            child,
            input,
            output,
        }),
        _ => Err(io::ErrorKind::BrokenPipe.into()),
    }
}

/// Keeps `ztnet watch` running. It ends with the app, whose end closes its standard input.
pub fn follow_networks() {
    thread::spawn(|| {
        loop {
            let started = ztnet("watch").and_then(|mut watch| watch.stdout(Stdio::null()).spawn());
            if let Ok(mut watch) = started {
                // `wait` would close it.
                let _open = watch.stdin.take();
                let _ = watch.wait();
            }
            thread::sleep(AGAIN);
        }
    });
}

/// How to write a file that only the member reads.
pub fn private_file() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true).mode(0o600);
    options
}
