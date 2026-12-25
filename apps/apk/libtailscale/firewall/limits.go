// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

package firewall

import (
	"sync"
	"sync/atomic"
	"time"
)

// Limits of what the forwarder keeps open, for one app and for all together.
// An app that reaches one pays for it, and the others keep their connections.
const (
	maxUDPPerApp = 256
	maxUDP       = 1024
	maxTCPPerApp = 256
	maxTCP       = 1024
)

// peer is one flow the forwarder has open.
type peer struct {
	uid   int
	used  atomic.Int64
	close func()
}

func (p *peer) touch() { p.used.Store(time.Now().UnixNano()) }

// peers counts the open flows of one protocol.
type peers struct {
	perApp, total int

	mu   sync.Mutex
	open map[*peer]struct{}
	apps map[int]int
}

func newPeers(perApp, total int) *peers {
	return &peers{perApp: perApp, total: total, open: make(map[*peer]struct{}), apps: make(map[int]int)}
}

// add takes a place for a flow of uid. When the app or all together have
// reached their limit, it closes the flow that was idle longest: the app's own
// at the app's limit, otherwise one of the app that holds the most. Without
// evict it returns nil instead.
func (s *peers) add(uid int, evict bool, close func()) *peer {
	var victim *peer
	s.mu.Lock()
	switch {
	case s.apps[uid] >= s.perApp:
		if !evict {
			s.mu.Unlock()
			return nil
		}
		victim = s.idlestLocked(uid)
	case len(s.open) >= s.total:
		most, count := uid, s.apps[uid]
		for other, n := range s.apps {
			if n > count {
				most, count = other, n
			}
		}
		// Without evict only the app that holds the most is refused: it
		// is the one that filled the table.
		if !evict {
			if most == uid {
				s.mu.Unlock()
				return nil
			}
		} else {
			victim = s.idlestLocked(most)
		}
	}
	if victim != nil {
		s.removeLocked(victim)
	}
	p := &peer{uid: uid, close: close}
	p.touch()
	s.open[p] = struct{}{}
	s.apps[uid]++
	s.mu.Unlock()
	if victim != nil {
		victim.close()
	}
	return p
}

func (s *peers) idlestLocked(uid int) *peer {
	var idlest *peer
	for p := range s.open {
		if p.uid == uid && (idlest == nil || p.used.Load() < idlest.used.Load()) {
			idlest = p
		}
	}
	return idlest
}

func (s *peers) remove(p *peer) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.removeLocked(p)
}

func (s *peers) removeLocked(p *peer) {
	if _, ok := s.open[p]; !ok {
		return
	}
	delete(s.open, p)
	if s.apps[p.uid]--; s.apps[p.uid] == 0 {
		delete(s.apps, p.uid)
	}
}

func (s *peers) len() int {
	s.mu.Lock()
	defer s.mu.Unlock()
	return len(s.open)
}
