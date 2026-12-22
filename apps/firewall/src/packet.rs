//! Parsing of the IP packets the kernel hands over (queued packets and log entries carry the
//! network layer header first) and of DNS answers.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

pub const TCP: u8 = 6;
pub const UDP: u8 = 17;
pub const ICMP: u8 = 1;
pub const ICMPV6: u8 = 58;

/// The addresses and ports of one packet. For ICMP echo requests the source port is the echo
/// identifier, which is how the kernel lists ping sockets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flow {
    pub protocol: u8,
    pub source: IpAddr,
    pub source_port: u16,
    pub destination: IpAddr,
    pub destination_port: u16,
}

/// The flow and the transport payload of an IPv4 or IPv6 packet.
pub fn parse(packet: &[u8]) -> Option<(Flow, &[u8])> {
    let (protocol, source, destination, rest) = match packet.first()? >> 4 {
        4 => {
            let header_length = usize::from(packet[0] & 0x0f) * 4;
            if header_length < 20 || packet.len() < header_length {
                return None;
            }
            // A fragment other than the first carries no transport header.
            let fragment_offset = u16::from_be_bytes([packet[6], packet[7]]) & 0x1fff;
            if fragment_offset != 0 {
                return None;
            }
            let source = Ipv4Addr::new(packet[12], packet[13], packet[14], packet[15]);
            let destination = Ipv4Addr::new(packet[16], packet[17], packet[18], packet[19]);
            (
                packet[9],
                IpAddr::V4(source),
                IpAddr::V4(destination),
                &packet[header_length..],
            )
        }
        6 => {
            if packet.len() < 40 {
                return None;
            }
            let source: [u8; 16] = packet[8..24].try_into().ok()?;
            let destination: [u8; 16] = packet[24..40].try_into().ok()?;
            let (protocol, rest) = skip_extensions(packet[6], &packet[40..])?;
            (
                protocol,
                IpAddr::V6(Ipv6Addr::from(source)),
                IpAddr::V6(Ipv6Addr::from(destination)),
                rest,
            )
        }
        _ => return None,
    };
    let (source_port, destination_port, payload) = match protocol {
        TCP => {
            let offset = usize::from(*rest.get(12)? >> 4) * 4;
            if offset < 20 || rest.len() < offset {
                return None;
            }
            (port(rest, 0)?, port(rest, 2)?, &rest[offset..])
        }
        UDP => (port(rest, 0)?, port(rest, 2)?, rest.get(8..)?),
        // Echo request: type 8 (ICMP) or 128 (ICMPv6); the identifier follows the checksum.
        ICMP | ICMPV6 if matches!(rest.first(), Some(8 | 128)) => {
            (port(rest, 4)?, 0, &rest[rest.len()..])
        }
        _ => (0, 0, &rest[rest.len()..]),
    };
    let flow = Flow {
        protocol,
        source,
        source_port,
        destination,
        destination_port,
    };
    Some((flow, payload))
}

fn port(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]))
}

/// Skips IPv6 hop-by-hop, routing and destination options headers.
fn skip_extensions(mut next: u8, mut rest: &[u8]) -> Option<(u8, &[u8])> {
    for _ in 0..8 {
        if !matches!(next, 0 | 43 | 60) {
            return Some((next, rest));
        }
        let length = (usize::from(*rest.get(1)?) + 1) * 8;
        next = *rest.first()?;
        rest = rest.get(length..)?;
    }
    None
}

/// The addresses a DNS answer gave for the name that was asked, with their TTLs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub name: String,
    pub addresses: Vec<(IpAddr, u32)>,
}

/// Reads a DNS answer from a UDP payload, or from a TCP payload holding one whole message.
pub fn dns(flow: &Flow, payload: &[u8]) -> Option<Answer> {
    let message = if flow.protocol == TCP {
        let length = usize::from(port(payload, 0)?);
        payload.get(2..2 + length)?
    } else {
        payload
    };
    let flags = port(message, 2)?;
    let response = flags & 0x8000 != 0;
    let success = flags & 0x000f == 0;
    if !response || !success || port(message, 4)? != 1 {
        return None;
    }
    let answers = port(message, 6)?;
    let (name, mut at) = read_name(message, 12)?;
    // The name reaches Activity and so a terminal; a host name has no other characters.
    if !name.bytes().all(|byte| byte.is_ascii_graphic()) {
        return None;
    }
    at += 4;
    let mut addresses = Vec::new();
    for _ in 0..answers {
        let (_, next) = read_name(message, at)?;
        let kind = port(message, next)?;
        let class = port(message, next + 2)?;
        let ttl = u32::from_be_bytes(message.get(next + 4..next + 8)?.try_into().ok()?);
        let length = usize::from(port(message, next + 8)?);
        let data = message.get(next + 10..next + 10 + length)?;
        at = next + 10 + length;
        if class != 1 {
            continue;
        }
        // Every A and AAAA record of the answer section answers the question, CNAME chains
        // included, so the addresses belong to the asked name.
        match (kind, length) {
            (1, 4) => addresses.push((
                IpAddr::V4(Ipv4Addr::new(data[0], data[1], data[2], data[3])),
                ttl,
            )),
            (28, 16) => {
                let octets: [u8; 16] = data.try_into().ok()?;
                addresses.push((IpAddr::V6(Ipv6Addr::from(octets)), ttl));
            }
            _ => {}
        }
    }
    Some(Answer { name, addresses })
}

