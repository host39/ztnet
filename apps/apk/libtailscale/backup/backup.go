// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

// Package backup saves this device's ZTNET configuration to one document and
// restores it (#52, docs/backup.md): firewall rules, trusted networks and
// network settings, without keys or sign-in state. The Linux `ztnet` command
// writes the same format; spec/backup/vectors.json holds the shared cases.
package backup

import (
	"bytes"
	"cmp"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/url"
	"reflect"
	"strings"
	"time"
	"unicode"

	"github.com/tailscale/tailscale-android/libtailscale/trusted"
	"tailscale.com/ipn"
	"tailscale.com/ipn/ipnstate"
	"tailscale.com/tailcfg"
)

const (
	format   = "ztnet-backup"
	version  = 1
	platform = "android"
	autoExit = "auto:any"
)

// Document is the backup file.
type Document struct {
	Format              string         `json:"format"`
	Version             int            `json:"version"`
	Platform            string         `json:"platform"`
	Created             string         `json:"created"`
	Firewall            *firewallRules `json:"firewall,omitempty"`
	FirewallUnavailable bool           `json:"firewall_unavailable,omitempty"`
	Trusted             trusted.Config `json:"trusted"`
	Network             Network        `json:"network"`
}

// Network is the part of Tailscale's settings the member chooses.
type Network struct {
	ControlURL string `json:"control_url"`
	// ExitNode is the exit node's full tailnet name, "auto:any", or empty.
	ExitNode          string `json:"exit_node"`
	ExitNodeLANAccess bool   `json:"exit_node_lan_access"`
	AcceptDNS         bool   `json:"accept_dns"`
	AcceptRoutes      bool   `json:"accept_routes"`
}

// Device is what a backup reads and a restore changes.
type Device interface {
	Rules() (string, error)
	SetRules(document string) error
	Trusted() (trusted.Config, error)
	SetTrusted(trusted.Config) error
	// Paused reports whether something is paused on a trusted network now.
	Paused() bool
	Prefs() ipn.PrefsView
	Status() *ipnstate.Status
	EditPrefs(*ipn.MaskedPrefs) error
}

// Parse reads a backup made on this platform and checks all of it.
func Parse(data []byte) (Document, error) {
	var head struct {
		Format   string
		Version  int
		Platform string
	}
	if err := json.Unmarshal(data, &head); err != nil {
		return Document{}, fmt.Errorf("the file cannot be read: %w", err)
	}
	switch {
	case head.Format != format:
		return Document{}, errors.New("not a ZTNET backup")
	case head.Version != version:
		return Document{}, fmt.Errorf("unknown format version %d", head.Version)
	case head.Platform != platform:
		return Document{}, fmt.Errorf("made on %q, not %s", head.Platform, platform)
	}
	var d Document
	decoder := json.NewDecoder(bytes.NewReader(data))
	decoder.DisallowUnknownFields()
	if err := decoder.Decode(&d); err != nil {
		return Document{}, err
	}
	if _, err := decoder.Token(); err != io.EOF {
		return Document{}, errors.New("trailing data")
	}
	// Missing lists would remove everything the device has.
	if (d.Firewall != nil && d.Firewall.Apps == nil) || d.Trusted.Networks == nil || d.Trusted.Home == "" {
		return Document{}, errors.New("the file is not complete")
	}
	if strings.ContainsFunc(d.Created, unicode.IsControl) {
		return Document{}, errors.New("its date is not allowed")
	}
	if d.Firewall != nil {
		if d.FirewallUnavailable && len(d.Firewall.Apps) != 0 {
			return Document{}, errors.New("the backup marks the firewall as unavailable but contains firewall rules")
		}
		if err := validateFirewallRules(*d.Firewall); err != nil {
			return Document{}, err
		}
	}
	if err := d.Trusted.Validate(); err != nil {
		return Document{}, err
	}
	return d, d.Network.validate()
}

func (n Network) validate() error {
	u, err := url.Parse(n.ControlURL)
	if err != nil || (u.Scheme != "https" && u.Scheme != "http") || u.Host == "" || u.User != nil ||
		strings.ContainsFunc(n.ControlURL, unicode.IsControl) {
		return errors.New("the control server must be an http(s) URL")
	}
	if strings.ContainsFunc(n.ExitNode, func(r rune) bool { return unicode.IsSpace(r) || unicode.IsControl(r) }) {
		return errors.New("the exit node is not a device name")
	}
	return nil
}

// Create returns the device's configuration.
func Create(device Device, now time.Time) (Document, error) {
	rules, err := readFirewallRules(device)
	if err != nil {
		return Document{}, err
	}
	list, err := device.Trusted()
	if err != nil {
		return Document{}, err
	}
	if list.Networks == nil {
		list.Networks = []trusted.Network{}
	}
	if list.Home == "" {
		list.Home = trusted.HomePause
	}
	return Document{
		Format:              format,
		Version:             version,
		Platform:            platform,
		Created:             now.UTC().Format("2006-01-02 15:04:05 UTC"),
		Firewall:            &rules,
		FirewallUnavailable: !backupFirewallEnabled,
		Trusted:             list,
		Network:             network(device.Prefs(), device.Status(), list.ExitOnly() && device.Paused()),
	}, nil
}

