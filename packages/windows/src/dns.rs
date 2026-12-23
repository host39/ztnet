//! The answers Windows' DNS client gives to programs, from the events it writes for tracing.

use std::io;
use std::net::IpAddr;

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_WMI_INSTANCE_NOT_FOUND};
use windows::Win32::System::Diagnostics::Etw::{
    CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, EVENT_CONTROL_CODE_ENABLE_PROVIDER,
    EVENT_RECORD, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_LOGFILEW, EVENT_TRACE_LOGFILEW_0,
    EVENT_TRACE_LOGFILEW_1, EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE, EnableTraceEx2,
    OpenTraceW, PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_REAL_TIME, ProcessTrace,
    StartTraceW, TRACE_LEVEL_VERBOSE, WNODE_FLAG_TRACED_GUID,
};
use windows::core::{GUID, HSTRING, PWSTR};

use crate::security::check;

const DNS_CLIENT: GUID = GUID::from_u128(0x1c95126e_7eea_49a9_a3fe_a378b03ddb4d);
const SESSION: &str = "ZTNET DNS";
/// The flush timer counts milliseconds.
const MILLISECONDS: u32 = 0x10;
/// How long an answer may wait before it is delivered. A program connects right after it.
const FLUSH: u32 = 1;
/// A query completed, an answer came from the cache, an answer came from a server.
const ANSWERS: [u16; 3] = [3008, 3018, 3020];
/// The numbers between the name and the answer in each of them.
const NUMBERS: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DnsAnswer {
    pub name: String,
    pub addresses: Vec<IpAddr>,
}

#[repr(C)]
struct Properties {
    head: EVENT_TRACE_PROPERTIES,
    name: [u16; 64],
}

impl Properties {
    fn new() -> Self {
        let mut properties = Self {
            head: EVENT_TRACE_PROPERTIES::default(),
            name: [0; 64],
        };
        let head = &mut properties.head;
        head.Wnode.BufferSize = size_of::<Self>() as u32;
        head.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        // Times in the unit of QueryPerformanceCounter; nothing reads them.
        head.Wnode.ClientContext = 1;
        head.BufferSize = 64;
        head.LogFileMode = EVENT_TRACE_REAL_TIME_MODE | MILLISECONDS;
        head.FlushTimer = FLUSH;
        head.LoggerNameOffset = std::mem::offset_of!(Self, name) as u32;
        properties
    }
}

/// Calls `tell` for every answer. Returns only when Windows ends the trace.
pub fn watch_dns(mut tell: impl FnMut(DnsAnswer)) -> io::Result<()> {
    let name = HSTRING::from(SESSION);
    let mut session = CONTROLTRACE_HANDLE::default();
    let mut start = || {
        let mut properties = Properties::new();
        // SAFETY: the properties have room for the name behind them, as their size says.
        unsafe { StartTraceW(&mut session, &name, &mut properties.head) }
    };
    let mut started = start();
    if started == ERROR_ALREADY_EXISTS {
        // A trace outlives the program that crashed.
        let mut properties = Properties::new();
        // SAFETY: as above.
        let stopped = unsafe {
            ControlTraceW(
                CONTROLTRACE_HANDLE::default(),
                &name,
                &mut properties.head,
                EVENT_TRACE_CONTROL_STOP,
            )
        };
        if stopped != ERROR_WMI_INSTANCE_NOT_FOUND {
            check(stopped)?;
        }
        started = start();
    }
    check(started)?;
    // SAFETY: the session is open and the provider is a constant.
    check(unsafe {
        EnableTraceEx2(
            session,
            &DNS_CLIENT,
            EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
            TRACE_LEVEL_VERBOSE as u8,
            0,
            0,
            0,
            None,
        )
    })?;
    let mut tell: &mut dyn FnMut(DnsAnswer) = &mut tell;
    let mut session_name: Vec<u16> = SESSION.encode_utf16().chain([0]).collect();
    let mut source = EVENT_TRACE_LOGFILEW {
        LoggerName: PWSTR(session_name.as_mut_ptr()),
        Anonymous1: EVENT_TRACE_LOGFILEW_0 {
            ProcessTraceMode: PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD,
        },
        Anonymous2: EVENT_TRACE_LOGFILEW_1 {
            EventRecordCallback: Some(record),
        },
        Context: (&raw mut tell).cast(),
        ..Default::default()
    };
    // SAFETY: the callback runs only inside ProcessTrace below, while `tell` is alive.
    unsafe {
        let trace = OpenTraceW(&mut source);
        if trace.Value == u64::MAX {
            return Err(io::Error::last_os_error());
        }
        let result = ProcessTrace(&[trace], None, None);
        let _ = CloseTrace(trace);
        check(result)
    }
}

/// # Safety
///
/// Windows calls it with a valid event that carries the context given at the start.
unsafe extern "system" fn record(event: *mut EVENT_RECORD) {
    // SAFETY: as above; the event's data is `UserDataLength` bytes long.
    let (id, data, tell) = unsafe {
        let event = &*event;
        if event.UserData.is_null() || event.UserContext.is_null() {
            return;
        }
        (
            event.EventHeader.EventDescriptor.Id,
            std::slice::from_raw_parts(
                event.UserData.cast_const().cast::<u8>(),
                usize::from(event.UserDataLength),
            ),
            &mut *event.UserContext.cast::<&mut dyn FnMut(DnsAnswer)>(),
        )
    };
    if ANSWERS.contains(&id)
        && let Some(answer) = parse(data)
    {
        tell(answer);
    }
}

/// The name, the numbers and the answer of an event.
fn parse(data: &[u8]) -> Option<DnsAnswer> {
    let (name, rest) = text(data)?;
    let (results, _) = text(rest.get(NUMBERS..)?)?;
    let addresses = addresses(&results);
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    // The name reaches Activity and so a terminal; a host name has no other characters.
    if addresses.is_empty() || !name.bytes().all(|byte| byte.is_ascii_graphic()) {
        return None;
    }
    Some(DnsAnswer { name, addresses })
}

/// UTF-16 up to its zero, and what follows.
fn text(data: &[u8]) -> Option<(String, &[u8])> {
    let units: Vec<u16> = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|unit| u16::from_le_bytes(*unit))
        .take_while(|unit| *unit != 0)
        .collect();
    let rest = data.get(units.len() * 2 + 2..)?;
    Some((String::from_utf16_lossy(&units), rest))
}

/// `type:  5 edge.example.com;::ffff:192.0.2.7;2001:db8::7;` holds an alias and two addresses.
fn addresses(results: &str) -> Vec<IpAddr> {
    results
        .split(';')
        .filter_map(|result| result.trim().parse::<IpAddr>().ok())
        .map(|address| address.to_canonical())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_an_answer() {
        let wide = |text: &str| -> Vec<u8> {
            text.encode_utf16()
                .chain([0])
                .flat_map(u16::to_le_bytes)
                .collect()
        };
        let mut data = wide("WWW.Example.com");
        data.extend([0; NUMBERS]);
        data.extend(wide(
            "type:  5 edge.example.com;::ffff:192.0.2.7;2001:db8::7;",
        ));
        let answer = parse(&data).expect("answer");
        assert_eq!(answer.name, "www.example.com");
        assert_eq!(
            answer.addresses,
            [
                IpAddr::from([192, 0, 2, 7]),
                "2001:db8::7".parse::<IpAddr>().expect("address"),
            ]
        );
        assert!(parse(&data[..20]).is_none());
    }
}
