// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

package firewall

import (
	"os"
	"sync"

	"github.com/tailscale/wireguard-go/tun"
)

// device sits between the VPN's TUN device and Tailscale. It reads every
// packet the apps send, lets the firewall decide, passes Tailscale's share
// to Tailscale's reader, hands the rest to the forwarder, and writes what
// Tailscale and the forwarder return to the apps.
type device struct {
	fw  *Firewall
	dev tun.Device
	fwd *forwarder

	toTailscale chan []byte
	closed      chan struct{}
	closeOnce   sync.Once
	writeMu     sync.Mutex
}

func newDevice(fw *Firewall, dev tun.Device) *device {
	d := &device{
		fw:          fw,
		dev:         dev,
		fwd:         fw.forwarder(),
		toTailscale: make(chan []byte, 256),
		closed:      make(chan struct{}),
	}
	if d.fwd != nil {
		d.fwd.attach(d)
	}
	go d.readLoop()
	return d
}

func (d *device) readLoop() {
	batch := d.dev.BatchSize()
	if batch < 1 {
		batch = 1
	}
	slab := make([]byte, batch*(65535+tun.ReadPacketSpacing)+tun.ReadPacketSpacing)
	packets := make([]tun.ReadPacket, batch)
	for {
		n, err := d.dev.Read(slab, packets)
		for i := 0; i < n; i++ {
			b := slab[packets[i].Offset : packets[i].Offset+packets[i].Size]
			d.handle(b)
		}
		if err != nil {
			select {
			case <-d.closed:
			default:
				d.fw.logf("firewall: TUN read: %v", err)
			}
			d.Close()
			return
		}
	}
}

func (d *device) handle(b []byte) {
	p, ok := parse(b)
	if !ok {
		return
	}
	switch d.fw.decide(p) {
	case ToTailscale:
		packet := append([]byte(nil), b...)
		select {
		case d.toTailscale <- packet:
		case <-d.closed:
		}
	case Forward:
		if d.fwd != nil {
			d.fwd.inject(b)
		}
	}
}

// Read implements tun.Device: Tailscale reads the packets it carries.
func (d *device) Read(slab []byte, packets []tun.ReadPacket) (int, error) {
	select {
	case b := <-d.toTailscale:
		if len(packets) < 1 || len(slab) < len(b)+2*tun.ReadPacketSpacing {
			return 0, tun.ErrTooManySegments
		}
		copy(slab[tun.ReadPacketSpacing:], b)
		packets[0] = tun.ReadPacket{Offset: tun.ReadPacketSpacing, Size: len(b)}
		return 1, nil
	case <-d.closed:
		return 0, os.ErrClosed
	}
}

// Write implements tun.Device: packets from Tailscale go to the apps.
func (d *device) Write(bufs [][]byte, offset int) (int, error) {
	for _, b := range bufs {
		d.fw.snoop(b[offset:])
	}
	d.writeMu.Lock()
	defer d.writeMu.Unlock()
	return d.dev.Write(bufs, offset)
}

// writeOne writes a packet from the forwarder to the apps.
func (d *device) writeOne(b []byte) {
	d.fw.snoop(b)
	d.writeMu.Lock()
	defer d.writeMu.Unlock()
	if _, err := d.dev.Write([][]byte{b}, 0); err != nil {
		select {
		case <-d.closed:
		default:
			d.fw.logf("firewall: TUN write: %v", err)
		}
	}
}

func (d *device) File() *os.File           { return d.dev.File() }
func (d *device) MTU() (int, error)        { return d.dev.MTU() }
func (d *device) Name() (string, error)    { return d.dev.Name() }
func (d *device) Events() <-chan tun.Event { return d.dev.Events() }
func (d *device) BatchSize() int           { return 1 }

func (d *device) Close() error {
	var err error
	d.closeOnce.Do(func() {
		close(d.closed)
		if d.fwd != nil {
			d.fwd.detach(d)
		}
		err = d.dev.Close()
	})
	return err
}
