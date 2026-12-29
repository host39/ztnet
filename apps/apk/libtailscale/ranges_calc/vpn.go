// Copyright (c) Tailscale Inc & AUTHORS
// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: BSD-3-Clause AND PolyForm-Noncommercial-1.0.0

package ranges_calc

import "net/netip"

// Capture determines which packets enter the VPN before the firewall chooses a path.
type Capture uint8

const (
	Tunnel         Capture = iota
	LegacyFirewall         // Keep local exclusions and add missing default routes.
	AllTraffic             // Local bypass is decided inside the wrapped TUN.
)

// VPN holds Android's view of the routes, leaving the engine's routes intact.
type VPN struct {
	SDK                 int
	Routes, LocalRoutes []netip.Prefix
	Capture             Capture
}

// Builder is the routing part of Android’s VpnService.Builder.
type Builder interface {
	AddRoute(string, int32) error
	ExcludeRoute(string, int32) error
}

// Apply programs the routes before the VPN is established.
func (vpn VPN) Apply(builder Builder, logf func(string, ...any)) error {
	// ExcludeRoute wins over a default route. Older Android versions
	// remove those same local prefixes before calling AddRoute.
	if vpn.Capture == AllTraffic {
		return addDefaults(builder, nil)
	}
	if vpn.SDK >= 33 {
		if err := addRoutes(builder, vpn.Routes); err != nil {
			return err
		}
		for _, route := range vpn.LocalRoutes {
			addr := route.Addr()
			if addr.IsLoopback() {
				continue // Android rejects loopback exclusions in both families.
			}
			route = route.Masked()
			if err := builder.ExcludeRoute(route.Addr().String(), int32(route.Bits())); err != nil {
				return err
			}
		}

		logf("updateTUN: added %d routes (exclude-mode), localRoutes=%d", len(vpn.Routes), len(vpn.LocalRoutes))
	} else {
		// Older APIs: compute allowed-minus-disallowed prefixes and AddRoute them.
		prefixesV4, prefixesV6, err := Calculate(vpn.Routes, vpn.LocalRoutes)
		if err != nil {
			logf("updateTUN: route calculation error: %v", err)
			return err
		}

		if err := addRoutes(builder, prefixesV4); err != nil {
			return err
		}
		if err := addRoutes(builder, prefixesV6); err != nil {
			return err
		}

		logf(
			"updateTUN: added routes: v4=%d v6=%d total=%d (input routes=%d, localRoutes=%d)",
			len(prefixesV4),
			len(prefixesV6),
			len(prefixesV4)+len(prefixesV6),
			len(vpn.Routes),
			len(vpn.LocalRoutes),
		)
		logf("updateTUN: input routes: %v", vpn.Routes)
		logf("updateTUN: input local routes: %v", vpn.LocalRoutes)
		logf("updateTUN: effective routes v4: %v", prefixesV4)
		logf("updateTUN: effective routes v6: %v", prefixesV6)
	}

	if vpn.Capture == LegacyFirewall {
		return addDefaults(builder, vpn.Routes)
	}
	return nil
}

func addRoutes(builder Builder, routes []netip.Prefix) error {
	for _, route := range routes {
		// Android rejects non-zero host bits.
		route = route.Masked()
		if err := builder.AddRoute(route.Addr().String(), int32(route.Bits())); err != nil {
			return err
		}
	}
	return nil
}

// Capture IPv6 even on IPv4-only networks. Android can gain IPv6 without a VPN rebuild.
func addDefaults(builder Builder, routes []netip.Prefix) error {
	has4, has6 := false, false
	for _, route := range routes {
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
