// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

//go:build !ztnet_nofirewall

package libtailscale

import (
	"io"
	"sync"

	firewall "github.com/atb00ker/palladium/packages/firewall-android"
	"github.com/tailscale/wireguard-go/tun"
)

// tunPackets adapts the underlying TUN batch to Palladium's raw IP packet
// boundary. Palladium serializes writes and has one reader.
type tunPackets struct {
	tun.Device
	slab      []byte
	batch     []tun.ReadPacket
	remaining []tun.ReadPacket
	readErr   error
	write     []byte
}

func (p *tunPackets) ReadPacket(dst []byte) (int, error) {
	for len(p.remaining) == 0 {
		if p.readErr != nil {
			return 0, p.readErr
		}
		n, err := p.Device.Read(p.slab, p.batch)
		if n < 0 || n > len(p.batch) {
			return 0, tun.ErrTooManySegments
		}
		p.remaining, p.readErr = p.batch[:n:n], err
	}
	packet := p.remaining[0]
	p.remaining = p.remaining[1:]
	if packet.Offset < 0 || packet.Size < 0 || packet.Offset > len(p.slab) ||
		packet.Size > len(p.slab)-packet.Offset {
		return 0, io.ErrUnexpectedEOF
	}
	if packet.Size > len(dst) {
		return 0, io.ErrShortBuffer
	}
	return copy(dst, p.slab[packet.Offset:packet.Offset+packet.Size]), nil
}

func (p *tunPackets) WritePacket(packet []byte) error {
	if len(packet) > len(p.write)-tun.ReadPacketSpacing {
		return io.ErrShortBuffer
	}
	buffer := p.write[:tun.ReadPacketSpacing+len(packet)]
	copy(buffer[tun.ReadPacketSpacing:], packet)
	n, err := p.Device.Write([][]byte{buffer}, tun.ReadPacketSpacing)
	if err == nil && n != 1 {
		err = io.ErrShortWrite
	}
	return err
}

// firewallTUN preserves the existing Tailscale reader, writer, and metadata
// interface while Palladium owns the TUN descriptor and packet forwarding.
type firewallTUN struct {
	tun.Device
	engine  *firewall.Firewall
	packets firewall.PacketDevice
	closed  bool
	err     error
}

var firewallTUNs struct {
	sync.Mutex
	active *firewallTUN
}

func wrapFirewallTUN(fw *firewall.Firewall, dev tun.Device) tun.Device {
	batch := max(dev.BatchSize(), 1)
	stride := firewall.MaxPacketSize + tun.ReadPacketSpacing
	device := &tunPackets{
		Device: dev,
		slab:   make([]byte, batch*stride+tun.ReadPacketSpacing),
		batch:  make([]tun.ReadPacket, batch),
		write:  make([]byte, stride),
	}
	firewallTUNs.Lock()
	defer firewallTUNs.Unlock()
	// Android has established the replacement. Stop the old forwarding stack
	// before attaching the new device. Its owner, multiTUN or firewall-only
	// mode, will close the old descriptor after it signals its reader.
	if old := firewallTUNs.active; old != nil {
		old.engine.StopForwarding()
	}
	next := &firewallTUN{Device: dev, engine: fw, packets: fw.Wrap(device)}
	firewallTUNs.active = next
	return next
}

func (d *firewallTUN) BatchSize() int { return 1 }

func (d *firewallTUN) Close() error {
	firewallTUNs.Lock()
	defer firewallTUNs.Unlock()
	return d.closeLocked()
}

func (d *firewallTUN) closeLocked() error {
	if !d.closed {
		d.err = d.packets.Close()
		d.closed = true
		if firewallTUNs.active == d {
			d.engine.StopForwarding()
			firewallTUNs.active = nil
		}
	}
	return d.err
}

func (d *firewallTUN) Read(slab []byte, packets []tun.ReadPacket) (int, error) {
	const spacing = tun.ReadPacketSpacing
	if len(packets) == 0 || len(slab) < 2*spacing {
		return 0, tun.ErrTooManySegments
	}
	n, err := d.packets.ReadPacket(slab[spacing : len(slab)-spacing])
	if n == 0 {
		return 0, err
	}
	packets[0] = tun.ReadPacket{Offset: spacing, Size: n}
	return 1, err
}

func (d *firewallTUN) Write(bufs [][]byte, offset int) (int, error) {
	for i, buf := range bufs {
		if offset < 0 || offset > len(buf) {
			return i, io.ErrShortBuffer
		}
		if err := d.packets.WritePacket(buf[offset:]); err != nil {
			return i, err
		}
	}
	return len(bufs), nil
}
