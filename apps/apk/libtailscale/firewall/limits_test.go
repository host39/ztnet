// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

package firewall

import (
	"fmt"
	"net"
	"net/netip"
	"runtime"
	"sync"
	"testing"
	"time"

	"gvisor.dev/gvisor/pkg/tcpip"
	"gvisor.dev/gvisor/pkg/tcpip/adapters/gonet"
	"gvisor.dev/gvisor/pkg/tcpip/network/ipv4"
	"gvisor.dev/gvisor/pkg/tcpip/transport/tcp"
)

func TestPeerLimits(t *testing.T) {
	var closed []int
	s := newPeers(2, 3)
	add := func(uid, id int) *peer {
		return s.add(uid, true, func() { closed = append(closed, id) })
	}
	first := add(1, 1)
	add(1, 2)
	first.used.Store(1 << 62) // used last, so the second is idle longest
	add(1, 3)
	add(2, 4)
	add(3, 5) // the table is full: the app with the most pays
	if fmt.Sprint(closed) != "[2 3]" || s.len() != 3 {
		t.Errorf("closed %v with %d open, want [2 3] with 3", closed, s.len())
	}

	s = newPeers(2, 3)
	s.add(1, false, func() {})
	s.add(1, false, func() {})
	if s.add(1, false, func() {}) != nil {
		t.Error("an app went over its limit")
	}
	s.add(2, false, func() {})
	if s.add(1, false, func() {}) != nil {
		t.Error("the app that filled the table got another place")
	}
	if s.add(3, false, func() {}) == nil {
		t.Error("another app was refused")
	}
}

