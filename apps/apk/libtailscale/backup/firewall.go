// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

//go:build !ztnet_nofirewall

package backup

import "github.com/atb00ker/palladium/packages/firewall-android"

const backupFirewallEnabled = true

type firewallRules = firewall.Rules

func readFirewallRules(device Device) (firewallRules, error) {
	text, err := device.Rules()
	if err != nil {
		return firewallRules{}, err
	}
	rules, _, err := firewall.ParseRules([]byte(text))
	if rules.Apps == nil {
		rules.Apps = []firewall.AppRule{}
	}
	return rules, err
}

func validateFirewallRules(rules firewallRules) error {
	_, err := rules.Validate()
	return err
}
