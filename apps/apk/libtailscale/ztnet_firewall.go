// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

// ZTNET: the per-app firewall in the VPN service (ADR-003, #33). The filter
// itself is in package firewall; this file connects it to the Kotlin side
// and to the backend's TUN life cycle.

package libtailscale

import (
	"encoding/json"
	"errors"
	"log"
	"net"
	"net/netip"
	"slices"
	"strings"
	"sync"
	"time"

	"github.com/tailscale/tailscale-android/libtailscale/firewall"
	"github.com/tailscale/tailscale-android/libtailscale/ifaceparse"
	"github.com/tailscale/wireguard-go/tun"
	"tailscale.com/net/dns"
	"tailscale.com/wgengine/router"
)

// FirewallHost is implemented in Kotlin (io.github.host39.ztnet).
type FirewallHost interface {
	// Supported reports whether the device runs Android 10 or later, which
	// getConnectionOwnerUid needs.
	Supported() bool

	// ConnectionOwnerUID returns the UID that owns a TCP (6) or UDP (17)
	// connection, or -1.
	ConnectionOwnerUID(protocol int32, localIP string, localPort int32, remoteIP string, remotePort int32) int32

	// PackagesForUID returns the package names of a UID, one per line.
	PackagesForUID(uid int32) string

	// NetworkType returns the underlying network: "wifi", "mobile" or
	// "other".
	NetworkType() string

	// SplitTunnelJSON returns the inherited split tunnelling list as
	// {"allow":bool,"packages":[...]}; while the firewall is on it means
	// Skip Exit Node.
	SplitTunnelJSON() string
}

// Addresses of the VPN in firewall-only mode.
const (
	firewallOnlyAddr4 = "10.233.233.1"
	firewallOnlyAddr6 = "fd00:ec7e:2::1"
)

var ztnetFirewall struct {
	mu   sync.Mutex
	fw   *firewall.Firewall
	host FirewallHost
	err  error
	// only is the TUN device of firewall-only mode, while it runs, and
	// onlyDNS the DNS servers it was built with.
	only    tun.Device
	onlyDNS []netip.Addr
	// combined is true while the filter sits on Tailscale's open tunnel.
	combined bool
	// buildErr is why the last build of the firewall's own VPN failed, and
	// retry the timer for the next try, wait long after this one.
	buildErr error
	retry    *time.Timer
	wait     time.Duration
}

// firewallChanged asks the backend loop to rebuild the VPN after the
// firewall turned on or off.
var firewallChanged = make(chan struct{}, 1)

// firewallRetry asks the backend loop to try a failed build again.
var firewallRetry = make(chan struct{}, 1)

// firewallRefresh asks the backend loop to read the split tunnelling list again.
var firewallRefresh = make(chan struct{}, 1)

// FirewallRefresh applies a changed split tunnelling list, which means Skip
// Exit Node while the firewall is on, without building the VPN again.
func FirewallRefresh() {
	select {
	case firewallRefresh <- struct{}{}:
	default:
	}
}

// A failed build is repeated after retryFirst, then after twice as long each
// time, up to retryMost.
const (
	retryFirst = 3 * time.Second
	retryMost  = 5 * time.Minute
)

// firewallBuilt records how a build of the firewall's own VPN went and, after
// a failure, sets the timer for the next one.
func firewallBuilt(err error) {
	ztnetFirewall.mu.Lock()
	defer ztnetFirewall.mu.Unlock()
	ztnetFirewall.buildErr = err
	if ztnetFirewall.retry != nil {
		ztnetFirewall.retry.Stop()
		ztnetFirewall.retry = nil
	}
	if err == nil {
		ztnetFirewall.wait = 0
		return
	}
	ztnetFirewall.wait = min(max(2*ztnetFirewall.wait, retryFirst), retryMost)
	ztnetFirewall.retry = time.AfterFunc(ztnetFirewall.wait, func() {
		select {
		case firewallRetry <- struct{}{}:
		default:
		}
	})
}

