// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

//go:build ztnet_nofirewall

package backup

import (
	"encoding/json"
	"testing"
)

func TestNoFirewallSkipsSavedRules(t *testing.T) {
	current, err := readFirewallRules(nil)
	if err != nil {
		t.Fatal(err)
	}
	var imported firewallRules
	if err := json.Unmarshal([]byte(`{"apps":[{"app":"com.example.app","mode":"block"}]}`), &imported); err != nil {
		t.Fatal(err)
	}
	restored, skipped := supportedFirewallRules(current, imported, nil)
	if len(restored.Apps) != 0 || len(skipped) != 1 {
		t.Fatalf("restore would apply rules or omit the skipped notice: %+v, %v", restored, skipped)
	}
}
