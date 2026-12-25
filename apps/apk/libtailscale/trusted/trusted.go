// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

// Package trusted pauses the tunnel at home, on a trusted network, and resumes it
// on leaving (#13, ADR-008). It holds the decision, the member's list and the
// saved state; the platform reports the network and runs the router check.
// The Linux `ztnet` command makes the same decisions from the shared vectors
// in spec/trusted/vectors.json.
package trusted

import (
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"net"
	"os"
	"path/filepath"
	"strconv"
	"strings"
)

// Untrusted is the current network when there is one and it is not trusted.
const Untrusted = "-"

// Actions Step returns.
const (
	None = ""
	Down = "down"
	Up   = "up"
)

// Event kinds.
const (
	KindNetwork = "network"
	KindOn      = "on"
	KindOff     = "off"
)

// State is what the device remembers between events.
type State struct {
	// Paused is the trusted network the tunnel was paused on.
	Paused string `json:"paused,omitempty"`
}

// Event is a change of the network or a setting, or the member's switch.
type Event struct {
	Kind string `json:"kind"`
	// Enabled is whether Pause At Home is on.
	Enabled bool `json:"enabled"`
	// Current is "" without a network, Untrusted, or the trusted network's name.
	Current string `json:"current"`
	Running bool   `json:"running"`
}

// Step returns the next state and what to do with the tunnel. Only the member
// turns the switch: a pause never ends one that is off, and off is never paused.
func Step(s State, e Event) (State, string) {
	here := e.Enabled && e.Current != "" && e.Current != Untrusted
	switch {
	case e.Kind == KindOff:
		return State{}, Down
	case here && e.Running:
		return State{Paused: e.Current}, Down
	case here && (e.Kind == KindOn || s.Paused != ""):
		return State{Paused: e.Current}, None
	case e.Kind == KindOn:
		return State{}, Up
	case e.Enabled && e.Current == "":
		return s, None
	case s.Paused != "" && !e.Running:
		return State{}, Up
	}
	return State{}, None
}

// Network is one trusted network.
type Network struct {
	Name string `json:"name"`
	// SSID, when set, must match where the device can read the Wi-Fi name.
	SSID string `json:"ssid,omitempty"`
	// Check is the router check's host:port, an HTTPS server on that network.
	Check string `json:"check"`
	// Pin is the SHA-256 of the check's TLS public key, as curl writes it:
	// sha256//<base64>.
	Pin string `json:"pin"`
}

// What happens on a trusted network.
const (
	// HomePause pauses the whole tunnel (the default).
	HomePause = "pause"
	// HomeExit keeps the tunnel and only turns the exit node off, so it is
	// used away from home only.
	HomeExit = "exit"
)

// Config is the member's list and the Pause At Home setting.
type Config struct {
	Enabled bool `json:"enabled"`
	// Home is HomePause or HomeExit; empty means HomePause.
	Home     string    `json:"home,omitempty"`
	Networks []Network `json:"networks"`
}

// ExitOnly reports whether only the exit node is turned off at home.
func (c Config) ExitOnly() bool { return c.Home == HomeExit }

// Validate checks the mode, names, router checks and pins.
func (c Config) Validate() error {
	if c.Home != "" && c.Home != HomePause && c.Home != HomeExit {
		return fmt.Errorf("home must be %q or %q", HomePause, HomeExit)
	}
	seen := map[string]bool{}
	for _, n := range c.Networks {
		if n.Name == "" || n.Name == Untrusted || strings.ContainsAny(n.Name, "\t\n") {
			return fmt.Errorf("network name %q is not allowed", n.Name)
		}
		if seen[n.Name] {
			return fmt.Errorf("network %q is listed twice", n.Name)
		}
		seen[n.Name] = true
		if _, err := SplitCheck(n.Check); err != nil {
			return fmt.Errorf("network %q: %w", n.Name, err)
		}
		if !validPin(n.Pin) {
			return fmt.Errorf("network %q: pin must be sha256//<base64 of 32 bytes>", n.Name)
		}
	}
	return nil
}

// SplitCheck checks a host:port and returns the port.
func SplitCheck(check string) (int, error) {
	host, port, err := net.SplitHostPort(check)
	if err != nil || host == "" {
		return 0, fmt.Errorf("router check %q must be host:port", check)
	}
	p, err := strconv.Atoi(port)
	if err != nil || p < 1 || p > 65535 {
		return 0, fmt.Errorf("router check %q has no valid port", check)
	}
	return p, nil
}

