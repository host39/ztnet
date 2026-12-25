// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

package firewall

import (
	"context"
	"encoding/binary"
	"io"
	"net"
	"net/netip"
	"os"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/tailscale/wireguard-go/tun"
	"golang.org/x/net/dns/dnsmessage"
	"gvisor.dev/gvisor/pkg/buffer"
	"gvisor.dev/gvisor/pkg/tcpip"
	"gvisor.dev/gvisor/pkg/tcpip/adapters/gonet"
	"gvisor.dev/gvisor/pkg/tcpip/header"
	"gvisor.dev/gvisor/pkg/tcpip/link/channel"
	"gvisor.dev/gvisor/pkg/tcpip/network/ipv4"
	"gvisor.dev/gvisor/pkg/tcpip/network/ipv6"
	"gvisor.dev/gvisor/pkg/tcpip/stack"
	"gvisor.dev/gvisor/pkg/tcpip/transport/tcp"
	"gvisor.dev/gvisor/pkg/tcpip/transport/udp"
)

// fakeHost stands in for Android: every flow belongs to the UID in uid.
type fakeHost struct {
	uid      atomic.Int32
	network  atomic.Value
	packages map[int][]string
}

func (h *fakeHost) Owner(proto uint8, local, remote netip.AddrPort) int { return int(h.uid.Load()) }
func (h *fakeHost) Packages(uid int) []string                           { return h.packages[uid] }
func (h *fakeHost) Network() Medium                                     { return h.network.Load().(Medium) }

// phone is the apps' side of the VPN: a network stack whose packets go into
// a fake TUN device that the firewall reads.
type phone struct {
	stack *stack.Stack
	link  *channel.Endpoint
	tun   *fakeTUN
}

type fakeTUN struct {
	toFirewall chan []byte
	link       *channel.Endpoint
	closed     chan struct{}
	once       sync.Once
	events     chan tun.Event
}

func (t *fakeTUN) Read(slab []byte, packets []tun.ReadPacket) (int, error) {
	select {
	case b := <-t.toFirewall:
		copy(slab[tun.ReadPacketSpacing:], b)
		packets[0] = tun.ReadPacket{Offset: tun.ReadPacketSpacing, Size: len(b)}
		return 1, nil
	case <-t.closed:
		return 0, os.ErrClosed
	}
}

func (t *fakeTUN) Write(bufs [][]byte, offset int) (int, error) {
	for _, b := range bufs {
		data := append([]byte(nil), b[offset:]...)
		proto := header.IPv4ProtocolNumber
		if data[0]>>4 == 6 {
			proto = header.IPv6ProtocolNumber
		}
		pkt := stack.NewPacketBuffer(stack.PacketBufferOptions{Payload: buffer.MakeWithData(data)})
		t.link.InjectInbound(proto, pkt)
		pkt.DecRef()
	}
	return len(bufs), nil
}

func (t *fakeTUN) File() *os.File           { return nil }
func (t *fakeTUN) MTU() (int, error)        { return forwarderMTU, nil }
func (t *fakeTUN) Name() (string, error)    { return "fake", nil }
func (t *fakeTUN) Events() <-chan tun.Event { return t.events }
func (t *fakeTUN) BatchSize() int           { return 1 }
func (t *fakeTUN) Close() error {
	t.once.Do(func() { close(t.closed) })
	return nil
}

var phoneAddr = netip.MustParseAddr("10.0.0.2")