/// A lowercase name without the trailing dot and the offset after it, following compression
/// pointers.
fn read_name(message: &[u8], start: usize) -> Option<(String, usize)> {
    let mut name = String::new();
    let mut at = start;
    let mut end = None;
    for _ in 0..128 {
        let length = *message.get(at)?;
        match length {
            0 => {
                return Some((name, end.unwrap_or(at + 1)));
            }
            length if length & 0xc0 == 0xc0 => {
                let pointer =
                    usize::from(u16::from_be_bytes([length & 0x3f, *message.get(at + 1)?]));
                end.get_or_insert(at + 2);
                at = pointer;
            }
            length if length & 0xc0 == 0 => {
                let label = message.get(at + 1..at + 1 + usize::from(length))?;
                if !name.is_empty() {
                    name.push('.');
                }
                name.extend(
                    label
                        .iter()
                        .map(|byte| char::from(byte.to_ascii_lowercase())),
                );
                at += 1 + usize::from(length);
            }
            _ => return None,
        }
    }
    None
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A UDP IPv4 packet from `source:source_port` to `destination:destination_port`.
    pub fn udp4(
        source: [u8; 4],
        source_port: u16,
        destination: [u8; 4],
        destination_port: u16,
        payload: &[u8],
    ) -> Vec<u8> {
        let mut packet = vec![0x45, 0, 0, 0, 0, 0, 0x40, 0, 64, UDP, 0, 0];
        packet.extend(source);
        packet.extend(destination);
        packet.extend(source_port.to_be_bytes());
        packet.extend(destination_port.to_be_bytes());
        packet.extend(
            u16::try_from(8 + payload.len())
                .expect("short")
                .to_be_bytes(),
        );
        packet.extend([0, 0]);
        packet.extend(payload);
        packet
    }

    /// A DNS answer for `name` with a CNAME to a compressed target and the given A records.
    pub fn answer(name: &str, addresses: &[[u8; 4]]) -> Vec<u8> {
        let mut message = vec![
            0x12,
            0x34,
            0x81,
            0x80,
            0,
            1,
            0,
            u8::try_from(addresses.len() + 1).expect("few"),
            0,
            0,
            0,
            0,
        ];
        for label in name.split('.') {
            message.push(u8::try_from(label.len()).expect("label"));
            message.extend(label.as_bytes());
        }
        message.extend([0, 0, 1, 0, 1]);
        // CNAME from the question name (pointer 0xc00c) to "edge" + the question name.
        message.extend([0xc0, 0x0c, 0, 5, 0, 1, 0, 0, 0, 30, 0, 7, 4]);
        message.extend(b"edge");
        message.extend([0xc0, 0x0c]);
        let target = 12 + name.len() + 2 + 4 + 12;
        for address in addresses {
            message.extend([0xc0, u8::try_from(target).expect("short")]);
            message.extend([0, 1, 0, 1, 0, 0, 1, 0x2c, 0, 4]);
            message.extend(address);
        }
        message
    }

    #[test]
    fn reads_udp_flows() {
        let packet = udp4([10, 0, 0, 2], 40000, [192, 0, 2, 1], 443, b"hello");
        let (flow, payload) = parse(&packet).expect("packet");
        assert_eq!(flow.protocol, UDP);
        assert_eq!(flow.source, IpAddr::from([10, 0, 0, 2]));
        assert_eq!((flow.source_port, flow.destination_port), (40000, 443));
        assert_eq!(payload, b"hello");
        assert!(parse(&packet[..10]).is_none());
    }

    #[test]
    fn reads_dns_answers_through_cnames() {
        let packet = udp4(
            [10, 0, 0, 1],
            53,
            [10, 0, 0, 2],
            40000,
            &answer("WWW.Example.com", &[[192, 0, 2, 7], [192, 0, 2, 8]]),
        );
        let (flow, payload) = parse(&packet).expect("packet");
        let answer = dns(&flow, payload).expect("answer");
        assert_eq!(answer.name, "www.example.com");
        assert_eq!(
            answer.addresses,
            [
                (IpAddr::from([192, 0, 2, 7]), 300),
                (IpAddr::from([192, 0, 2, 8]), 300)
            ]
        );
    }

    #[test]
    fn ignores_questions_and_loops() {
        let mut question = answer("example.com", &[]);
        question[2] = 0x01;
        let packet = udp4([10, 0, 0, 1], 53, [10, 0, 0, 2], 40000, &question);
        let (flow, payload) = parse(&packet).expect("packet");
        assert!(dns(&flow, payload).is_none());
        let looping = [0, 0, 0x81, 0x80, 0, 1, 0, 0, 0, 0, 0, 0, 0xc0, 12];
        assert!(dns(&flow, &looping).is_none());
        let escaping = answer("a\x1b[2Jb.example.com", &[[192, 0, 2, 7]]);
        assert!(dns(&flow, &escaping).is_none());
    }
}