// SetFirewallHost loads the firewall from dir. Kotlin calls it once per
// process, before any other firewall call.
func SetFirewallHost(host FirewallHost, dir string) error {
	ztnetFirewall.mu.Lock()
	defer ztnetFirewall.mu.Unlock()
	if ztnetFirewall.fw != nil {
		return nil
	}
	ztnetFirewall.host = host
	fw, err := firewall.New(dir, hostAdapter{host}, protectSocket, log.Printf)
	if err != nil {
		// A saved document that does not load stays on disk; the firewall
		// is off until a valid one replaces it, and status says why.
		log.Printf("firewall: %v", err)
		ztnetFirewall.err = err
		return err
	}
	ztnetFirewall.fw = fw
	return nil
}

func currentFirewall() *firewall.Firewall {
	ztnetFirewall.mu.Lock()
	defer ztnetFirewall.mu.Unlock()
	return ztnetFirewall.fw
}

func protectSocket(fd int) bool {
	s := vpnService.service
	return s != nil && s.Protect(int32(fd))
}

// FirewallEnabled reports whether the firewall is on: supported on this
// device, not turned off by the member, and some app has a rule.
func FirewallEnabled() bool {
	fw := currentFirewall()
	return fw != nil && ztnetFirewall.host.Supported() && fw.Enabled()
}

// FirewallRules returns the rule document.
func FirewallRules() (string, error) {
	fw := currentFirewall()
	if fw == nil {
		return "", firewallUnavailable()
	}
	return string(fw.Rules()), nil
}

// FirewallSetRules validates and saves a rule document and applies it.
func FirewallSetRules(document string) error {
	fw := currentFirewall()
	if fw == nil {
		return firewallUnavailable()
	}
	if !ztnetFirewall.host.Supported() {
		return errors.New("the firewall needs Android 10 or later")
	}
	return firewallApply(fw, func() error { return fw.SetRules([]byte(document)) })
}

// FirewallSetOn turns the firewall on or off; its rules stay.
func FirewallSetOn(on bool) error {
	fw := currentFirewall()
	if fw == nil {
		return firewallUnavailable()
	}
	return firewallApply(fw, func() error { return fw.SetOn(on) })
}

// firewallApply makes a change and has the VPN rebuilt if it turned the
// firewall on or off.
func firewallApply(fw *firewall.Firewall, change func() error) error {
	was := fw.Enabled()
	if err := change(); err != nil {
		return err
	}
	if was != fw.Enabled() {
		select {
		case firewallChanged <- struct{}{}:
		default:
		}
	}
	return nil
}

// FirewallActivity returns blocked attempts as JSON, most recent first.
func FirewallActivity() (string, error) {
	fw := currentFirewall()
	if fw == nil {
		return "", firewallUnavailable()
	}
	data, err := json.Marshal(fw.Activity())
	return string(data), err
}

// FirewallStatus returns the firewall's state as JSON. Kotlin adds the
// Always-on VPN and lockdown state.
func FirewallStatus() string {
	status := struct {
		firewall.Status
		Supported bool   `json:"supported"`
		Mode      string `json:"mode"`
		Error     string `json:"error,omitempty"`
		// VPNError is why the firewall's own VPN could not be built.
		VPNError string `json:"vpnError,omitempty"`
	}{}
	ztnetFirewall.mu.Lock()
	fw, host := ztnetFirewall.fw, ztnetFirewall.host
	only, combined := ztnetFirewall.only, ztnetFirewall.combined
	if ztnetFirewall.err != nil {
		status.Error = ztnetFirewall.err.Error()
	}
	if ztnetFirewall.buildErr != nil {
		status.VPNError = ztnetFirewall.buildErr.Error()
	}
	ztnetFirewall.mu.Unlock()
	status.Supported = host != nil && host.Supported()
	status.Mode = "off"
	if fw != nil {
		status.Status = fw.Status()
		switch {
		case only != nil:
			status.Mode = "firewall-only"
		// The mode comes from the VPN that is open: the routes outlive it.
		case combined && status.Enabled:
			status.Mode = "combined"
		}
	}
	data, _ := json.Marshal(status)
	return string(data)
}