func validPin(pin string) bool {
	raw, ok := strings.CutPrefix(pin, "sha256//")
	if !ok {
		return false
	}
	b, err := base64.StdEncoding.DecodeString(raw)
	return err == nil && len(b) == sha256.Size
}

// PinOf returns the pin of a DER SubjectPublicKeyInfo.
func PinOf(spki []byte) string {
	sum := sha256.Sum256(spki)
	return "sha256//" + base64.StdEncoding.EncodeToString(sum[:])
}

// Match returns the first trusted network whose router check answers with
// its pin, or Untrusted. ssid is "" where the device cannot read it; pin
// returns the pin at a host:port on the current network, or "".
func Match(c Config, ssid string, pin func(check string) string) string {
	pins := map[string]string{}
	for _, n := range c.Networks {
		if n.SSID != "" && ssid != "" && n.SSID != ssid {
			continue
		}
		got, ok := pins[n.Check]
		if !ok {
			got = pin(n.Check)
			pins[n.Check] = got
		}
		if got != "" && got == n.Pin {
			return n.Name
		}
	}
	return Untrusted
}

// Store keeps the list and the state as JSON files in a directory.
type Store struct{ Dir string }

func (s Store) configPath() string { return filepath.Join(s.Dir, "trusted.json") }
func (s Store) statePath() string  { return filepath.Join(s.Dir, "trusted-state.json") }

func (s Store) goodPath() string   { return s.configPath() + ".good" }
func (s Store) brokenPath() string { return s.configPath() + ".broken" }

// Config reads the list; a missing file is an empty list with the setting on.
// A file that cannot be read gives the last good copy, and without one the
// empty list and an error.
func (s Store) Config() (Config, error) {
	c, err := readConfig(s.configPath())
	if err == nil {
		return c, nil
	}
	if good, goodErr := readConfig(s.goodPath()); goodErr == nil && exists(s.goodPath()) {
		return good, nil
	}
	return Config{Enabled: true}, err
}

// Damaged reports whether the saved list cannot be read.
func (s Store) Damaged() bool {
	_, err := readConfig(s.configPath())
	return err != nil
}

func readConfig(path string) (Config, error) {
	c := Config{Enabled: true}
	err := readJSON(path, &c)
	return c, err
}

func exists(path string) bool {
	_, err := os.Stat(path)
	return err == nil
}

// SetConfig validates and saves the list. A damaged one is kept beside it.
func (s Store) SetConfig(c Config) error {
	if err := c.Validate(); err != nil {
		return err
	}
	if c.Networks == nil {
		c.Networks = []Network{}
	}
	if s.Damaged() {
		if data, err := os.ReadFile(s.configPath()); err == nil {
			if err := os.WriteFile(s.brokenPath(), data, 0o600); err != nil {
				return err
			}
		}
	}
	if err := writeJSON(s.configPath(), c); err != nil {
		return err
	}
	return writeJSON(s.goodPath(), c)
}

// State reads the state; a missing or unreadable file is the empty state.
func (s Store) State() State {
	var st State
	if readJSON(s.statePath(), &st) != nil {
		return State{}
	}
	return st
}

// SetState saves the state.
func (s Store) SetState(st State) error { return writeJSON(s.statePath(), st) }

func readJSON(path string, v any) error {
	data, err := os.ReadFile(path)
	if errors.Is(err, os.ErrNotExist) {
		return nil
	}
	if err != nil {
		return err
	}
	return json.Unmarshal(data, v)
}

// writeJSON replaces a file atomically, and durably: without the syncs a
// power cut can leave it empty.
func writeJSON(path string, v any) error {
	data, err := json.Marshal(v)
	if err != nil {
		return err
	}
	tmp := path + ".tmp"
	file, err := os.OpenFile(tmp, os.O_WRONLY|os.O_CREATE|os.O_TRUNC, 0o600)
	if err != nil {
		return err
	}
	_, err = file.Write(data)
	if err == nil {
		err = file.Sync()
	}
	if closed := file.Close(); err == nil {
		err = closed
	}
	if err != nil {
		return err
	}
	if err := os.Rename(tmp, path); err != nil {
		return err
	}
	dir, err := os.Open(filepath.Dir(path))
	if err != nil {
		return err
	}
	defer dir.Close()
	return dir.Sync()
}
