// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

package trusted

import (
	"reflect"
	"sync"
)

// Host reports the network the device is on.
type Host interface {
	// Network returns the underlying network: "none", "mobile" or "local".
	Network() string
	// SSID returns the Wi-Fi name, or "" where it cannot be read.
	SSID() string
	// Pin returns the pin of the TLS key at host:port on that network, or "".
	Pin(check string) string
}

// Guard serialises the access to a Store. It is not held while the network is
// asked, so a router that does not answer delays neither the switch nor the
// status.
type Guard struct {
	sync.Mutex
	// switches counts the member's uses of the switch.
	switches uint64
}

// Evaluate records an event and returns what to do with the tunnel: "", "down"
// or "up", or "exit-off" or "exit-on" when only the exit node changes at home.
// tunnel is whether the tunnel runs and exit whether it uses an exit node.
func (g *Guard) Evaluate(store Store, host Host, kind string, tunnel, exit bool) (string, error) {
	g.Lock()
	defer g.Unlock()
	if kind != KindNetwork {
		g.switches++
	}
	// The list can change while the network is asked, so ask again then.
	for range 3 {
		// A damaged list that has no good copy names no network, which
		// resumes a pause rather than keeping the tunnel off.
		cfg, _ := store.Config()
		event, running := kind, tunnel
		if cfg.ExitOnly() {
			// The switch is not about the exit node: on is a change like any other.
			if kind == KindOff {
				return None, nil
			}
			event, running = KindNetwork, tunnel && exit
		}
		if event == KindNetwork && store.State() == (State{}) && (!running || !cfg.Enabled) {
			return None, nil // nothing to pause or resume: no router check, no battery spent
		}
		current := ""
		if event != KindOff {
			switches := g.switches
			g.Unlock()
			current = currentNetwork(cfg, host)
			g.Lock()
			if switches != g.switches {
				return None, nil // the member decided meanwhile
			}
			if now, _ := store.Config(); !reflect.DeepEqual(now, cfg) {
				continue
			}
		}
		state := store.State()
		next, action := Step(state, Event{Kind: event, Enabled: cfg.Enabled, Current: current, Running: running})
		if next != state {
			if err := store.SetState(next); err != nil {
				return None, err
			}
		}
		if cfg.ExitOnly() && action != None {
			action = "exit-" + map[string]string{Down: "off", Up: "on"}[action]
		}
		return action, nil
	}
	return None, nil // the next change of the network asks again
}

func currentNetwork(cfg Config, host Host) string {
	switch host.Network() {
	case "none":
		return ""
	case "mobile":
		return Untrusted
	}
	return Match(cfg, host.SSID(), host.Pin)
}
