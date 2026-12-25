// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

package firewall

import (
	"encoding/json"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
)

// TestSharedVectors checks the vectors the Linux helper checks too.
func TestSharedVectors(t *testing.T) {
	data, err := os.ReadFile("../../../../spec/firewall/vectors.json")
	if err != nil {
		t.Fatal(err)
	}
	var vectors struct {
		Rules json.RawMessage `json:"rules"`
		Cases []struct {
			Name       string     `json:"name"`
			Connection Connection `json:"connection"`
			Expect     Verdict    `json:"expect"`
		} `json:"cases"`
	}
	if err := json.Unmarshal(data, &vectors); err != nil {
		t.Fatal(err)
	}
	_, policy, err := ParseRules(vectors.Rules)
	if err != nil {
		t.Fatal(err)
	}
	if len(vectors.Cases) == 0 {
		t.Fatal("no cases")
	}
	for _, c := range vectors.Cases {
		if got := policy.Verdict(c.Connection); !reflect.DeepEqual(got, c.Expect) {
			t.Errorf("%s: got %+v, want %+v", c.Name, got, c.Expect)
		}
	}
}

func TestValidationRefusesBadDocuments(t *testing.T) {
	cases := []struct{ json, message string }{
		{`{"apps":[{"app":"firefox","mode":"limit"}]}`, "lists no sites"},
		{`{"apps":[{"app":"firefox","mode":"block","sites":["a.com"]}]}`, "only Only These Sites"},
		{`{"apps":[{"app":"a","mode":"allow"},{"app":"a","mode":"block"}]}`, "more than one rule"},
		{`{"apps":[{"app":"x","mode":"limit","sites":["10.0.0.0/33"]}]}`, "neither a domain"},
		{`{"apps":[{"app":"x","mode":"limit","sites":["*.example.com"]}]}`, "neither a domain"},
		{`{"apps":[{"app":"x","mode":"limit","sites":["1.2.3"]}]}`, "neither a domain"},
		{`{"apps":[{"app":"../x","mode":"allow"}]}`, "not an application ID"},
		{`{"apps":[{"app":"/usr/bin/../x","mode":"allow"}]}`, "not an application ID"},
		{`{"apps":[{"app":"a","mode":"allow","extra":1}]}`, "unknown field"},
		{`{"apps":[{"app":"a","mode":"deny"}]}`, "unknown mode"},
		{`{"apps":[{"app":"a","mode":"allow","networks":{"wifi":false}}]}`, "both wifi and mobile"},
		{`{"apps":[]} {}`, "trailing data"},
	}
	for _, c := range cases {
		_, _, err := ParseRules([]byte(c.json))
		if err == nil || !strings.Contains(err.Error(), c.message) {
			t.Errorf("%s: got %v, want %q", c.json, err, c.message)
		}
	}
}

func TestSitesAreNormalized(t *testing.T) {
	_, policy, err := ParseRules([]byte(`{"apps":[{"app":"org.mozilla.firefox","mode":"limit",
		"sites":["Example.COM.","10.1.2.3/8","2001:db8::1/32","192.0.2.7","example.com"]}]}`))
	if err != nil {
		t.Fatal(err)
	}
	app := policy.Apps[0]
	if !reflect.DeepEqual(app.Domains, []string{"example.com"}) {
		t.Errorf("domains %v", app.Domains)
	}
	var prefixes []string
	for _, p := range app.Prefixes {
		prefixes = append(prefixes, p.String())
	}
	if want := []string{"10.0.0.0/8", "192.0.2.7/32", "2001:db8::/32"}; !reflect.DeepEqual(prefixes, want) {
		t.Errorf("prefixes %v, want %v", prefixes, want)
	}
	if !app.Lists("www.example.com") || !app.Lists("example.com") || app.Lists("badexample.com") {
		t.Error("domain matching")
	}
}

func TestDamagedRules(t *testing.T) {
	const saved = `{"apps":[{"app":"org.example.app","mode":"block"}]}`
	for name, damage := range map[string]string{"empty": "", "cut": saved[:20]} {
		for _, copied := range []bool{true, false} {
			dir := t.TempDir()
			host := &fakeHost{}
			open := func() *Firewall {
				fw, err := New(dir, host, func(int) bool { return true }, t.Logf)
				if err != nil {
					t.Fatal(err)
				}
				return fw
			}
			fw := open()
			if err := fw.SetRules([]byte(saved)); err != nil {
				t.Fatal(err)
			}
			fw.Close()
			os.WriteFile(filepath.Join(dir, rulesFile), []byte(damage), 0o600)
			if !copied {
				os.Remove(filepath.Join(dir, goodFile))
			}

			fw = open()
			status := fw.Status()
			want := 0
			if copied {
				want = 1
			}
			if !status.Damaged || status.Apps != want {
				t.Errorf("%s, copy %v: %+v", name, copied, status)
			}
			if kept, err := os.ReadFile(filepath.Join(dir, brokenFile)); err != nil || string(kept) != damage {
				t.Errorf("%s: the damaged file was not kept: %q %v", name, kept, err)
			}
			if err := fw.SetRules([]byte(saved)); err != nil {
				t.Errorf("%s: saving does not work: %v", name, err)
			}
			fw.Close()
			fw = open()
			if status := fw.Status(); status.Damaged || status.Apps != 1 {
				t.Errorf("%s: after the repair: %+v", name, status)
			}
			fw.Close()
		}
	}
}