func firewallUnavailable() error {
	ztnetFirewall.mu.Lock()
	defer ztnetFirewall.mu.Unlock()
	if ztnetFirewall.err != nil {
		return ztnetFirewall.err
	}
	return errors.New("the firewall is not loaded yet")
}

type hostAdapter struct{ host FirewallHost }

func (h hostAdapter) Owner(proto uint8, local, remote netip.AddrPort) int {
	return int(h.host.ConnectionOwnerUID(int32(proto), local.Addr().String(), int32(local.Port()), remote.Addr().String(), int32(remote.Port())))
}

func (h hostAdapter) Packages(uid int) []string {
	var out []string
	for _, p := range strings.Split(h.host.PackagesForUID(int32(uid)), "\n") {
		if p = strings.TrimSpace(p); p != "" {
			out = append(out, p)
		}
	}
	return out
}

func (h hostAdapter) Network() firewall.Medium {
	switch h.host.NetworkType() {
	case "wifi":
		return firewall.WiFi
	case "mobile":
		return firewall.Mobile
	}
	return ""
}

// firewallRoutes describes the VPN for the filter.
func (b *backend) firewallRoutes(rcfg *router.Config, dcfg *dns.OSConfig) firewall.Routes {
	var r firewall.Routes
	if rcfg != nil && len(rcfg.LocalAddrs) > 0 {
		r.Connected = true
		for _, route := range rcfg.Routes {
			if route.Bits() == 0 {
				r.Exit = true
				continue
			}
			r.Tailscale = append(r.Tailscale, route.Masked())
		}
		r.Bypass = append(r.Bypass, rcfg.LocalRoutes...)
	}
	if dcfg != nil {
		r.DNS = append(r.DNS, dcfg.Nameservers...)
	}
	r.LAN = b.firewallLAN()
	var split struct {
		Allow    bool     `json:"allow"`
		Packages []string `json:"packages"`
	}
	if host := ztnetFirewall.host; host != nil {
		if err := json.Unmarshal([]byte(host.SplitTunnelJSON()), &split); err != nil {
			log.Printf("firewall: split tunnelling list: %v", err)
		}
	}
	r.SplitAllow, r.Split = split.Allow, split.Packages
	return r
}

// firewallLAN returns the subnets of the underlying network's interface.
func (b *backend) firewallLAN() []netip.Prefix {
	var out []netip.Prefix
	for _, prefix := range b.underlyingPrefixes() {
		if firewall.LocalNetwork(prefix) {
			out = append(out, prefix.Masked())
		}
	}
	return out
}

// underlyingPrefixes returns the addresses, with their prefix lengths, of
// the underlying network's interface.
func (b *backend) underlyingPrefixes() []netip.Prefix {
	b.androidNetworkMu.RLock()
	ifname := b.androidNetwork.ifname
	b.androidNetworkMu.RUnlock()
	if ifname == "" {
		return nil
	}
	text, err := b.appCtx.GetInterfacesAsJson()
	if err != nil {
		log.Printf("firewall: interfaces: %v", err)
		return nil
	}
	ifaces, _, err := ifaceparse.ParseInterfacesJSONAsNetmon([]byte(text))
	if err != nil {
		log.Printf("firewall: interfaces: %v", err)
		return nil
	}
	var out []netip.Prefix
	for _, iface := range ifaces {
		if iface.Interface == nil || iface.Name != ifname {
			continue
		}
		addrs, _ := iface.Addrs()
		for _, addr := range addrs {
			ipnet, ok := addr.(*net.IPNet)
			if !ok {
				continue
			}
			ip, ok := netip.AddrFromSlice(ipnet.IP)
			if !ok {
				continue
			}
			bits, _ := ipnet.Mask.Size()
			if prefix, err := ip.Unmap().Prefix(bits); err == nil {
				out = append(out, netip.PrefixFrom(ip.Unmap(), prefix.Bits()))
			}
		}
	}
	return out
}

