//! The two netfilter netlink families the helper listens on: `nfnetlink_queue` (packets that
//! wait for a verdict) and `nfnetlink_log` (blocked attempts for Activity). Netlink and
//! attribute headers are in host byte order, netfilter's own fields in network byte order.

use std::io;
use std::os::fd::{AsRawFd, OwnedFd};

use nix::errno::Errno;
use nix::sys::socket::{
    AddressFamily, MsgFlags, NetlinkAddr, SockFlag, SockProtocol, SockType, bind, recv, send,
    socket,
};

const QUEUE: u8 = 3;
const LOG: u8 = 4;
const REQUEST: u16 = 0x1;
const ACKNOWLEDGE: u16 = 0x4;
const ERROR: u16 = 2;

const QUEUE_PACKET: u8 = 0;
const QUEUE_VERDICT: u8 = 1;
const QUEUE_CONFIG: u8 = 2;
const QUEUE_CONFIG_COMMAND: u16 = 1;
const QUEUE_CONFIG_PARAMS: u16 = 2;
const QUEUE_CONFIG_MASK: u16 = 4;
const QUEUE_CONFIG_FLAGS: u16 = 5;
const QUEUE_PACKET_HEADER: u16 = 1;
const QUEUE_VERDICT_HEADER: u16 = 2;
const QUEUE_PAYLOAD: u16 = 10;
const QUEUE_UID: u16 = 16;
/// Accept packets instead of dropping them when the queue is full.
pub const FAIL_OPEN: u32 = 0x1;
/// Report the socket owner's user and group.
pub const OWNER: u32 = 0x8;

const LOG_CONFIG: u8 = 1;
const LOG_CONFIG_COMMAND: u16 = 1;
const LOG_CONFIG_MODE: u16 = 2;
const LOG_PAYLOAD: u16 = 9;
const LOG_PREFIX: u16 = 10;

const BIND: u8 = 1;
const COPY_PACKET: u8 = 2;

/// One nfnetlink request.
struct Request {
    bytes: Vec<u8>,
}

impl Request {
    fn new(subsystem: u8, kind: u8, resource: u16) -> Self {
        let mut bytes = Vec::with_capacity(64);
        bytes.extend(0u32.to_ne_bytes());
        bytes.extend((u16::from(subsystem) << 8 | u16::from(kind)).to_ne_bytes());
        bytes.extend((REQUEST | ACKNOWLEDGE).to_ne_bytes());
        bytes.extend(0u32.to_ne_bytes());
        bytes.extend(0u32.to_ne_bytes());
        // nfgenmsg: AF_UNSPEC, version 0, resource id.
        bytes.extend([0, 0]);
        bytes.extend(resource.to_be_bytes());
        Self { bytes }
    }

    fn attribute(mut self, kind: u16, payload: &[u8]) -> Self {
        let length = u16::try_from(4 + payload.len()).unwrap_or(u16::MAX);
        self.bytes.extend(length.to_ne_bytes());
        self.bytes.extend(kind.to_ne_bytes());
        self.bytes.extend(payload);
        while !self.bytes.len().is_multiple_of(4) {
            self.bytes.push(0);
        }
        self
    }

    fn finish(mut self) -> Vec<u8> {
        let length = u32::try_from(self.bytes.len()).unwrap_or(u32::MAX);
        self.bytes[..4].copy_from_slice(&length.to_ne_bytes());
        self.bytes
    }
}

/// One nfnetlink message from the kernel: its kind, resource and attributes.
#[derive(Debug, PartialEq, Eq)]
pub struct Message<'a> {
    pub subsystem: u8,
    pub kind: u8,
    pub family: u8,
    attributes: Vec<(u16, &'a [u8])>,
}

impl<'a> Message<'a> {
    fn attribute(&self, kind: u16) -> Option<&'a [u8]> {
        self.attributes
            .iter()
            .find(|(found, _)| *found == kind)
            .map(|(_, payload)| *payload)
    }
}

/// Splits a receive buffer into messages. A netlink error message becomes `Err`; an
/// acknowledgement (error 0) is skipped.
pub fn messages(buffer: &[u8]) -> io::Result<Vec<Message<'_>>> {
    let mut found = Vec::new();
    let mut at = 0;
    while at + 16 <= buffer.len() {
        let length = u32::from_ne_bytes(buffer[at..at + 4].try_into().unwrap_or_default()) as usize;
        if length < 16 || at + length > buffer.len() {
            break;
        }
        let kind = u16::from_ne_bytes([buffer[at + 4], buffer[at + 5]]);
        let body = &buffer[at + 16..at + length];
        at += length.next_multiple_of(4);
        if kind == ERROR {
            let code = body.get(..4).map_or(0, |code| {
                i32::from_ne_bytes(code.try_into().unwrap_or_default())
            });
            if code != 0 {
                return Err(io::Error::from_raw_os_error(-code));
            }
            continue;
        }
        if body.len() < 4 {
            continue;
        }
        let mut attributes = Vec::new();
        let mut cursor = 4;
        while cursor + 4 <= body.len() {
            let size = usize::from(u16::from_ne_bytes([body[cursor], body[cursor + 1]]));
            let attribute = u16::from_ne_bytes([body[cursor + 2], body[cursor + 3]]) & 0x3fff;
            if size < 4 || cursor + size > body.len() {
                break;
            }
            attributes.push((attribute, &body[cursor + 4..cursor + size]));
            cursor += size.next_multiple_of(4);
        }
        found.push(Message {
            subsystem: (kind >> 8) as u8,
            kind: kind as u8,
            family: body[0],
            attributes,
        });
    }
    Ok(found)
}

