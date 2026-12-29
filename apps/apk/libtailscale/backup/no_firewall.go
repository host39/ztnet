// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

//go:build ztnet_nofirewall

package backup

import (
	"bytes"
	"encoding/json"
)

const backupFirewallEnabled = false

// The network-only variants retain the version 1 backup envelope. Rules from
// Full are opaque here and restoring never changes the saved firewall state.
type firewallRules struct {
	Apps []json.RawMessage `json:"apps"`
}

func readFirewallRules(Device) (firewallRules, error) {
	return firewallRules{Apps: []json.RawMessage{}}, nil
}

func validateFirewallRules(rules firewallRules) error { return nil }

func (rules *firewallRules) UnmarshalJSON(data []byte) error {
	type document firewallRules
	decoder := json.NewDecoder(bytes.NewReader(data))
	decoder.DisallowUnknownFields()
	return decoder.Decode((*document)(rules))
}