// network reads the settings. exitPaused: the exit node is off only because
// this is a trusted network, so the one that comes back on leaving counts.
func network(prefs ipn.PrefsView, status *ipnstate.Status, exitPaused bool) Network {
	n := Network{
		ControlURL:        cmp.Or(prefs.ControlURL(), ipn.DefaultControlURL),
		ExitNodeLANAccess: prefs.ExitNodeAllowLANAccess(),
		AcceptDNS:         prefs.CorpDNS(),
		AcceptRoutes:      prefs.RouteAll(),
	}
	if prefs.AutoExitNode().IsSet() {
		n.ExitNode = autoExit
		return n
	}
	id := prefs.ExitNodeID()
	if id == "" && exitPaused {
		id = prefs.InternalExitNodePrior()
	}
	for _, peer := range status.Peer {
		if id != "" && peer.ID == id {
			n.ExitNode = deviceName(peer)
		}
	}
	return n
}

func deviceName(peer *ipnstate.PeerStatus) string { return strings.TrimSuffix(peer.DNSName, ".") }

// Preview is what a restore would do.
type Preview struct {
	Current Document `json:"current"`
	Backup  Document `json:"backup"`
	// Skipped names what this network does not have.
	Skipped []string `json:"skipped"`
}

// Plan checks a backup against the device without changing anything.
func Plan(device Device, data []byte, now time.Time) (Preview, *ipn.MaskedPrefs, error) {
	wanted, err := Parse(data)
	if err != nil {
		return Preview{}, nil, fmt.Errorf("the backup cannot be restored: %w", err)
	}
	current, err := Create(device, now)
	if err != nil {
		return Preview{}, nil, err
	}
	exitChanges := current.Trusted.ExitOnly() && wanted.Network.ExitNode != current.Network.ExitNode
	if device.Paused() && (wanted.Trusted.Home != current.Trusted.Home || exitChanges) {
		return Preview{}, nil, errors.New("the backup changes what is paused right now; restore it after leaving the trusted network, or after turning Pause At Home off")
	}
	change, skipped := change(device.Status(), wanted.Network, current.Network)
	if wanted.FirewallUnavailable {
		if backupFirewallEnabled {
			skipped = append(skipped, "firewall rules: the backup was made without a firewall")
		}
		wanted.Firewall = nil
	} else if !backupFirewallEnabled && wanted.Firewall != nil {
		if len(wanted.Firewall.Apps) != 0 {
			skipped = append(skipped, "firewall rules: skipped in this ZTNET variant")
		}
		wanted.Firewall = nil
	} else if backupFirewallEnabled && wanted.Firewall == nil {
		skipped = append(skipped, "firewall rules: not included in the backup")
	}
	return Preview{Current: current, Backup: wanted, Skipped: skipped}, change, nil
}

func change(status *ipnstate.Status, wanted, now Network) (*ipn.MaskedPrefs, []string) {
	skipped := []string{}
	mp := &ipn.MaskedPrefs{
		Prefs: ipn.Prefs{
			ExitNodeAllowLANAccess: wanted.ExitNodeLANAccess,
			CorpDNS:                wanted.AcceptDNS,
			RouteAll:               wanted.AcceptRoutes,
		},
		ExitNodeAllowLANAccessSet: true,
		CorpDNSSet:                true,
		RouteAllSet:               true,
	}
	if wanted.ControlURL != now.ControlURL {
		switch status.BackendState {
		case "", ipn.NoState.String(), ipn.NeedsLogin.String():
			mp.ControlURL, mp.ControlURLSet = wanted.ControlURL, true
		default:
			skipped = append(skipped, fmt.Sprintf("the control server %s: this device is signed in to %s", wanted.ControlURL, now.ControlURL))
		}
	}
	if wanted.ExitNode == now.ExitNode {
		return mp, skipped
	}
	var id tailcfg.StableNodeID
	var auto ipn.ExitNodeExpression
	switch wanted.ExitNode {
	case "":
	case autoExit:
		auto = ipn.AnyExitNode
	default:
		for _, peer := range status.Peer {
			if peer.ExitNodeOption && deviceName(peer) == wanted.ExitNode {
				id = peer.ID
			}
		}
		if id == "" {
			return mp, append(skipped, fmt.Sprintf("the exit node %s: this network has no such exit node", wanted.ExitNode))
		}
	}
	mp.ExitNodeID, mp.AutoExitNode = id, auto
	mp.ExitNodeIDSet, mp.ExitNodeIPSet, mp.AutoExitNodeSet = true, true, true
	return mp, skipped
}

// Restore replaces the device's configuration, all of it or nothing.
func Restore(device Device, data []byte, now time.Time) (Preview, error) {
	plan, prefs, err := Plan(device, data, now)
	if err != nil {
		return Preview{}, err
	}
	// Prefs are one change, so they come last and need no undo.
	err = apply(device, plan.Current, plan.Backup)
	if err == nil {
		err = device.EditPrefs(prefs)
	}
	if err == nil {
		return plan, nil
	}
	previous := plan.Current
	if plan.Backup.Firewall == nil {
		previous.Firewall = nil
	}
	if undo := apply(device, plan.Backup, previous); undo != nil {
		return Preview{}, fmt.Errorf("%w; bringing the previous configuration back failed too: %w", err, undo)
	}
	return Preview{}, fmt.Errorf("%w; the previous configuration is back", err)
}

func apply(device Device, from, to Document) error {
	// Unchanged rules are left alone: Android before 10 has no firewall to set them in.
	if backupFirewallEnabled && to.Firewall != nil && !reflect.DeepEqual(from.Firewall, to.Firewall) {
		rules, err := json.Marshal(to.Firewall)
		if err != nil {
			return err
		}
		if err := device.SetRules(string(rules)); err != nil {
			return err
		}
	}
	return device.SetTrusted(to.Trusted)
}