// TestManyUDPPeers: one app opens 10,000 peers. The forwarder keeps a limited
// number, and another app still reaches its site.
func TestManyUDPPeers(t *testing.T) {
	echo := echoServer(t)
	sink, err := net.ListenPacket("udp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer sink.Close()
	host := &fakeHost{packages: map[int][]string{10050: {"org.example.torrent"}, 10051: {"org.example.app"}}}
	host.network.Store(WiFi)
	fw, err := New(t.TempDir(), host, func(int) bool { return true }, t.Logf)
	if err != nil {
		t.Fatal(err)
	}
	defer fw.Close()
	fw.SetRoutes(Routes{})
	fwd := fw.forwarder()
	udpSink := netip.MustParseAddrPort(sink.LocalAddr().String())
	fwd.redirect = func(dst netip.AddrPort) netip.AddrPort {
		if dst.Port() == 443 {
			return echo
		}
		return udpSink
	}
	p := newPhone(t)
	dev := fw.Wrap(p.tun)
	defer dev.Close()

	var before, after runtime.MemStats
	runtime.GC()
	runtime.ReadMemStats(&before)
	host.uid.Store(10050)
	most := 0
	for i := range 10000 {
		to := tcpip.FullAddress{NIC: 1, Addr: tcpip.AddrFrom4([4]byte{198, 51, byte(i >> 8), byte(i)}), Port: 6881}
		conn, err := gonet.DialUDP(p.stack, nil, &to, ipv4.ProtocolNumber)
		if err != nil {
			t.Fatal(err)
		}
		conn.Write([]byte("peer"))
		conn.Close()
		if i%50 == 0 {
			time.Sleep(2 * time.Millisecond) // lets the filter keep up
			most = max(most, fwd.udp.len())
		}
	}
	time.Sleep(500 * time.Millisecond)
	most = max(most, fwd.udp.len())
	if most > maxUDPPerApp || most == 0 {
		t.Errorf("%d peers open, want at most %d", most, maxUDPPerApp)
	}
	runtime.GC()
	runtime.ReadMemStats(&after)
	grown := (int64(after.HeapInuse) - int64(before.HeapInuse)) >> 20
	t.Logf("heap grew by %d MiB with %d peers open", grown, fwd.udp.len())
	if grown > 64 {
		t.Errorf("heap grew by %d MiB", grown)
	}

	host.uid.Store(10051)
	// The filter may still be working off the peers' packets.
	var conn net.Conn
	for range 5 {
		if conn, err = p.dial(t, netip.MustParseAddrPort("203.0.113.1:443")); err == nil {
			break
		}
	}
	if err != nil || !echoes(conn) {
		t.Errorf("another app cannot reach its site: %v", err)
	}
}

func TestFullNameTable(t *testing.T) {
	listed := func(name string) bool { return name == "allowed.example" }
	n := newNames(listed)
	now := time.Now()
	allowed := netip.MustParseAddr("203.0.113.1")
	n.add(allowed, "allowed.example", now.Add(time.Hour), now)
	for i := range 100000 {
		addr := netip.AddrFrom4([4]byte{10, byte(i >> 16), byte(i >> 8), byte(i)})
		n.add(addr, "noise.example", now.Add(maxTTL), now)
		n.add(allowed, fmt.Sprintf("name%d.example", i), now.Add(maxTTL), now)
	}
	if len(n.addrs) > maxNames || len(n.addrs[allowed].names) > maxNamesPerAddr {
		t.Errorf("%d addresses and %d names for one", len(n.addrs), len(n.addrs[allowed].names))
	}
	found := false
	for _, name := range n.lookup(allowed, now) {
		found = found || listed(name)
	}
	if !found {
		t.Error("the listed name was forgotten")
	}
	late := netip.MustParseAddr("203.0.113.2")
	n.add(late, "allowed.example", now.Add(time.Hour), now)
	if len(n.lookup(late, now)) != 1 {
		t.Error("a full table takes no new address")
	}
}

// TestUnreadTCP: connections whose server never reads hold little memory.
func TestUnreadTCP(t *testing.T) {
	l, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer l.Close()
	var held []net.Conn
	var mu sync.Mutex
	go func() {
		for {
			c, err := l.Accept()
			if err != nil {
				return
			}
			c.(*net.TCPConn).SetReadBuffer(4096)
			mu.Lock()
			held = append(held, c)
			mu.Unlock()
		}
	}()
	defer func() {
		mu.Lock()
		defer mu.Unlock()
		for _, c := range held {
			c.Close()
		}
	}()
	host := &fakeHost{packages: map[int][]string{10050: {"org.example.app"}}}
	host.network.Store(WiFi)
	host.uid.Store(10050)
	fw, err := New(t.TempDir(), host, func(int) bool { return true }, t.Logf)
	if err != nil {
		t.Fatal(err)
	}
	defer fw.Close()
	fw.SetRoutes(Routes{})
	server := netip.MustParseAddrPort(l.Addr().String())
	fw.forwarder().redirect = func(netip.AddrPort) netip.AddrPort { return server }
	p := newPhone(t)
	dev := fw.Wrap(p.tun)
	defer dev.Close()

	// The stand-in apps' own buffers are in the same heap, so keep them small.
	small := tcpip.TCPSendBufferSizeRangeOption{Min: tcp.MinBufferSize, Default: 16 << 10, Max: 16 << 10}
	p.stack.SetTransportProtocolOption(tcp.ProtocolNumber, &small)

	var before, after runtime.MemStats
	runtime.GC()
	runtime.ReadMemStats(&before)
	const conns = 40
	var wg sync.WaitGroup
	for range conns {
		conn, err := p.dial(t, netip.MustParseAddrPort("203.0.113.1:443"))
		if err != nil {
			t.Fatal(err)
		}
		defer conn.Close()
		wg.Add(1)
		go func() {
			defer wg.Done()
			conn.SetWriteDeadline(time.Now().Add(2 * time.Second))
			chunk := make([]byte, 32<<10)
			for {
				if _, err := conn.Write(chunk); err != nil {
					return
				}
			}
		}()
	}
	wg.Wait()
	runtime.GC()
	runtime.ReadMemStats(&after)
	each := (int64(after.HeapInuse) - int64(before.HeapInuse)) / conns >> 10
	t.Logf("%d KiB for each connection", each)
	if each > 800 {
		t.Errorf("%d KiB for each connection", each)
	}
}
