// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

//go:build ztnet_nofirewall

package backup

import "encoding/json"

const hasFirewall = false

// Keep the backup's wire format so this build can read network and trusted
// settings saved by a build with a firewall. Rules are never interpreted.
type firewallRules struct {
	Apps []json.RawMessage `json:"apps"`
}

func readFirewallRules(Device) (firewallRules, error) {
	return firewallRules{Apps: []json.RawMessage{}}, nil
}

func validateFirewallRules(firewallRules) error { return nil }

func supportedFirewallRules(current, wanted firewallRules, skipped []string) (firewallRules, []string) {
	if len(wanted.Apps) != 0 {
		skipped = append(skipped, "firewall rules: this version of ZTNET has no firewall")
	}
	return current, skipped
}
