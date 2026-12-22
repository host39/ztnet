// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

package firewall

import (
	"encoding/binary"
	"net/netip"
)

// IP protocol numbers the filter reads.
const (
	protoICMP   = 1
	protoTCP    = 6
	protoUDP    = 17
	protoICMPv6 = 58
)

// packet is what the filter reads from an IP packet.
type packet struct {
	proto    uint8
	src, dst netip.Addr
	// sport and dport are zero for anything but TCP and UDP, and for
	// fragments after the first.
	sport, dport uint16
	// payload is the TCP or UDP payload when the packet holds it.
	payload []byte
	// fragment identifies the datagram of a fragmented packet; later is
	// true for fragments after the first.
	fragment uint32
	fragged  bool
	later    bool
	// tcpFlags of a TCP segment.
	tcpFlags uint8
}

const (
	tcpFIN = 0x01
	tcpSYN = 0x02
	tcpRST = 0x04
	tcpACK = 0x10
)

// parse reads an IPv4 or IPv6 packet. It returns false for anything it
// cannot read, which the filter drops.
func parse(b []byte) (packet, bool) {
	if len(b) < 1 {
		return packet{}, false
	}
	switch b[0] >> 4 {
	case 4:
		return parse4(b)
	case 6:
		return parse6(b)
	}
	return packet{}, false
}

func parse4(b []byte) (packet, bool) {
	if len(b) < 20 {
		return packet{}, false
	}
	headerLen := int(b[0]&0x0f) * 4
	total := int(binary.BigEndian.Uint16(b[2:4]))
	if headerLen < 20 || total < headerLen || len(b) < total {
		return packet{}, false
	}
	b = b[:total]
	p := packet{
		proto: b[9],
		src:   netip.AddrFrom4([4]byte(b[12:16])),
		dst:   netip.AddrFrom4([4]byte(b[16:20])),
	}
	flags := binary.BigEndian.Uint16(b[6:8])
	offset := flags & 0x1fff
	more := flags&0x2000 != 0
	if offset != 0 || more {
		p.fragged = true
		p.fragment = uint32(binary.BigEndian.Uint16(b[4:6]))
		p.later = offset != 0
	}
	if !p.later {
		p.transport(b[headerLen:])
	}
	return p, true
}

func parse6(b []byte) (packet, bool) {
	if len(b) < 40 {
		return packet{}, false
	}
	total := 40 + int(binary.BigEndian.Uint16(b[4:6]))
	if len(b) < total {
		return packet{}, false
	}
	b = b[:total]
	p := packet{
		src: netip.AddrFrom16([16]byte(b[8:24])),
		dst: netip.AddrFrom16([16]byte(b[24:40])),
	}
	next, rest := b[6], b[40:]
	for {
		switch next {
		case 0, 43, 60: // hop-by-hop, routing, destination options
			if len(rest) < 8 {
				return packet{}, false
			}
			size := (int(rest[1]) + 1) * 8
			if len(rest) < size {
				return packet{}, false
			}
			next, rest = rest[0], rest[size:]
			continue
		case 44: // fragment
			if len(rest) < 8 {
				return packet{}, false
			}
			p.fragged = true
			p.fragment = binary.BigEndian.Uint32(rest[4:8])
			p.later = binary.BigEndian.Uint16(rest[2:4])&0xfff8 != 0
			next, rest = rest[0], rest[8:]
			if p.later {
				p.proto = next
				return p, true
			}
			continue
		}
		break
	}
	p.proto = next
	p.transport(rest)
	return p, true
}

func (p *packet) transport(b []byte) {
	switch p.proto {
	case protoTCP:
		if len(b) < 20 {
			return
		}
		p.sport = binary.BigEndian.Uint16(b[0:2])
		p.dport = binary.BigEndian.Uint16(b[2:4])
		p.tcpFlags = b[13]
		offset := int(b[12]>>4) * 4
		if offset >= 20 && offset <= len(b) {
			p.payload = b[offset:]
		}
	case protoUDP:
		if len(b) < 8 {
			return
		}
		p.sport = binary.BigEndian.Uint16(b[0:2])
		p.dport = binary.BigEndian.Uint16(b[2:4])
		p.payload = b[8:]
	}
}

// flow identifies a connection from the app's side.
type flow struct {
	proto    uint8
	src, dst netip.AddrPort
}

func (p packet) flow() flow {
	return flow{proto: p.proto, src: netip.AddrPortFrom(p.src, p.sport), dst: netip.AddrPortFrom(p.dst, p.dport)}
}

// reply is the flow of a packet going back to the app.
func (p packet) reply() flow {
	return flow{proto: p.proto, src: netip.AddrPortFrom(p.dst, p.dport), dst: netip.AddrPortFrom(p.src, p.sport)}
}

// fragKey identifies a fragmented datagram.
type fragKey struct {
	proto    uint8
	src, dst netip.Addr
	id       uint32
}

func (p packet) fragKey() fragKey {
	return fragKey{proto: p.proto, src: p.src, dst: p.dst, id: p.fragment}
}
