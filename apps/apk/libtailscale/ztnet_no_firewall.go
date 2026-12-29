// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

//go:build ztnet_nofirewall

package libtailscale

import (
	"errors"

	"github.com/tailscale/wireguard-go/tun"
	"tailscale.com/net/dns"
	"tailscale.com/wgengine/router"
)

var errFirewallUnavailable = errors.New("firewall rules are available in ZTNET Full")

// Nil channels leave the optional service cases dormant in the backend loop.
var firewallChanged, firewallRefresh, firewallRetry <-chan struct{}

func SetFirewallHost(FirewallHost, string) error { return nil }
func FirewallEnabled() bool                      { return false }
func FirewallRefresh()                           {}
func FirewallSetRules(string) error              { return errFirewallUnavailable }
func FirewallSetOn(bool) error                   { return errFirewallUnavailable }
func FirewallRules() (string, error)             { return `{"apps":[]}`, nil }
func FirewallActivity() (string, error)          { return "[]", nil }
func FirewallStatus() string                     { return `{"mode":"off","supported":false}` }

func firewallBuilt(error)                   {}
func closeFirewallOnly()                    {}
func setFirewallSocketService(IPNService)   {}
func clearFirewallSocketService(IPNService) {}

func (b *backend) startFirewallOnly()      { b.devices.Shutdown() }
func (b *backend) firewallCloseTUNs()      { b.CloseTUNs() }
func (b *backend) firewallFallback() bool  { return false }
func (b *backend) firewallNetworkChanged() {}
func (b *backend) firewallAddRoutes(VPNServiceBuilder, *router.Config) error {
	return nil
}

func (b *backend) firewallWrap(dev tun.Device, _ *router.Config, _ *dns.OSConfig) tun.Device {
	return dev
}

func (b *backend) firewallReconfigure(*router.Config, *dns.OSConfig) error { return nil }
func (b *backend) firewallRestore(*router.Config, *dns.OSConfig) error     { return nil }