// firewallAddRoutes gives the VPN the default routes while the firewall is
// on, so every app passes the filter. IPv6 is routed also while the network
// has none, because it can get some without the VPN being built again.
func (b *backend) firewallAddRoutes(builder VPNServiceBuilder, rcfg *router.Config) error {
	if !FirewallEnabled() {
		return nil
	}
	has4, has6 := false, false
	for _, route := range rcfg.Routes {
		if route.Bits() == 0 {
			has4 = has4 || route.Addr().Is4()
			has6 = has6 || route.Addr().Is6()
		}
	}
	if !has4 {
		if err := builder.AddRoute("0.0.0.0", 0); err != nil {
			return err
		}
	}
	if !has6 {
		if err := builder.AddRoute("::", 0); err != nil {
			return err
		}
	}
	return nil
}

// firewallWrap puts the filter in front of Tailscale's TUN device while the
// firewall is on, and ends firewall-only mode.
func (b *backend) firewallWrap(dev tun.Device, rcfg *router.Config, dcfg *dns.OSConfig) tun.Device {
	closeFirewallOnly()
	fw := currentFirewall()
	if fw == nil || !FirewallEnabled() {
		return dev
	}
	fw.SetRoutes(b.firewallRoutes(rcfg, dcfg))
	wrapped := fw.Wrap(dev)
	firewallBuilt(nil) // a failed build of the other VPN no longer matters
	ztnetFirewall.mu.Lock()
	ztnetFirewall.combined = true
	ztnetFirewall.mu.Unlock()
	return wrapped
}

// startFirewallOnly runs the VPN for the firewall alone while Tailscale has
// no tunnel up (signed out, paused or not connected). It builds the VPN again
// when the underlying network's DNS servers changed, because firewall-only
// mode hands them to the apps. A tunnel that is still open is closed only
// once the new VPN filters.
func (b *backend) startFirewallOnly() {
	fw := currentFirewall()
	if fw == nil || !FirewallEnabled() || vpnService.service == nil {
		firewallBuilt(nil)
		b.devices.Shutdown()
		closeFirewallOnly()
		return
	}
	dcfg, _ := b.getDNSBaseConfig()
	ztnetFirewall.mu.Lock()
	current := ztnetFirewall.only != nil && slices.Equal(ztnetFirewall.onlyDNS, dcfg.Nameservers)
	ztnetFirewall.mu.Unlock()
	if current {
		firewallBuilt(nil)
		b.devices.Shutdown()
		return
	}
	err := b.establishFirewallOnly(fw, &dcfg)
	firewallBuilt(err)
	if err != nil {
		log.Printf("firewall: firewall-only VPN: %v", err)
	}
}

// firewallDNS returns the DNS servers for the VPN of the firewall alone.
func firewallDNS(dcfg dns.OSConfig) *dns.OSConfig {
	dcfg.Nameservers = firewall.VPNServers(dcfg.Nameservers, googleDNSServers)
	return &dcfg
}

// firewallCloseTUNs closes Tailscale's VPN. With the firewall on, the VPN of
// the firewall alone takes over first, so that nothing passes unfiltered.
func (b *backend) firewallCloseTUNs() {
	if !FirewallEnabled() || vpnService.service == nil {
		b.CloseTUNs()
		return
	}
	b.lastCfg = nil
	// Tailscale stops reading and writing. Should the build fail, the filter
	// stays on the old VPN and keeps the tailnet's packets to itself.
	b.devices.Down()
	ztnetFirewall.mu.Lock()
	fw := ztnetFirewall.fw
	kept := ztnetFirewall.combined
	ztnetFirewall.mu.Unlock()
	if kept {
		dcfg, _ := b.getDNSBaseConfig()
		fw.SetRoutes(b.firewallRoutes(nil, firewallDNS(dcfg)))
	}
	b.startFirewallOnly()
}

// firewallFallback keeps the firewall on a VPN of its own after the VPN with
// the tunnel could not be built. It reports whether the service is to stay.
func (b *backend) firewallFallback() bool {
	if !FirewallEnabled() || vpnService.service == nil {
		return false
	}
	b.firewallCloseTUNs()
	return true
}

