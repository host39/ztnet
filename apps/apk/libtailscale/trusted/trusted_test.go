// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

package trusted

import (
	"encoding/json"
	"os"
	"testing"
)

// TestSharedVectors checks the vectors the Linux `ztnet` command checks too.
func TestSharedVectors(t *testing.T) {
	data, err := os.ReadFile("../../../../spec/trusted/vectors.json")
	if err != nil {
		t.Fatal(err)
	}
	var vectors struct {
		Cases []struct {
			Name   string `json:"name"`
			State  State  `json:"state"`
			Event  Event  `json:"event"`
			Expect struct {
				State  State  `json:"state"`
				Action string `json:"action"`
			} `json:"expect"`
		} `json:"cases"`
	}
	if err := json.Unmarshal(data, &vectors); err != nil {
		t.Fatal(err)
	}
	if len(vectors.Cases) == 0 {
		t.Fatal("no cases")
	}
	for _, c := range vectors.Cases {
		st, action := Step(c.State, c.Event)
		if st != c.Expect.State || action != c.Expect.Action {
			t.Errorf("%s: got %+v %q, want %+v %q", c.Name, st, action, c.Expect.State, c.Expect.Action)
		}
	}
}

const pinA = "sha256//47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU="

func TestMatch(t *testing.T) {
	c := Config{Enabled: true, Networks: []Network{
		{Name: "Home", SSID: "Lab39", Check: "192.168.1.1:443", Pin: pinA},
		{Name: "Wired", Check: "192.168.1.1:443", Pin: pinA},
	}}
	probes := 0
	answer := func(pin string) func(string) string {
		return func(string) string { probes++; return pin }
	}
	if got := Match(c, "Lab39", answer(pinA)); got != "Home" {
		t.Errorf("name and pin: got %q", got)
	}
	if got := Match(c, "", answer(pinA)); got != "Home" {
		t.Errorf("unreadable Wi-Fi name, pin decides: got %q", got)
	}
	if got := Match(c, "Copycat", answer(pinA)); got != "Wired" {
		t.Errorf("other Wi-Fi name skips the entry with a name: got %q", got)
	}
	probes = 0
	if got := Match(c, "Lab39", answer("sha256//other")); got != Untrusted {
		t.Errorf("a copied name without the router's key: got %q", got)
	}
	if probes != 1 {
		t.Errorf("one check per host:port, got %d probes", probes)
	}
	if got := Match(c, "Lab39", answer("")); got != Untrusted {
		t.Errorf("no answer: got %q", got)
	}
}

func TestValidate(t *testing.T) {
	ok := Network{Name: "Home", Check: "[fd00::1]:443", Pin: pinA}
	if err := (Config{Networks: []Network{ok}}).Validate(); err != nil {
		t.Errorf("valid: %v", err)
	}
	for name, n := range map[string]Network{
		"empty name":   {Check: ok.Check, Pin: ok.Pin},
		"reserved":     {Name: Untrusted, Check: ok.Check, Pin: ok.Pin},
		"no port":      {Name: "a", Check: "192.168.1.1", Pin: ok.Pin},
		"bad port":     {Name: "a", Check: "192.168.1.1:0", Pin: ok.Pin},
		"short pin":    {Name: "a", Check: ok.Check, Pin: "sha256//AAAA"},
		"other digest": {Name: "a", Check: ok.Check, Pin: "sha1//" + pinA[8:]},
	} {
		if err := (Config{Networks: []Network{n}}).Validate(); err == nil {
			t.Errorf("%s: accepted", name)
		}
	}
	for _, home := range []string{"", HomePause, HomeExit} {
		if err := (Config{Home: home}).Validate(); err != nil {
			t.Errorf("home %q: %v", home, err)
		}
	}
	if err := (Config{Home: "elsewhere"}).Validate(); err == nil {
		t.Error("unknown home accepted")
	}
	if err := (Config{Networks: []Network{ok, ok}}).Validate(); err == nil {
		t.Error("duplicate names accepted")
	}
}

func TestStore(t *testing.T) {
	s := Store{Dir: t.TempDir()}
	c, err := s.Config()
	if err != nil || !c.Enabled || len(c.Networks) != 0 {
		t.Fatalf("empty store: %+v %v", c, err)
	}
	if s.State() != (State{}) {
		t.Fatal("empty state")
	}
	want := Config{Enabled: false, Networks: []Network{{Name: "Home", Check: "192.168.1.1:443", Pin: pinA}}}
	if err := s.SetConfig(want); err != nil {
		t.Fatal(err)
	}
	if got, _ := s.Config(); got.Enabled || len(got.Networks) != 1 || got.Networks[0] != want.Networks[0] {
		t.Errorf("config round trip: %+v", got)
	}
	if err := s.SetConfig(Config{Networks: []Network{{Name: ""}}}); err == nil {
		t.Error("invalid config saved")
	}
	if err := s.SetState(State{Paused: "Home"}); err != nil {
		t.Fatal(err)
	}
	if s.State().Paused != "Home" {
		t.Error("state round trip")
	}
}

func TestPinOf(t *testing.T) {
	// SHA-256 of nothing, so the format matches curl's --pinnedpubkey.
	if got := PinOf(nil); got != pinA {
		t.Errorf("got %s", got)
	}
}

func TestDamagedList(t *testing.T) {
	list := Config{Enabled: true, Networks: []Network{{Name: "Home", Check: "192.168.1.1:443", Pin: pinA}}}
	for _, damage := range []string{"", `{"enabled":tr`} {
		for _, copied := range []bool{true, false} {
			s := Store{Dir: t.TempDir()}
			if err := s.SetConfig(list); err != nil {
				t.Fatal(err)
			}
			if err := os.WriteFile(s.configPath(), []byte(damage), 0o600); err != nil {
				t.Fatal(err)
			}
			if !copied {
				os.Remove(s.goodPath())
			}
			got, err := s.Config()
			if !s.Damaged() || (err == nil) != copied || (len(got.Networks) == 1) != copied {
				t.Errorf("%q, copy %v: %+v %v", damage, copied, got, err)
			}
			if err := s.SetConfig(list); err != nil || s.Damaged() {
				t.Errorf("%q: saving does not repair: %v", damage, err)
			}
			if kept, err := os.ReadFile(s.brokenPath()); err != nil || string(kept) != damage {
				t.Errorf("%q: the damaged file was not kept: %q %v", damage, kept, err)
			}
		}
	}
}
