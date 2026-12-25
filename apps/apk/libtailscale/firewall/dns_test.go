// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

package firewall

import (
	"encoding/binary"
	"net/netip"
	"reflect"
	"slices"
	"testing"
	"time"

	"golang.org/x/net/dns/dnsmessage"
)

func answer(t *testing.T, ttl uint32) []byte {
	t.Helper()
	b := dnsmessage.NewBuilder(nil, dnsmessage.Header{ID: 1, Response: true})
	b.StartQuestions()
	b.Question(dnsmessage.Question{Name: dnsmessage.MustNewName("WWW.Example.com."), Type: dnsmessage.TypeAAAA, Class: dnsmessage.ClassINET})
	b.StartAnswers()
	b.CNAMEResource(dnsmessage.ResourceHeader{Name: dnsmessage.MustNewName("www.example.com."), Class: dnsmessage.ClassINET, TTL: ttl},
		dnsmessage.CNAMEResource{CNAME: dnsmessage.MustNewName("edge.cdn.example.net.")})
	b.AAAAResource(dnsmessage.ResourceHeader{Name: dnsmessage.MustNewName("edge.cdn.example.net."), Class: dnsmessage.ClassINET, TTL: ttl},
		dnsmessage.AAAAResource{AAAA: netip.MustParseAddr("2001:db8::7").As16()})
	b.AResource(dnsmessage.ResourceHeader{Name: dnsmessage.MustNewName("other.example.org."), Class: dnsmessage.ClassINET, TTL: ttl},
		dnsmessage.AResource{A: [4]byte{192, 0, 2, 99}})
	msg, err := b.Finish()
	if err != nil {
		t.Fatal(err)
	}
	return msg
}

func TestDNSFollowsCNAMEs(t *testing.T) {
	asked, records := parseAnswer(answer(t, 5))
	if asked != "www.example.com" {
		t.Errorf("asked %q", asked)
	}
	want := []record{{netip.MustParseAddr("2001:db8::7"), minTTL}}
	if !reflect.DeepEqual(records, want) {
		t.Errorf("records %+v, want %+v (an unrelated name must be ignored, the TTL raised to a minute)", records, want)
	}
}

func TestDNSSnoopUDPAndTCP(t *testing.T) {
	now := time.Now()
	n := newNames(func(string) bool { return false })
	msg := answer(t, 300)
	n.snoop(packet{proto: protoUDP, sport: 53, payload: msg}, now)
	if got := n.lookup(netip.MustParseAddr("2001:db8::7"), now); !reflect.DeepEqual(got, []string{"www.example.com"}) {
		t.Errorf("UDP: %v", got)
	}
	if got := n.lookup(netip.MustParseAddr("2001:db8::7"), now.Add(301*time.Second)); got != nil {
		t.Errorf("expired entry returned: %v", got)
	}
	tcpMsg := binary.BigEndian.AppendUint16(nil, uint16(len(msg)))
	tcpMsg = append(tcpMsg, msg...)
	other := newNames(func(string) bool { return false })
	other.snoop(packet{proto: protoTCP, sport: 53, payload: tcpMsg}, now)
	if got := other.lookup(netip.MustParseAddr("2001:db8::7"), now); len(got) != 1 {
		t.Errorf("TCP: %v", got)
	}
	// A query, not an answer, records nothing.
	query := newNames(func(string) bool { return false })
	query.snoop(packet{proto: protoUDP, sport: 40000, payload: msg}, now)
	if len(query.addrs) != 0 {
		t.Error("recorded a packet not from port 53")
	}
}

func TestParsePackets(t *testing.T) {
	// IPv6 with a hop-by-hop header in front of UDP.
	b := make([]byte, 40+8+8+3)
	b[0] = 0x60
	binary.BigEndian.PutUint16(b[4:6], uint16(len(b)-40))
	b[6] = 0 // hop-by-hop
	copy(b[8:24], netip.MustParseAddr("fd00::2").AsSlice())
	copy(b[24:40], netip.MustParseAddr("2001:db8::1").AsSlice())
	b[40] = protoUDP
	binary.BigEndian.PutUint16(b[48:50], 5353)
	binary.BigEndian.PutUint16(b[50:52], 443)
	p, ok := parse(b)
	if !ok || p.proto != protoUDP || p.sport != 5353 || p.dport != 443 || p.dst != netip.MustParseAddr("2001:db8::1") || len(p.payload) != 3 {
		t.Errorf("IPv6: %+v %v", p, ok)
	}
	// An IPv4 fragment after the first has no ports.
	v4 := make([]byte, 28)
	v4[0] = 0x45
	binary.BigEndian.PutUint16(v4[2:4], 28)
	binary.BigEndian.PutUint16(v4[4:6], 77)
	binary.BigEndian.PutUint16(v4[6:8], 10)
	v4[9] = protoUDP
	p, ok = parse(v4)
	if !ok || !p.later || p.fragment != 77 || p.dport != 0 {
		t.Errorf("IPv4 fragment: %+v %v", p, ok)
	}
	if _, ok := parse([]byte{0x45, 0, 0}); ok {
		t.Error("a short packet parsed")
	}
}

func TestActivityFolds(t *testing.T) {
	now := time.Unix(1_800_000_000, 0)
	a := loadActivity("", now)
	if a.List(now) == nil {
		t.Error("no attempts must be an empty list, not null")
	}
	dst := netip.MustParseAddr("198.51.100.1")
	a.record("a.b", dst, "", ReasonApp, now)
	a.record("a.b", dst, "example.com", ReasonApp, now.Add(time.Second))
	a.record("a.b", dst, "", ReasonSites, now)
	list := a.List(now.Add(time.Second))
	if len(list) != 2 || list[0].Count != 2 || list[0].Domain != "example.com" || list[0].First != now.Unix() {
		t.Errorf("folding: %+v", list)
	}
	if got := a.List(now.Add(MaxAge + 2*time.Second)); len(got) != 0 {
		t.Errorf("entries older than seven days kept: %+v", got)
	}
	for i := 0; i < MaxEntries+10; i++ {
		a.record("a.b", netip.AddrFrom4([4]byte{10, 0, byte(i >> 8), byte(i)}), "", ReasonApp, now.Add(time.Duration(i)*time.Second))
	}
	if got := a.List(now.Add(time.Hour)); len(got) != MaxEntries || got[0].Last <= got[len(got)-1].Last {
		t.Errorf("cap: %d entries", len(got))
	}
}

func TestVPNServers(t *testing.T) {
	a := netip.MustParseAddr
	fallback := []netip.Addr{a("8.8.8.8")}
	for _, tc := range []struct{ network, want []netip.Addr }{
		{[]netip.Addr{a("192.168.1.1")}, []netip.Addr{a("192.168.1.1")}},
		{[]netip.Addr{a("127.0.0.1"), a("::1"), a("0.0.0.0"), a("::ffff:127.0.0.1"), a("9.9.9.9")}, []netip.Addr{a("9.9.9.9")}},
		{[]netip.Addr{a("127.0.0.1")}, fallback},
		{nil, fallback},
	} {
		if got := VPNServers(tc.network, fallback); !slices.Equal(got, tc.want) {
			t.Errorf("VPNServers(%v) = %v, want %v", tc.network, got, tc.want)
		}
	}
}