func (b *backend) establishFirewallOnly(fw *firewall.Firewall, dcfg *dns.OSConfig) error {
	builder := vpnService.service.NewBuilder()
	if err := builder.SetMTU(defaultMTU); err != nil {
		return err
	}
	if err := builder.AddAddress(firewallOnlyAddr4, 32); err != nil {
		return err
	}
	if err := builder.AddAddress(firewallOnlyAddr6, 128); err != nil {
		return err
	}
	vpn := firewallDNS(*dcfg)
	for _, ns := range vpn.Nameservers {
		if err := builder.AddDNSServer(ns.String()); err != nil {
			return err
		}
	}
	if err := builder.AddRoute("0.0.0.0", 0); err != nil {
		return err
	}
	if err := builder.AddRoute("::", 0); err != nil {
		return err
	}
	parcelFD, err := builder.Establish()
	if err != nil {
		return err
	}
	if parcelFD == nil {
		return errVPNNotPrepared
	}
	fd, err := parcelFD.Detach()
	if err != nil {
		return err
	}
	dev, _, err := tun.CreateUnmonitoredTUNFromFD(int(fd))
	if err != nil {
		return err
	}
	fw.SetRoutes(b.firewallRoutes(nil, vpn))
	wrapped := fw.Wrap(dev)
	ztnetFirewall.mu.Lock()
	old := ztnetFirewall.only
	ztnetFirewall.only, ztnetFirewall.onlyDNS = wrapped, slices.Clone(dcfg.Nameservers)
	ztnetFirewall.combined = false
	ztnetFirewall.mu.Unlock()
	if old != nil {
		old.Close()
	}
	b.devices.Shutdown() // the tunnel's VPN, if it was still open
	vpnService.service.UpdateVpnStatus(true)
	log.Printf("firewall: firewall-only VPN established")
	return nil
}

// closeFirewallOnly closes firewall-only mode and forgets the filter on
// Tailscale's tunnel: whoever calls it closes that tunnel or builds it again.
func closeFirewallOnly() {
	ztnetFirewall.mu.Lock()
	only := ztnetFirewall.only
	ztnetFirewall.only, ztnetFirewall.onlyDNS, ztnetFirewall.combined = nil, nil, false
	ztnetFirewall.mu.Unlock()
	if only != nil {
		only.Close()
		log.Printf("firewall: firewall-only VPN closed")
	}
}

// firewallReconfigure rebuilds the VPN after the firewall turned on or off.
func (b *backend) firewallReconfigure(rcfg *router.Config, dcfg *dns.OSConfig) error {
	if vpnService.service == nil {
		return nil
	}
	if b.lastCfg != nil {
		// Tailscale's tunnel is up: build it again with or without the
		// firewall's routes and filter.
		b.lastCfg = nil
		return b.updateTUN(rcfg, dcfg)
	}
	b.startFirewallOnly()
	return nil
}

// firewallRestore builds the VPN again when the firewall is on and nothing
// filters: the service can be running without one.
func (b *backend) firewallRestore(rcfg *router.Config, dcfg *dns.OSConfig) error {
	ztnetFirewall.mu.Lock()
	filtering := ztnetFirewall.only != nil || ztnetFirewall.combined
	ztnetFirewall.mu.Unlock()
	if filtering || !FirewallEnabled() {
		return nil
	}
	return b.firewallReconfigure(rcfg, dcfg)
}

// firewallNetworkChanged makes every flow decided again on the new network.
func (b *backend) firewallNetworkChanged() {
	fw := currentFirewall()
	if fw == nil || !FirewallEnabled() {
		return
	}
	if b.lastCfg == nil {
		b.startFirewallOnly()
		dcfg, _ := b.getDNSBaseConfig()
		fw.SetRoutes(b.firewallRoutes(nil, firewallDNS(dcfg)))
		return
	}
	fw.SetRoutes(b.firewallRoutes(b.lastCfg, b.lastDNSCfg))
}