func newPhone(t *testing.T) *phone {
	s := stack.New(stack.Options{
		NetworkProtocols:   []stack.NetworkProtocolFactory{ipv4.NewProtocol, ipv6.NewProtocol},
		TransportProtocols: []stack.TransportProtocolFactory{tcp.NewProtocol, udp.NewProtocol},
	})
	link := channel.New(512, forwarderMTU, "")
	if err := s.CreateNIC(1, link); err != nil {
		t.Fatal(err)
	}
	s.AddProtocolAddress(1, tcpip.ProtocolAddress{
		Protocol:          ipv4.ProtocolNumber,
		AddressWithPrefix: tcpip.AddrFrom4(phoneAddr.As4()).WithPrefix(),
	}, stack.AddressProperties{})
	any4, _ := tcpip.NewSubnet(tcpip.AddrFrom4([4]byte{}), tcpip.MaskFromBytes(make([]byte, 4)))
	s.SetRouteTable([]tcpip.Route{{Destination: any4, NIC: 1}})
	ft := &fakeTUN{toFirewall: make(chan []byte, 512), link: link, closed: make(chan struct{}), events: make(chan tun.Event)}
	ctx, cancel := context.WithCancel(context.Background())
	t.Cleanup(func() { cancel(); s.Close() })
	go func() {
		for {
			pkt := link.ReadContext(ctx)
			if pkt == nil {
				return
			}
			view := pkt.ToView()
			ft.toFirewall <- append([]byte(nil), view.AsSlice()...)
			view.Release()
			pkt.DecRef()
		}
	}()
	return &phone{stack: s, link: link, tun: ft}
}

func (p *phone) dial(t *testing.T, dst netip.AddrPort) (net.Conn, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	return gonet.DialContextTCP(ctx, p.stack, tcpip.FullAddress{NIC: 1, Addr: tcpip.AddrFrom4(dst.Addr().As4()), Port: dst.Port()}, ipv4.ProtocolNumber)
}

// echoServer answers on loopback; the forwarder's dials are redirected to it.
func echoServer(t *testing.T) netip.AddrPort {
	l, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { l.Close() })
	go func() {
		for {
			c, err := l.Accept()
			if err != nil {
				return
			}
			go func() { io.Copy(c, c); c.Close() }()
		}
	}()
	return netip.MustParseAddrPort(l.Addr().String())
}

