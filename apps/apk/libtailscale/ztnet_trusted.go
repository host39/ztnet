// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

// ZTNET: pause on trusted networks (#13, ADR-008). The decision and the saved
// state are in package trusted; Kotlin (io.github.host39.ztnet) reports the
// network, runs the router check and starts or stops the tunnel.

package libtailscale

import (
	"encoding/json"
	"errors"
	"sync"

	"github.com/tailscale/tailscale-android/libtailscale/trusted"
)

// TrustedHost is implemented in Kotlin (io.github.host39.ztnet).
type TrustedHost interface {
	// Network returns the underlying network: "none", "mobile" or "local"
	// (Wi-Fi, Ethernet and anything else that could be a home network).
	Network() string

	// SSID returns the Wi-Fi name, or "" where Android does not give it.
	SSID() string

	// Pin returns the pin of the TLS key at host:port, reached over the
	// underlying network, or "" when it does not answer.
	Pin(check string) string
}

var trustedMu sync.Mutex

// TrustedEvaluate decides after a network change. It returns "", "down" or
// "up" for the tunnel, or "exit-off" or "exit-on" when only the exit node
// changes at home (trusted.HomeExit). tunnel is whether the tunnel runs, exit
// whether it uses an exit node.
func TrustedEvaluate(dir string, host TrustedHost, tunnel, exit bool) (string, error) {
	return trustedStep(dir, host, trusted.KindNetwork, tunnel, exit)
}

// TrustedMember records the member's connect switch. With trusted.HomeExit
// the switch is not about the exit node and changes nothing here.
func TrustedMember(dir string, host TrustedHost, on bool) error {
	kind := trusted.KindOff
	if on {
		kind = trusted.KindOn
	}
	_, err := trustedStep(dir, host, kind, on, false)
	return err
}

func trustedStep(dir string, host TrustedHost, kind string, tunnel, exit bool) (string, error) {
	trustedMu.Lock()
	defer trustedMu.Unlock()
	store := trusted.Store{Dir: dir}
	cfg, err := store.Config()
	if err != nil {
		return "", err
	}
	if cfg.ExitOnly() && kind != trusted.KindNetwork {
		return "", nil
	}
	running := tunnel
	if cfg.ExitOnly() {
		running = tunnel && exit
	}
	state := store.State()
	if kind == trusted.KindNetwork && state == (trusted.State{}) && (!running || !cfg.Enabled) {
		return "", nil // nothing to pause or resume: no router check, no battery spent
	}
	current := ""
	if kind != trusted.KindOff {
		current = trustedCurrent(cfg, host)
	}
	next, action := trusted.Step(state, trusted.Event{Kind: kind, Enabled: cfg.Enabled, Current: current, Running: running})
	if next != state {
		if err := store.SetState(next); err != nil {
			return "", err
		}
	}
	if cfg.ExitOnly() && action != trusted.None {
		action = "exit-" + map[string]string{trusted.Down: "off", trusted.Up: "on"}[action]
	}
	return action, nil
}

func trustedCurrent(cfg trusted.Config, host TrustedHost) string {
	switch host.Network() {
	case "none":
		return ""
	case "mobile":
		return trusted.Untrusted
	}
	return trusted.Match(cfg, host.SSID(), host.Pin)
}

// TrustedStatus returns {"enabled","home","networks","paused","anyway"}.
func TrustedStatus(dir string) (string, error) {
	trustedMu.Lock()
	defer trustedMu.Unlock()
	store := trusted.Store{Dir: dir}
	cfg, err := store.Config()
	if err != nil {
		return "", err
	}
	if cfg.Networks == nil {
		cfg.Networks = []trusted.Network{}
	}
	state := store.State()
	out, err := json.Marshal(struct {
		trusted.Config
		Paused string `json:"paused"`
		Anyway string `json:"anyway"`
	}{cfg, state.Paused, state.Anyway})
	return string(out), err
}

// TrustedPaused reports whether the tunnel is paused on a trusted network.
func TrustedPaused(dir string) bool {
	trustedMu.Lock()
	defer trustedMu.Unlock()
	return trusted.Store{Dir: dir}.State().Paused != ""
}

// TrustedSetConfig validates and saves {"enabled","home","networks"}.
func TrustedSetConfig(dir, doc string) error {
	var cfg trusted.Config
	if err := json.Unmarshal([]byte(doc), &cfg); err != nil {
		return err
	}
	trustedMu.Lock()
	defer trustedMu.Unlock()
	store := trusted.Store{Dir: dir}
	old, err := store.Config()
	if err != nil {
		return err
	}
	if old.ExitOnly() != cfg.ExitOnly() && store.State().Paused != "" {
		return errors.New("change what happens at home after leaving the trusted network, or after Connect Anyway")
	}
	return store.SetConfig(cfg)
}
