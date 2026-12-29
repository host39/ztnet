// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

//go:build !ztnet_nofirewall

package libtailscale

import (
	"net/netip"
	"os"
	"sync"
	"testing"
	"time"

	firewall "github.com/atb00ker/palladium/packages/firewall-android"
	"github.com/tailscale/wireguard-go/tun"
)

type testOwner struct{}

func (testOwner) Owner(uint8, netip.AddrPort, netip.AddrPort) int { return -1 }
func (testOwner) Packages(int) []string                           { return nil }
func (testOwner) Network() firewall.Medium                        { return firewall.WiFi }

type pendingDevice struct {
	tun.Device
	once   sync.Once
	closed chan struct{}
}

func (d *pendingDevice) BatchSize() int           { return 1 }
func (d *pendingDevice) Events() <-chan tun.Event { return nil }
func (d *pendingDevice) Read([]byte, []tun.ReadPacket) (int, error) {
	<-d.closed
	return 0, os.ErrClosed
}
func (d *pendingDevice) Close() error {
	d.once.Do(func() { close(d.closed) })
	return nil
}

type readProbe struct {
	tun.Device
	started chan struct{}
}

func (d *readProbe) Read(slab []byte, packets []tun.ReadPacket) (int, error) {
	close(d.started)
	return d.Device.Read(slab, packets)
}

func waitSignal(t *testing.T, ch <-chan struct{}, why string) {
	t.Helper()
	select {
	case <-ch:
	case <-time.After(5 * time.Second):
		t.Fatal(why)
	}
}

func TestPendingCombinedReadsSurviveHandoff(t *testing.T) {
	fw, err := firewall.New(t.TempDir(), testOwner{}, firewall.Options{})
	if err != nil {
		t.Fatal(err)
	}
	defer fw.Close()
	tunnels := newTUNDevices()
	packetA := &pendingDevice{closed: make(chan struct{})}
	combinedA := &readProbe{Device: wrapFirewallTUN(fw, packetA), started: make(chan struct{})}
	tunnels.add(combinedA)
	beginRead := func(probe *readProbe) <-chan error {
		reply := make(chan error, 1)
		go func() {
			_, err := tunnels.Read(make([]byte, 66000), make([]tun.ReadPacket, 1))
			reply <- err
		}()
		waitSignal(t, probe.started, "pending VPN read did not start")
		return reply
	}
	checkRead := func(reply <-chan error) {
		t.Helper()
		select {
		case err := <-reply:
			if err != nil {
				t.Fatal(err)
			}
		case <-time.After(5 * time.Second):
			t.Fatal("pending VPN read did not return after transfer")
		}
	}
	readA := beginRead(combinedA)
	packetB := &pendingDevice{closed: make(chan struct{})}
	combinedB := &readProbe{Device: wrapFirewallTUN(fw, packetB), started: make(chan struct{})}
	// The packet wrapper must leave the old descriptor to multiTUN. Its
	// pending WireGuard read may only return once multiTUN signals retirement.
	select {
	case <-packetA.closed:
		t.Fatal("replacement closed the old descriptor before multiTUN")
	default:
	}
	tunnels.add(combinedB)
	checkRead(readA)
	waitSignal(t, packetA.closed, "multiTUN did not retire the first descriptor")
	readB := beginRead(combinedB)
	packetOnly := &pendingDevice{closed: make(chan struct{})}
	only := wrapFirewallTUN(fw, packetOnly)
	closed := make(chan struct{})
	go func() { tunnels.Shutdown(); close(closed) }()
	checkRead(readB)
	waitSignal(t, closed, "multiTUN did not finish shutting down")
	waitSignal(t, packetB.closed, "multiTUN did not retire the second descriptor")
	firewallTUNs.Lock()
	active := firewallTUNs.active
	firewallTUNs.Unlock()
	if active != only {
		t.Fatal("retiring the combined device released the firewall-only forwarding owner")
	}
	select {
	case <-packetOnly.closed:
		t.Fatal("shutdown closed the firewall-only descriptor")
	default:
	}
	if err := only.Close(); err != nil {
		t.Fatal(err)
	}
	if err := tunnels.Close(); err != nil {
		t.Fatal(err)
	}
}
