// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

//go:build ztnet_nofirewall

package backup

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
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
	var header struct {
		Version json.RawMessage `json:"version"`
	}
	if err := json.Unmarshal(data, &header); err != nil {
		return err
	}
	if len(header.Version) != 0 {
		return rules.readVersioned(data)
	}
	type document firewallRules
	decoder := json.NewDecoder(bytes.NewReader(data))
	decoder.DisallowUnknownFields()
	return decoder.Decode((*document)(rules))
}

// Check the versioned wire shape only. Palladium owns policy evaluation and
// these rules are discarded before applying a network-only restore.
func (rules *firewallRules) readVersioned(data []byte) error {
	var document firewallRules
	var version json.RawMessage
	if err := decodeFirewallObject(data, map[string]any{
		"version": &version, "apps": &document.Apps,
	}); err != nil {
		return err
	}
	if !bytes.Equal(version, []byte("1")) && !bytes.Equal(version, []byte("2")) {
		return errors.New("unknown firewall policy version")
	}
	for i, entry := range document.Apps {
		if err := checkFirewallApp(entry); err != nil {
			return fmt.Errorf("firewall app %d: %w", i+1, err)
		}
	}
	*rules = document
	return nil
}

func checkFirewallApp(data []byte) error {
	var name, mode string
	var sites []*string
	var networks json.RawMessage
	var skipExit bool
	if err := decodeFirewallObject(data, map[string]any{
		"app": &name, "mode": &mode, "sites": &sites, "networks": &networks, "skip_exit": &skipExit,
	}); err != nil {
		return err
	}
	if name == "" || mode == "" {
		return errors.New("app and mode are required")
	}
	for _, site := range sites {
		if site == nil {
			return errors.New("sites must contain strings")
		}
	}
	if len(networks) != 0 && !bytes.Equal(networks, []byte("null")) {
		var wifi, mobile *bool
		if err := decodeFirewallObject(networks, map[string]any{"wifi": &wifi, "mobile": &mobile}); err != nil {
			return err
		}
		if wifi == nil || mobile == nil {
			return errors.New("networks needs both wifi and mobile")
		}
	}
	return nil
}

func decodeFirewallObject(data []byte, fields map[string]any) error {
	decoder := json.NewDecoder(bytes.NewReader(data))
	start, err := decoder.Token()
	if err != nil {
		return err
	}
	if start != json.Delim('{') {
		return errors.New("firewall policy must be an object")
	}
	for decoder.More() {
		token, err := decoder.Token()
		if err != nil {
			return err
		}
		name := token.(string)
		field, known := fields[name]
		if !known {
			return fmt.Errorf("unknown firewall policy field %q", name)
		}
		if field == nil {
			return fmt.Errorf("duplicate firewall policy field %q", name)
		}
		fields[name] = nil
		var value json.RawMessage
		if err := decoder.Decode(&value); err != nil {
			return err
		}
		if name != "networks" && bytes.Equal(value, []byte("null")) {
			return fmt.Errorf("firewall policy field %q cannot be null", name)
		}
		if err := json.Unmarshal(value, field); err != nil {
			return fmt.Errorf("firewall policy field %q: %w", name, err)
		}
	}
	_, err = decoder.Token()
	return err
}
