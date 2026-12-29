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

// The shared Android bridge keeps the same API. A build without the firewall
// passes Tailscale its original TUN and never starts a VPN for the firewall.
var unavailableFirewall = errors.New("this version of ZTNET has no firewall")

var (
	firewallChanged <-chan struct{}
	firewallRetry   <-chan struct{}
	firewallRefresh <-chan struct{}
)

func SetFirewallHost(FirewallHost, string) error { return nil }
func FirewallEnabled() bool                      { return false }
func FirewallRefresh()                           {}
func FirewallRules() (string, error)             { return "", unavailableFirewall }
func FirewallSetRules(string) error              { return unavailableFirewall }
func FirewallSetOn(bool) error                   { return unavailableFirewall }
func FirewallActivity() (string, error)          { return "", unavailableFirewall }
func FirewallStatus() string                     { return `{"supported":false,"mode":"off"}` }

func (b *backend) firewallCloseTUNs()      { b.CloseTUNs() }
func (b *backend) firewallNetworkChanged() {}
func (b *backend) startFirewallOnly()      {}
func (b *backend) firewallFallback() bool  { return false }
func firewallBuilt(error)                  {}
func closeFirewallOnly()                   {}

func (b *backend) firewallAddRoutes(VPNServiceBuilder, *router.Config) error { return nil }
func (b *backend) firewallReconfigure(*router.Config, *dns.OSConfig) error   { return nil }
func (b *backend) firewallRestore(*router.Config, *dns.OSConfig) error       { return nil }

func (b *backend) firewallWrap(dev tun.Device, _ *router.Config, _ *dns.OSConfig) tun.Device {
	return dev
}