struct Socket {
    descriptor: OwnedFd,
    buffer: Vec<u8>,
}

impl Socket {
    fn open() -> io::Result<Self> {
        let descriptor = socket(
            AddressFamily::Netlink,
            SockType::Raw,
            SockFlag::SOCK_CLOEXEC,
            SockProtocol::NetlinkNetFilter,
        )?;
        bind(descriptor.as_raw_fd(), &NetlinkAddr::new(0, 0))?;
        Ok(Self {
            descriptor,
            buffer: vec![0; 0x20000],
        })
    }

    /// Sends a request and waits for its acknowledgement.
    fn request(&mut self, request: Request) -> io::Result<()> {
        send(
            self.descriptor.as_raw_fd(),
            &request.finish(),
            MsgFlags::empty(),
        )?;
        let length = recv(
            self.descriptor.as_raw_fd(),
            &mut self.buffer,
            MsgFlags::empty(),
        )?;
        messages(&self.buffer[..length]).map(drop)
    }

    /// Receives the next batch of messages; an overrun (`ENOBUFS`) just loses packets.
    fn receive(&mut self) -> io::Result<&[u8]> {
        loop {
            match recv(
                self.descriptor.as_raw_fd(),
                &mut self.buffer,
                MsgFlags::empty(),
            ) {
                Ok(length) => return Ok(&self.buffer[..length]),
                Err(Errno::ENOBUFS | Errno::EINTR) => {}
                Err(error) => return Err(error.into()),
            }
        }
    }
}

/// A queued packet.
#[derive(Debug, PartialEq, Eq)]
pub struct Queued {
    pub id: u32,
    pub uid: Option<u32>,
    pub payload: Vec<u8>,
}

/// A bound NFQUEUE.
pub struct Queue {
    socket: Socket,
    number: u16,
}

impl Queue {
    pub fn open(number: u16, copy: u32, flags: u32) -> io::Result<Self> {
        let mut socket = Socket::open()?;
        socket.request(
            Request::new(QUEUE, QUEUE_CONFIG, number)
                .attribute(QUEUE_CONFIG_COMMAND, &[BIND, 0, 0, 0]),
        )?;
        let mut params = copy.to_be_bytes().to_vec();
        params.push(COPY_PACKET);
        socket.request(
            Request::new(QUEUE, QUEUE_CONFIG, number)
                .attribute(QUEUE_CONFIG_PARAMS, &params)
                .attribute(QUEUE_CONFIG_FLAGS, &flags.to_be_bytes())
                .attribute(QUEUE_CONFIG_MASK, &flags.to_be_bytes()),
        )?;
        Ok(Self { socket, number })
    }

    pub fn receive(&mut self) -> io::Result<Vec<Queued>> {
        packets(self.socket.receive()?)
    }

    pub fn verdict(&mut self, id: u32, accept: bool) -> io::Result<()> {
        let mut header = u32::from(accept).to_be_bytes().to_vec();
        header.extend(id.to_be_bytes());
        let request = Request::new(QUEUE, QUEUE_VERDICT, self.number)
            .attribute(QUEUE_VERDICT_HEADER, &header);
        // Verdicts are not acknowledged, so no reply is read.
        let mut bytes = request.finish();
        let flags = REQUEST.to_ne_bytes();
        bytes[6..8].copy_from_slice(&flags);
        send(
            self.socket.descriptor.as_raw_fd(),
            &bytes,
            MsgFlags::empty(),
        )?;
        Ok(())
    }
}

