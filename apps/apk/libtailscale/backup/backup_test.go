// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

package backup

import (
	"encoding/json"
	"errors"
	"os"
	"reflect"
	"slices"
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
		_, err := Parse(encode(t, v.Valid))
		if !backupFirewallEnabled && c.Path == "/firewall/apps" {
			if err != nil {
				t.Errorf("%s: network-only restore should treat unapplied rules as opaque: %v", c.Name, err)
			}
			continue
		}
		if err == nil {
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
	if backupFirewallEnabled && len(plan.Skipped) != 0 {
		t.Errorf("skipped %v", plan.Skipped)
	} else if !backupFirewallEnabled &&
		(len(plan.Skipped) != 1 || !strings.Contains(plan.Skipped[0], "skipped in this ZTNET variant") || device.rules != `{"apps":[]}`) {
		t.Errorf("network-only restore did not preserve the firewall rules: %v, %s", plan.Skipped, device.rules)
	}
	if device.prefs.ExitNodeID != "n2" {
		t.Errorf("exit node %q", device.prefs.ExitNodeID)
	}
	saved, err := Create(device, now)
	if err != nil {
		t.Fatal(err)
	}
	want, _ := Parse(valid)
	if !backupFirewallEnabled {
		rules, err := readFirewallRules(nil)
		if err != nil {
			t.Fatal(err)
		}
		want.Firewall = &rules
		want.FirewallUnavailable = true
	}
	if !reflect.DeepEqual(saved, want) {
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

func TestAbsentFirewallRulesNeverReplaceSavedRules(t *testing.T) {
	device := newFake("Running")
	device.rules = `{"apps":[{"app":"org.example.previous","mode":"block"}]}`
	before := device.rules
	backup := load(t).Valid
	delete(backup, "firewall")
	plan, err := Restore(device, encode(t, backup), now)
	if err != nil {
		t.Fatal(err)
	}
	if device.rules != before || plan.Backup.Firewall != nil {
		t.Fatalf("a network-only backup touched the saved rules: %+v", plan)
	}
	backup["firewall"] = map[string]any{"apps": []any{}}
	if _, err := Restore(device, encode(t, backup), now); err != nil {
		t.Fatal(err)
	}
	want := before
	if backupFirewallEnabled {
		want = `{"apps":[]}`
	}
	if device.rules != want {
		t.Fatalf("restoring an explicit empty list: got %s, want %s", device.rules, want)
	}
}

func TestPreserveRulesFromNetworkOnlyBackup(t *testing.T) {
	device := newFake("Running")
	saved := `{"apps":[{"app":"com.example.app","mode":"block"}]}`
	device.rules = saved
	backup := load(t).Valid
	backup["firewall_unavailable"] = true
	if _, err := Parse(encode(t, backup)); err == nil {
		t.Fatal("accepted firewall rules in a backup marked unavailable")
	}
	backup["firewall"] = map[string]any{"apps": []any{}}
	plan, err := Restore(device, encode(t, backup), now)
	if err != nil {
		t.Fatal(err)
	}
	if device.rules != saved || plan.Backup.Firewall != nil ||
		(backupFirewallEnabled && len(plan.Skipped) != 1) {
		t.Fatalf("a network-only backup touched the saved rules or omitted the skipped notice: %s, %+v", device.rules, plan)
	}
	if !backupFirewallEnabled {
		exported, err := Create(device, now)
		if err != nil {
			t.Fatal(err)
		}
		if !exported.FirewallUnavailable || exported.Firewall == nil ||
			exported.Firewall.Apps == nil || len(exported.Firewall.Apps) != 0 {
			t.Fatalf("network-only backup must export the unavailable marker and an empty list: %+v", exported)
		}
	}
}

func TestVersionedFirewallBackup(t *testing.T) {
	const policy = `{"version":2,"apps":[
		{"app":"org.example.allowlist","mode":"limit","sites":["10.0.0.8","fd00::8","peer.example"],
		 "networks":{"wifi":true,"mobile":false}},
		{"app":"org.example.denylist","mode":"except","sites":["100.64.0.8","198.51.100.8"],"skip_exit":true}
	]}`
	device := newFake("Running")
	device.rules = `{"apps":[{"app":"org.example.previous","mode":"block"}]}`
	saved := device.rules
	backup := load(t).Valid
	backup["firewall"] = json.RawMessage(policy)
	backup["network"].(map[string]any)["accept_dns"] = false
	device.prefs.CorpDNS = true
	plan, err := Restore(device, encode(t, backup), now)
	if backupFirewallEnabled {
		if err == nil || device.changed != 0 || !device.prefs.CorpDNS || device.rules != saved {
			t.Fatalf("the pinned Full engine must refuse v2 without changes: %+v, %v", plan, err)
		}
		return
	}
	if err != nil {
		t.Fatal(err)
	}
	if device.prefs.CorpDNS || device.rules != saved || device.changed != 2 ||
		plan.Backup.Firewall != nil || !slices.Contains(plan.Skipped, "firewall rules: skipped in this ZTNET variant") {
		t.Fatalf("network-only restore should skip v2 rules and apply DNS: %+v", plan)
	}
	backup["firewall"] = json.RawMessage(`{"version":2,"apps":[]}`)
	if _, err := Parse(encode(t, backup)); err != nil {
		t.Fatalf("an explicit empty v2 app list is valid: %v", err)
	}
	backup["firewall"] = json.RawMessage(`{"version":1,"apps":[{"app":"org.example.other","mode":"block"}]}`)
	plan, err = Restore(device, encode(t, backup), now)
	if err != nil || device.rules != saved || plan.Backup.Firewall != nil {
		t.Fatalf("network-only restore should also skip explicit v1 rules: %+v, %v", plan, err)
	}
}

func TestRejectsDamagedVersionedFirewallBackup(t *testing.T) {
	for name, policy := range map[string]string{
		"unknown version":            `{"version":3,"apps":[]}`,
		"string version":             `{"version":"2","apps":[]}`,
		"null version":               `{"version":null,"apps":[]}`,
		"duplicate version 1 then 2": `{"version":1,"version":2,"apps":[]}`,
		"duplicate version 2 then 1": `{"version":2,"version":1,"apps":[]}`,
		"missing apps":               `{"version":2}`,
		"null apps":                  `{"version":2,"apps":null}`,
		"invalid apps":               `{"version":2,"apps":{}}`,
		"duplicate apps":             `{"version":2,"apps":[],"apps":[]}`,
		"unknown policy key":         `{"version":2,"apps":[],"containers":[]}`,
		"null app entry":             `{"version":2,"apps":[null]}`,
		"missing mode":               `{"version":2,"apps":[{"app":"org.example.app"}]}`,
		"unknown app key":            `{"version":2,"apps":[{"app":"org.example.app","mode":"allow","activity":[]}]}`,
		"duplicate app key":          `{"version":2,"apps":[{"app":"org.example.app","mode":"allow","mode":"block"}]}`,
		"null site entry":            `{"version":2,"apps":[{"app":"org.example.app","mode":"limit","sites":[null]}]}`,
		"incomplete networks":        `{"version":2,"apps":[{"app":"org.example.app","mode":"allow","networks":{"wifi":true}}]}`,
	} {
		t.Run(name, func(t *testing.T) {
			backup := load(t).Valid
			backup["firewall"] = json.RawMessage(policy)
			device := newFake("Running")
			if _, err := Restore(device, encode(t, backup), now); err == nil || device.changed != 0 {
				t.Fatal("accepted a damaged versioned firewall document")
			}
		})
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
	skipped := 2
	if !backupFirewallEnabled {
		skipped++
	}
	if len(plan.Skipped) != skipped || device.prefs.ExitNodeID != "" || device.prefs.ControlURL != "https://headscale.example.lan" {
		t.Errorf("skipped %v, prefs %v", plan.Skipped, device.prefs)
	}
	device = newFake("NeedsLogin")
	if _, err := Restore(device, encode(t, d), now); err != nil || device.prefs.ControlURL != "https://other.example.lan" {
		t.Errorf("before the sign-in: %v, %v", err, device.prefs)
	}
}
