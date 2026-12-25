// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

package firewall

import (
	"encoding/binary"
	"net/netip"
	"strings"
	"sync"
	"time"

	"golang.org/x/net/dns/dnsmessage"
)

// minTTL keeps an address at least this long, like the Linux helper.
const minTTL = 60 * time.Second

// maxNames caps the addresses the cache holds.
const maxNames = 8192

// VPNServers returns the DNS servers to give the VPN. Android refuses a
// loopback or unspecified address and then builds no VPN at all, so those are
// left out. When none is left it returns fallback, because without a server
// Android would use the network's own, past the filter.
func VPNServers(network, fallback []netip.Addr) []netip.Addr {
	var out []netip.Addr
	for _, addr := range network {
		if bare := addr.Unmap().WithZone(""); bare.IsValid() && !bare.IsLoopback() && !bare.IsUnspecified() {
			out = append(out, addr)
		}
	}
	if len(out) == 0 {
		return append(out, fallback...)
	}
	return out
}

// names records which names DNS answers resolved to which addresses. Android
// resolves names in its own resolver process, not in the app, so an answer
// cannot be tied to the app that asked; like on Linux, an address learned
// for a name counts for every app that lists the name.
type names struct {
	mu    sync.Mutex
	addrs map[netip.Addr]map[string]time.Time
}

func newNames() *names {
	return &names{addrs: make(map[netip.Addr]map[string]time.Time)}
}

// lookup returns the names an address was resolved from that have not
// expired.
func (n *names) lookup(addr netip.Addr, now time.Time) []string {
	n.mu.Lock()
	defer n.mu.Unlock()
	var out []string
	for name, expiry := range n.addrs[addr] {
		if now.Before(expiry) {
			out = append(out, name)
		}
	}
	return out
}

func (n *names) add(addr netip.Addr, name string, expiry time.Time, now time.Time) {
	n.mu.Lock()
	defer n.mu.Unlock()
	entry := n.addrs[addr]
	if entry == nil {
		if len(n.addrs) >= maxNames {
			n.pruneLocked(now)
		}
		if len(n.addrs) >= maxNames {
			return
		}
		entry = make(map[string]time.Time)
		n.addrs[addr] = entry
	}
	if expiry.After(entry[name]) {
		entry[name] = expiry
	}
}

func (n *names) pruneLocked(now time.Time) {
	for addr, entry := range n.addrs {
		for name, expiry := range entry {
			if !now.Before(expiry) {
				delete(entry, name)
			}
		}
		if len(entry) == 0 {
			delete(n.addrs, addr)
		}
	}
}

// snoop reads a DNS answer on its way back to an app (a UDP datagram from
// port 53, or a TCP segment from port 53 that carries a whole message) and
// records the A and AAAA records of the asked name, following CNAMEs.
func (n *names) snoop(p packet, now time.Time) {
	if p.sport != 53 || len(p.payload) == 0 {
		return
	}
	msg := p.payload
	if p.proto == protoTCP {
		if len(msg) < 2 || int(binary.BigEndian.Uint16(msg)) != len(msg)-2 {
			return
		}
		msg = msg[2:]
	} else if p.proto != protoUDP {
		return
	}
	asked, records := parseAnswer(msg)
	for _, r := range records {
		n.add(r.addr, asked, now.Add(r.ttl), now)
	}
}

type record struct {
	addr netip.Addr
	ttl  time.Duration
}

// parseAnswer returns the asked name and the addresses it resolved to.
func parseAnswer(msg []byte) (string, []record) {
	var parser dnsmessage.Parser
	header, err := parser.Start(msg)
	if err != nil || !header.Response || header.RCode != dnsmessage.RCodeSuccess {
		return "", nil
	}
	question, err := parser.Question()
	if err != nil {
		return "", nil
	}
	if err := parser.SkipAllQuestions(); err != nil {
		return "", nil
	}
	answers, err := parser.AllAnswers()
	if err != nil {
		return "", nil
	}
	asked := canonical(question.Name.String())
	if asked == "" {
		return "", nil
	}
	// The names that lead to the asked name through CNAMEs.
	chain := map[string]bool{asked: true}
	for changed := true; changed; {
		changed = false
		for _, a := range answers {
			if c, ok := a.Body.(*dnsmessage.CNAMEResource); ok && chain[canonical(a.Header.Name.String())] {
				if target := canonical(c.CNAME.String()); !chain[target] {
					chain[target] = true
					changed = true
				}
			}
		}
	}
	var records []record
	for _, a := range answers {
		if !chain[canonical(a.Header.Name.String())] {
			continue
		}
		ttl := time.Duration(a.Header.TTL) * time.Second
		if ttl < minTTL {
			ttl = minTTL
		}
		switch body := a.Body.(type) {
		case *dnsmessage.AResource:
			records = append(records, record{netip.AddrFrom4(body.A), ttl})
		case *dnsmessage.AAAAResource:
			records = append(records, record{netip.AddrFrom16(body.AAAA), ttl})
		}
	}
	return asked, records
}

func canonical(name string) string {
	return strings.ToLower(strings.TrimSuffix(name, "."))
}