/// The queued packets of a receive buffer. The kernel drops a waiting packet when its interface
/// goes away and answers the verdict for it with `ENOENT`, which is no reason to stop.
fn packets(buffer: &[u8]) -> io::Result<Vec<Queued>> {
    match messages(buffer) {
        Ok(messages) => Ok(messages.iter().filter_map(queued).collect()),
        Err(error) if error.raw_os_error() == Some(Errno::ENOENT as i32) => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

pub fn queued(message: &Message<'_>) -> Option<Queued> {
    if message.subsystem != QUEUE || message.kind != QUEUE_PACKET {
        return None;
    }
    let header = message.attribute(QUEUE_PACKET_HEADER)?;
    let id = u32::from_be_bytes(header.get(..4)?.try_into().ok()?);
    let uid = message
        .attribute(QUEUE_UID)
        .and_then(|uid| uid.try_into().ok())
        .map(u32::from_be_bytes);
    let payload = message
        .attribute(QUEUE_PAYLOAD)
        .unwrap_or_default()
        .to_vec();
    Some(Queued { id, uid, payload })
}

/// A logged packet.
#[derive(Debug, PartialEq, Eq)]
pub struct Logged {
    pub prefix: String,
    pub payload: Vec<u8>,
}

/// A bound NFLOG group.
pub struct Log {
    socket: Socket,
}

impl Log {
    pub fn open(group: u16, copy: u32) -> io::Result<Self> {
        let mut socket = Socket::open()?;
        socket
            .request(Request::new(LOG, LOG_CONFIG, group).attribute(LOG_CONFIG_COMMAND, &[BIND]))?;
        let mut mode = copy.to_be_bytes().to_vec();
        mode.extend([COPY_PACKET, 0]);
        socket.request(Request::new(LOG, LOG_CONFIG, group).attribute(LOG_CONFIG_MODE, &mode))?;
        Ok(Self { socket })
    }

    pub fn receive(&mut self) -> io::Result<Vec<Logged>> {
        let buffer = self.socket.receive()?;
        Ok(messages(buffer)?.iter().filter_map(logged).collect())
    }
}

pub fn logged(message: &Message<'_>) -> Option<Logged> {
    if message.subsystem != LOG || message.kind != 0 {
        return None;
    }
    let prefix = message.attribute(LOG_PREFIX)?;
    let prefix = prefix.split(|byte| *byte == 0).next().unwrap_or_default();
    Some(Logged {
        prefix: String::from_utf8_lossy(prefix).into_owned(),
        payload: message.attribute(LOG_PAYLOAD).unwrap_or_default().to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A kernel message built the way the kernel builds it.
    fn kernel(subsystem: u8, kind: u8, attributes: &[(u16, &[u8])]) -> Vec<u8> {
        let mut request = Request::new(subsystem, kind, 0);
        request.bytes[16] = 2;
        for (kind, payload) in attributes {
            request = request.attribute(*kind, payload);
        }
        request.finish()
    }

    #[test]
    fn requests_have_lengths_and_padding() {
        let bytes = Request::new(QUEUE, QUEUE_CONFIG, 7)
            .attribute(QUEUE_CONFIG_COMMAND, &[BIND, 0, 2])
            .finish();
        assert_eq!(bytes.len(), 16 + 4 + 8);
        assert_eq!(u32::from_ne_bytes(bytes[..4].try_into().expect("four")), 28);
        assert_eq!(u16::from_ne_bytes([bytes[4], bytes[5]]), 0x0302);
        assert_eq!(&bytes[18..20], &7u16.to_be_bytes());
        assert_eq!(u16::from_ne_bytes([bytes[20], bytes[21]]), 7);
    }

    #[test]
    fn reads_queued_packets() {
        let mut header = 42u32.to_be_bytes().to_vec();
        header.extend([0x08, 0x00, 3]);
        let first = kernel(
            QUEUE,
            QUEUE_PACKET,
            &[
                (QUEUE_PACKET_HEADER, &header),
                (QUEUE_UID, &1000u32.to_be_bytes()),
                (QUEUE_PAYLOAD, b"\x45abc"),
            ],
        );
        let mut buffer = first.clone();
        buffer.extend(kernel(
            QUEUE,
            QUEUE_PACKET,
            &[(QUEUE_PACKET_HEADER, &header)],
        ));
        let found: Vec<Queued> = messages(&buffer)
            .expect("messages")
            .iter()
            .filter_map(queued)
            .collect();
        assert_eq!(
            found[0],
            Queued {
                id: 42,
                uid: Some(1000),
                payload: b"\x45abc".to_vec()
            }
        );
        assert_eq!(found[1].uid, None);
        assert_eq!(messages(&buffer).expect("messages")[0].family, 2);
    }

    #[test]
    fn reads_log_prefixes_and_errors() {
        let message = kernel(
            LOG,
            0,
            &[(LOG_PREFIX, b"ztnet 3 sites\0"), (LOG_PAYLOAD, b"\x45")],
        );
        let found: Vec<Logged> = messages(&message)
            .expect("messages")
            .iter()
            .filter_map(logged)
            .collect();
        assert_eq!(
            found,
            [Logged {
                prefix: "ztnet 3 sites".into(),
                payload: b"\x45".to_vec()
            }]
        );

        let mut error = 36u32.to_ne_bytes().to_vec();
        error.extend(ERROR.to_ne_bytes());
        error.extend([0; 10]);
        error.extend((-1i32).to_ne_bytes());
        error.extend([0; 16]);
        assert_eq!(messages(&error).expect_err("error").raw_os_error(), Some(1));
        assert!(packets(&error).is_err());
        error[16..20].copy_from_slice(&(-(Errno::ENOENT as i32)).to_ne_bytes());
        assert_eq!(packets(&error).expect("a verdict that came too late"), []);
    }
}
