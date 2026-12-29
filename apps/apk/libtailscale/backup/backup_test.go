// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

//go:build !ztnet_nofirewall

package backup

import (
	"encoding/json"
	"errors"
	"os"
	"reflect"
	"strings"
	"testing"
	"time"

	"github.com/tailscale/tailscale-android/libtailscale/trusted"
	"tailscale.com/ipn"
	"tailscale.com/ipn/ipnstate"
	"tailscale.com/types/key"
)

var now = time.Date(2026, 12, 22, 8, 0, 0, 0, time.UTC)

type vectors struct {
	Valid   map[string]any `json:"valid"`
	Refused []struct {
		Name  string `json:"name"`
		Path  string `json:"path"`
		Value any    `json:"value"`
	} `json:"refused"`
}

func load(t *testing.T) vectors {
	t.Helper()
	data, err := os.ReadFile("../../../../spec/backup/vectors.json")
	if err != nil {
		t.Fatal(err)
	}
	var v vectors
	if err := json.Unmarshal(data, &v); err != nil {
		t.Fatal(err)
	}
	v.Valid["platform"] = platform
	return v
}

func encode(t *testing.T, v any) []byte {
	t.Helper()
	data, err := json.Marshal(v)
	if err != nil {
		t.Fatal(err)
	}
	return data
}

func TestVectors(t *testing.T) {
	valid := encode(t, load(t).Valid)
	d, err := Parse(valid)
	if err != nil {
		t.Fatal(err)
	}
	var again map[string]any
	if err := json.Unmarshal(encode(t, d), &again); err != nil {
		t.Fatal(err)
	}
	if want := load(t).Valid; !reflect.DeepEqual(again, want) {
		t.Errorf("written again: %v, want %v", again, want)
	}
	for i, c := range load(t).Refused {
		v := load(t)
		parent, parts := v.Valid, strings.Split(v.Refused[i].Path[1:], "/")
		for _, part := range parts[:len(parts)-1] {
			parent = parent[part].(map[string]any)
		}
		parent[parts[len(parts)-1]] = c.Value
		if _, err := Parse(encode(t, v.Valid)); err == nil {
			t.Errorf("%s: accepted", c.Name)
		}
	}
	for name, data := range map[string][]byte{
		"cut short":     valid[:len(valid)/2],
		"trailing data": append(valid[:len(valid):len(valid)], "{}"...),
		"empty":         nil,
	} {
		if _, err := Parse(data); err == nil {
			t.Errorf("%s: accepted", name)
		}
	}
}

type fake struct {
	rules   string
	list    trusted.Config
	paused  bool
	prefs   *ipn.Prefs
	state   string
	refuse  error
	changed int
}

func newFake(state string) *fake {
	prefs := ipn.NewPrefs()
	prefs.ControlURL = "https://headscale.example.lan"
	return &fake{rules: `{"apps":[]}`, list: trusted.Config{Enabled: true}, prefs: prefs, state: state}
}

func (f *fake) Rules() (string, error)           { return f.rules, nil }
func (f *fake) SetRules(d string) error          { f.rules = d; f.changed++; return nil }
func (f *fake) Trusted() (trusted.Config, error) { return f.list, nil }
func (f *fake) SetTrusted(c trusted.Config) error {
	f.list = c
	f.changed++
	return nil
}
func (f *fake) Paused() bool         { return f.paused }
func (f *fake) Prefs() ipn.PrefsView { return f.prefs.View() }
func (f *fake) Status() *ipnstate.Status {
	return &ipnstate.Status{BackendState: f.state, Peer: map[key.NodePublic]*ipnstate.PeerStatus{
		key.NewNode().Public(): {ID: "n1", DNSName: "nas.tailnet.example."},
		key.NewNode().Public(): {ID: "n2", DNSName: "exit.tailnet.example.", ExitNodeOption: true},
	}}
}
func (f *fake) EditPrefs(mp *ipn.MaskedPrefs) error {
	if f.refuse != nil {
		return f.refuse
	}
	f.prefs.ApplyEdits(mp)
	f.changed++
	return nil
}