// dnsServer answers every A question with answer.
func dnsServer(t *testing.T, answer netip.Addr) netip.AddrPort {
	c, err := net.ListenPacket("udp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { c.Close() })
	go func() {
		buf := make([]byte, 1500)
		for {
			n, from, err := c.ReadFrom(buf)
			if err != nil {
				return
			}
			var parser dnsmessage.Parser
			h, err := parser.Start(buf[:n])
			if err != nil {
				continue
			}
			q, err := parser.Question()
			if err != nil {
				continue
			}
			b := dnsmessage.NewBuilder(nil, dnsmessage.Header{ID: h.ID, Response: true})
			b.StartQuestions()
			b.Question(q)
			b.StartAnswers()
			b.AResource(dnsmessage.ResourceHeader{Name: q.Name, Class: dnsmessage.ClassINET, TTL: 300}, dnsmessage.AResource{A: answer.As4()})
			msg, _ := b.Finish()
			c.WriteTo(msg, from)
		}
	}()
	return netip.MustParseAddrPort(c.LocalAddr().String())
}

func resolve(t *testing.T, p *phone, server netip.AddrPort, name string) {
	conn, err := gonet.DialUDP(p.stack, nil, &tcpip.FullAddress{NIC: 1, Addr: tcpip.AddrFrom4(server.Addr().As4()), Port: server.Port()}, ipv4.ProtocolNumber)
	if err != nil {
		t.Fatal(err)
	}
	defer conn.Close()
	b := dnsmessage.NewBuilder(nil, dnsmessage.Header{ID: 7, RecursionDesired: true})
	b.StartQuestions()
	b.Question(dnsmessage.Question{Name: dnsmessage.MustNewName(name + "."), Type: dnsmessage.TypeA, Class: dnsmessage.ClassINET})
	msg, _ := b.Finish()
	if _, err := conn.Write(msg); err != nil {
		t.Fatal(err)
	}
	conn.SetReadDeadline(time.Now().Add(3 * time.Second))
	buf := make([]byte, 1500)
	if _, err := conn.Read(buf); err != nil {
		t.Fatalf("DNS answer: %v", err)
	}
}

func echoes(conn net.Conn) bool {
	defer conn.Close()
	conn.SetDeadline(time.Now().Add(3 * time.Second))
	if _, err := conn.Write([]byte("ping")); err != nil {
		return false
	}
	buf := make([]byte, 4)
	_, err := io.ReadFull(conn, buf)
	return err == nil && string(buf) == "ping"
}

// TestFirewallOnly runs the filter and the forwarder in firewall-only mode:
// apps reach the internet through protected sockets, blocked apps do not,
// and Only These Sites follows DNS answers.
func TestFirewallOnly(t *testing.T) {
	echo := echoServer(t)
	resolver := dnsServer(t, netip.MustParseAddr("198.51.100.7"))
	host := &fakeHost{packages: map[int][]string{
		10050: {"org.example.browser"},
		10051: {"org.example.blocked"},
		10052: {"org.example.limited"},
		10053: {"org.example.wifionly"},
	}}
	host.network.Store(WiFi)
	var protected atomic.Int32
	fw, err := New(t.TempDir(), host, func(int) bool { protected.Add(1); return true }, t.Logf)
	if err != nil {
		t.Fatal(err)
	}
	defer fw.Close()
	if err := fw.SetRules([]byte(`{"apps":[
		{"app":"org.example.blocked","mode":"block"},
		{"app":"org.example.limited","mode":"limit","sites":["example.com","203.0.113.0/24"]},
		{"app":"org.example.wifionly","mode":"allow","networks":{"wifi":true,"mobile":false}}]}`)); err != nil {
		t.Fatal(err)
	}
	dns := netip.MustParseAddr("192.0.2.53")
	fw.SetRoutes(Routes{DNS: []netip.Addr{dns}})
	fwd := fw.forwarder()
	// Every destination is served on loopback.
	fwd.redirect = func(dst netip.AddrPort) netip.AddrPort {
		if dst.Port() == 53 {
			return resolver
		}
		return echo
	}

	p := newPhone(t)
	dev := fw.Wrap(p.tun)
	defer dev.Close()

	internet := func(addr string) netip.AddrPort { return netip.AddrPortFrom(netip.MustParseAddr(addr), 443) }
	reach := func(uid int32, dst netip.AddrPort) bool {
		host.uid.Store(uid)
		conn, err := p.dial(t, dst)
		if err != nil {
			return false
		}
		return echoes(conn)
	}

	if !reach(10050, internet("198.51.100.1")) {
		t.Error("an app without a rule cannot reach the internet")
	}
	if protected.Load() == 0 {
		t.Error("the forwarder did not protect its socket")
	}
	if reach(10051, internet("198.51.100.1")) {
		t.Error("a blocked app reached the internet")
	}
	if !reach(1000, internet("198.51.100.1")) {
		t.Error("the system cannot reach the internet")
	}
	if !reach(10052, internet("203.0.113.9")) {
		t.Error("a limited app cannot reach a listed range")
	}
	if reach(10052, internet("198.51.100.7")) {
		t.Error("a limited app reached an address no listed name resolved to")
	}
	host.uid.Store(1051) // Android's resolver
	resolve(t, p, netip.AddrPortFrom(dns, 53), "www.example.com")
	if !reach(10052, internet("198.51.100.7")) {
		t.Error("a limited app cannot reach a listed domain")
	}
	if !reach(10053, internet("198.51.100.1")) {
		t.Error("a Wi-Fi app cannot use Wi-Fi")
	}
	host.network.Store(Mobile)
	fw.Reset()
	if reach(10053, internet("198.51.100.2")) {
		t.Error("a Wi-Fi app used mobile data")
	}

	activity := fw.Activity()
	reasons := map[Reason]bool{}
	for _, e := range activity {
		reasons[e.Reason] = true
	}
	for _, want := range []Reason{ReasonApp, ReasonSites, ReasonNetwork} {
		if !reasons[want] {
			t.Errorf("Activity has no %s entry: %+v", want, activity)
		}
	}
}

// TestCombined checks which flows go to Tailscale while it carries the
// tailnet and an exit node.
func TestCombined(t *testing.T) {
	host := &fakeHost{packages: map[int][]string{10050: {"org.example.app"}, 10060: {"org.example.skip"}, 10070: {"org.example.split"}}}
	host.network.Store(WiFi)
	fw, err := New(t.TempDir(), host, func(int) bool { return true }, t.Logf)
	if err != nil {
		t.Fatal(err)
	}
	defer fw.Close()
	if err := fw.SetRules([]byte(`{"apps":[{"app":"org.example.app","mode":"block"},{"app":"org.example.skip","mode":"allow","skip_exit":true}]}`)); err != nil {
		t.Fatal(err)
	}
	routes := Routes{
		Connected: true,
		Tailscale: []netip.Prefix{netip.MustParsePrefix("100.64.0.0/10"), netip.MustParsePrefix("10.20.0.0/16")},
		LAN:       []netip.Prefix{netip.MustParsePrefix("192.168.1.0/24")},
		Split:     []string{"org.example.split"},
	}
	fw.SetRoutes(routes)
	syn := func(uid int32, dst string) Action {
		host.uid.Store(uid)
		return fw.decide(packet{proto: protoTCP, src: phoneAddr, dst: netip.MustParseAddr(dst), sport: uint16(40000 + uid%1000), dport: 443})
	}
	cases := []struct {
		uid  int32
		dst  string
		want Action
	}{
		{10050, "100.64.0.5", ToTailscale}, // a blocked app keeps the tailnet
		{10050, "10.20.1.1", ToTailscale},  // and subnet routes
		{10050, "192.168.1.10", Forward},   // and the LAN
		{10050, "198.51.100.1", Drop},      // but not the internet
		{10060, "198.51.100.1", Forward},   // no exit node: the internet leaves directly
	}
	for _, c := range cases {
		if got := syn(c.uid, c.dst); got != c.want {
			t.Errorf("uid %d to %s: got %v, want %v", c.uid, c.dst, got, c.want)
		}
	}
	routes.Exit = true
	fw.SetRoutes(routes)
	exitCases := []struct {
		uid  int32
		dst  string
		want Action
	}{
		{10060, "198.51.100.1", Forward},    // Skip Exit Node
		{10070, "198.51.100.1", Forward},    // the inherited split tunnelling list skips it too
		{1000, "198.51.100.1", ToTailscale}, // everything else uses the exit node
		{10060, "100.64.0.5", ToTailscale},  // Skip Exit Node keeps the tailnet
		{1000, "192.168.1.10", ToTailscale}, // LAN without Local Network Access
	}
	for _, c := range exitCases {
		if got := syn(c.uid, c.dst); got != c.want {
			t.Errorf("exit node: uid %d to %s: got %v, want %v", c.uid, c.dst, got, c.want)
		}
	}
	routes.Bypass = []netip.Prefix{netip.MustParsePrefix("192.168.1.0/24")}
	fw.SetRoutes(routes)
	if got := syn(1000, "192.168.1.10"); got != Forward {
		t.Errorf("LAN with Local Network Access: got %v", got)
	}
}

// TestUnknownOwner checks that a flow is decided again when Android could not
// name its owner at first.
func TestUnknownOwner(t *testing.T) {
	host := &fakeHost{packages: map[int][]string{10050: {"org.example.app"}}}
	host.network.Store(WiFi)
	fw, err := New(t.TempDir(), host, nil, t.Logf)
	if err != nil {
		t.Fatal(err)
	}
	defer fw.Close()
	if err := fw.SetRules([]byte(`{"apps":[{"app":"org.example.app","mode":"block"}]}`)); err != nil {
		t.Fatal(err)
	}
	now := time.Now()
	fw.now = func() time.Time { return now }
	p := packet{proto: protoUDP, src: phoneAddr, dst: netip.MustParseAddr("198.51.100.1"), sport: 40000, dport: 443}
	host.uid.Store(-1)
	if got := fw.decide(p); got != Forward {
		t.Fatalf("without an owner: got %v", got)
	}
	host.uid.Store(10050)
	now = now.Add(ownerRetry)
	if got := fw.decide(p); got != Drop {
		t.Errorf("a blocked app kept its flow: got %v", got)
	}
	host.uid.Store(-1)
	now = now.Add(ownerRetry)
	if got := fw.decide(p); got != Drop {
		t.Errorf("a decision about a known owner was not kept: got %v", got)
	}
}

// TestUnaskedAnswer checks that a DNS answer counts only for a question from
// this device.
func TestUnaskedAnswer(t *testing.T) {
	fw, err := New(t.TempDir(), &fakeHost{}, nil, t.Logf)
	if err != nil {
		t.Fatal(err)
	}
	defer fw.Close()
	resolver, address := netip.MustParseAddr("100.64.0.9"), netip.MustParseAddr("2001:db8::7")
	payload := answer(t, 300)
	size := uint16(len(payload))
	raw := append([]byte{0x45, 0}, binary.BigEndian.AppendUint16(nil, 28+size)...)
	raw = append(raw, 0, 0, 0, 0, 64, protoUDP, 0, 0)
	raw = append(append(raw, resolver.AsSlice()...), phoneAddr.AsSlice()...)
	for _, field := range []uint16{53, 40000, 8 + size, 0} {
		raw = binary.BigEndian.AppendUint16(raw, field)
	}
	raw = append(raw, payload...)
	fw.snoop(raw)
	if names := fw.names.lookup(address, time.Now()); len(names) != 0 {
		t.Errorf("an answer nobody asked for taught %v", names)
	}
	fw.decide(packet{proto: protoUDP, src: phoneAddr, dst: resolver, sport: 40000, dport: 53})
	fw.snoop(raw)
	if names := fw.names.lookup(address, time.Now()); len(names) != 1 {
		t.Errorf("the answer to a question taught %v", names)
	}
}

func TestRulesPersist(t *testing.T) {
	dir := t.TempDir()
	host := &fakeHost{}
	fw, err := New(dir, host, func(int) bool { return true }, t.Logf)
	if err != nil {
		t.Fatal(err)
	}
	if fw.Enabled() {
		t.Error("enabled without rules")
	}
	if err := fw.SetRules([]byte(`{"apps":[{"app":"a.b","mode":"block"}]}`)); err != nil {
		t.Fatal(err)
	}
	if err := fw.SetRules([]byte(`{"apps":[{"app":"a.b","mode":"limit"}]}`)); err == nil {
		t.Error("an invalid document was accepted")
	}
	fw.activity.record("a.b", netip.MustParseAddr("198.51.100.1"), "", ReasonApp, time.Now())
	fw.Close()
	again, err := New(dir, host, func(int) bool { return true }, t.Logf)
	if err != nil {
		t.Fatal(err)
	}
	defer again.Close()
	if !again.Enabled() || string(again.Rules()) != `{"apps":[{"app":"a.b","mode":"block"}]}` {
		t.Errorf("rules after a restart: %s", again.Rules())
	}
	if len(again.Activity()) != 1 {
		t.Errorf("activity after a restart: %+v", again.Activity())
	}
}

func TestTurnedOff(t *testing.T) {
	dir := t.TempDir()
	load := func() *Firewall {
		f, err := New(dir, &fakeHost{}, nil, t.Logf)
		if err != nil {
			t.Fatal(err)
		}
		t.Cleanup(f.Close)
		return f
	}
	f := load()
	if s := f.Status(); !s.On || s.Enabled {
		t.Fatalf("without rules: %+v", s)
	}
	if err := f.SetRules([]byte(`{"apps":[{"app":"org.example.app","mode":"block"}]}`)); err != nil {
		t.Fatal(err)
	}
	if err := f.SetOn(false); err != nil {
		t.Fatal(err)
	}
	f = load()
	if s := f.Status(); s.On || s.Enabled || s.Apps != 1 {
		t.Fatalf("off, after a restart: %+v", s)
	}
	for range 2 {
		if err := f.SetOn(true); err != nil {
			t.Fatal(err)
		}
	}
	if s := load().Status(); !s.On || !s.Enabled {
		t.Fatalf("on again, after a restart: %+v", s)
	}
}

// A destination the network cannot reach, as IPv6 on one that has none, is
// refused at once, so the app does not wait before it tries another address.
func TestUnreachableUDPIsRefused(t *testing.T) {
	host := &fakeHost{packages: map[int][]string{}}
	host.network.Store(WiFi)
	fw, err := New(t.TempDir(), host, func(int) bool { return true }, t.Logf)
	if err != nil {
		t.Fatal(err)
	}
	defer fw.Close()
	// No socket can connect to the zero address.
	fw.forwarder().redirect = func(netip.AddrPort) netip.AddrPort { return netip.AddrPort{} }
	p := newPhone(t)
	dev := fw.Wrap(p.tun)
	defer dev.Close()

	host.uid.Store(10050)
	remote := tcpip.FullAddress{NIC: 1, Addr: tcpip.AddrFrom4([4]byte{198, 51, 100, 1}), Port: 443}
	conn, err := gonet.DialUDP(p.stack, nil, &remote, ipv4.ProtocolNumber)
	if err != nil {
		t.Fatal(err)
	}
	defer conn.Close()
	if _, err := conn.Write([]byte("hello")); err != nil {
		t.Fatal(err)
	}
	refused := p.stack.Stats().ICMP.V4.PacketsReceived.DstUnreachable
	for end := time.Now().Add(2 * time.Second); refused.Value() == 0; time.Sleep(10 * time.Millisecond) {
		if time.Now().After(end) {
			t.Fatal("a send to an unreachable address was not refused")
		}
	}
}

func TestLocalNetworkSize(t *testing.T) {
	for prefix, local := range map[string]bool{
		"192.168.1.0/24": true, "10.0.0.0/8": true, "2001:db8:1::/64": true,
		"0.0.0.0/0": false, "128.0.0.0/1": false, "8.0.0.0/7": false, "2000::/3": false,
	} {
		if got := LocalNetwork(netip.MustParsePrefix(prefix)); got != local {
			t.Errorf("LocalNetwork(%s) = %v", prefix, got)
		}
	}
}

// changingHost changes the rules while the filter asks who owns a flow.
type changingHost struct {
	*fakeHost
	change func()
}

func (h *changingHost) Owner(proto uint8, local, remote netip.AddrPort) int {
	if h.change != nil {
		h.change()
		h.change = nil
	}
	return h.fakeHost.Owner(proto, local, remote)
}

func TestRuleChangeDuringDecision(t *testing.T) {
	host := &changingHost{fakeHost: &fakeHost{packages: map[int][]string{10050: {"org.example.app"}}}}
	host.network.Store(WiFi)
	host.uid.Store(10050)
	fw, err := New(t.TempDir(), host, func(int) bool { return true }, t.Logf)
	if err != nil {
		t.Fatal(err)
	}
	defer fw.Close()
	host.change = func() {
		if err := fw.SetRules([]byte(`{"apps":[{"app":"org.example.app","mode":"block"}]}`)); err != nil {
			t.Error(err)
		}
	}
	p := packet{proto: protoTCP, src: phoneAddr, dst: netip.MustParseAddr("203.0.113.1"), sport: 40000, dport: 443}
	fw.decide(p)
	if got := fw.decide(p); got != Drop {
		t.Errorf("the flow kept a decision from before the rule: %v", got)
	}
}
