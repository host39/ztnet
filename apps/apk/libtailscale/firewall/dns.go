// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

package firewall

import (
	"cmp"
	"encoding/binary"
	"net/netip"
	"slices"
	"strings"
	"sync"
	"time"

	"golang.org/x/net/dns/dnsmessage"
)

// minTTL keeps an address at least this long, like the Linux helper.
const minTTL = 60 * time.Second

// maxTTL limits how long an address is kept. It is far above what servers
// hand out for sites, because Android's own cache keeps an answer for its
// whole lifetime, and an app then uses an address no new answer names.
const maxTTL = 7 * 24 * time.Hour

// maxNames caps the addresses the cache holds, and maxNamesPerAddr the names
// kept for each, more of them when rules list them. A full cache lets go of
// what no rule lists first, then of what was not used longest.
const (
	maxNames         = 8192
	maxNamesPerAddr  = 16
	maxListedPerAddr = 64
)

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
	// listed reports whether some rule lists a name.
	listed func(name string) bool

	mu    sync.Mutex
	addrs map[netip.Addr]*address
	// clock counts the uses, which orders the addresses by their last one.
	clock uint64
}

type address struct {
	names map[string]time.Time
	used  uint64
}

func newNames(listed func(string) bool) *names {
	return &names{listed: listed, addrs: make(map[netip.Addr]*address)}
}

// lookup returns the names an address was resolved from that have not
// expired.
func (n *names) lookup(addr netip.Addr, now time.Time) []string {
	n.mu.Lock()
	defer n.mu.Unlock()
	entry := n.addrs[addr]
	if entry == nil {
		return nil
	}
	n.clock++
	entry.used = n.clock
	var out []string
	for name, expiry := range entry.names {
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
			n.makeRoomLocked(now)
		}
		entry = &address{names: make(map[string]time.Time)}
		n.addrs[addr] = entry
	}
	n.clock++
	entry.used = n.clock
	if _, known := entry.names[name]; !known && len(entry.names) >= maxNamesPerAddr && !n.roomForLocked(entry, name) {
		return
	}
	if expiry.After(entry.names[name]) {
		entry.names[name] = expiry
	}
}

// roomForLocked makes room for another name of an address that has its share,
// and reports whether name is to be kept. A listed name never gives way to
// one that no rule lists.
func (n *names) roomForLocked(entry *address, name string) bool {
	drop, unlisted := "", false
	var first time.Time
	for kept, expiry := range entry.names {
		l := n.listed(kept)
		if drop == "" || (!unlisted && !l) || (unlisted == !l && expiry.Before(first)) {
			drop, unlisted, first = kept, !l, expiry
		}
	}
	if !unlisted {
		if !n.listed(name) {
			return false
		}
		if len(entry.names) < maxListedPerAddr {
			return true
		}
	}
	delete(entry.names, drop)
	return true
}

// makeRoomLocked forgets what has expired and, if the cache is still nearly
// full, an eighth of it: first addresses without a listed name, then the
// ones not used longest.
func (n *names) makeRoomLocked(now time.Time) {
	type candidate struct {
		addr   netip.Addr
		listed bool
		used   uint64
	}
	var all []candidate
	for addr, entry := range n.addrs {
		listed := false
		for name, expiry := range entry.names {
			if !now.Before(expiry) {
				delete(entry.names, name)
			} else if !listed {
				listed = n.listed(name)
			}
		}
		if len(entry.names) == 0 {
			delete(n.addrs, addr)
			continue
		}
		all = append(all, candidate{addr, listed, entry.used})
	}
	excess := len(n.addrs) - (maxNames - maxNames/8)
	if excess <= 0 {
		return
	}
	slices.SortFunc(all, func(a, b candidate) int {
		if a.listed != b.listed {
			if b.listed {
				return -1
			}
			return 1
		}
		return cmp.Compare(a.used, b.used)
	})
	for _, c := range all[:excess] {
		delete(n.addrs, c.addr)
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
		if ttl > maxTTL {
			ttl = maxTTL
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