func TestRoundTrip(t *testing.T) {
	valid := encode(t, load(t).Valid)
	device := newFake("Running")
	plan, err := Restore(device, valid, now)
	if err != nil {
		t.Fatal(err)
	}
	if len(plan.Skipped) != 0 {
		t.Errorf("skipped %v", plan.Skipped)
	}
	if device.prefs.ExitNodeID != "n2" {
		t.Errorf("exit node %q", device.prefs.ExitNodeID)
	}
	saved, err := Create(device, now)
	if err != nil {
		t.Fatal(err)
	}
	if want, _ := Parse(valid); !reflect.DeepEqual(saved, want) {
		t.Errorf("saved %+v, want %+v", saved, want)
	}

	// Paused at home: the exit node that comes back is the one to save.
	device.paused = true
	device.prefs.InternalExitNodePrior, device.prefs.ExitNodeID = "n2", ""
	if saved, _ = Create(device, now); saved.Network.ExitNode != "exit.tailnet.example" {
		t.Errorf("paused exit node %q", saved.Network.ExitNode)
	}
	empty, _ := Create(newFake("Running"), now)
	if _, err := Restore(device, encode(t, empty), now); err == nil {
		t.Error("the mode changed while paused")
	}
}

func TestNothingChangesOnFailure(t *testing.T) {
	valid := encode(t, load(t).Valid)
	device := newFake("Running")
	if _, err := Restore(device, valid[:100], now); err == nil || device.changed != 0 {
		t.Errorf("a damaged file: %v, %d changes", err, device.changed)
	}
	before, _ := Create(device, now)
	device.refuse = errors.New("refused")
	if _, err := Restore(device, valid, now); err == nil {
		t.Error("a refused change was accepted")
	}
	if after, _ := Create(device, now); !reflect.DeepEqual(after, before) {
		t.Errorf("after a refused change %+v, want %+v", after, before)
	}
}

func TestSkipsWhatTheNetworkLacks(t *testing.T) {
	d, err := Parse(encode(t, load(t).Valid))
	if err != nil {
		t.Fatal(err)
	}
	d.Network.ExitNode = "nas.tailnet.example"
	d.Network.ControlURL = "https://other.example.lan"
	device := newFake("Running")
	plan, err := Restore(device, encode(t, d), now)
	if err != nil {
		t.Fatal(err)
	}
	if len(plan.Skipped) != 2 || device.prefs.ExitNodeID != "" || device.prefs.ControlURL != "https://headscale.example.lan" {
		t.Errorf("skipped %v, prefs %v", plan.Skipped, device.prefs)
	}
	device = newFake("NeedsLogin")
	if _, err := Restore(device, encode(t, d), now); err != nil || device.prefs.ControlURL != "https://other.example.lan" {
		t.Errorf("before the sign-in: %v, %v", err, device.prefs)
	}
}

func TestPreserveRulesFromNetworkOnlyBackup(t *testing.T) {
	empty, err := Create(newFake("Running"), now)
	if err != nil {
		t.Fatal(err)
	}
	networkOnly := empty
	networkOnly.FirewallUnavailable = true
	device := newFake("Running")
	device.rules = `{"apps":[{"app":"com.example.app","mode":"block"}]}`
	saved := device.rules
	plan, err := Restore(device, encode(t, networkOnly), now)
	if err != nil {
		t.Fatal(err)
	}
	if device.rules != saved || len(plan.Skipped) != 1 {
		t.Fatalf("restore wrote firewall rules or omitted the skipped notice: %s, %v", device.rules, plan.Skipped)
	}
	if _, err := Restore(device, encode(t, empty), now); err != nil {
		t.Fatal(err)
	}
	if device.rules != `{"apps":[]}` {
		t.Fatalf("an explicit empty rule list did not clear the firewall: %s", device.rules)
	}
}
