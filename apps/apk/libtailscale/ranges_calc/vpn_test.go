// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

package ranges_calc

import (
	"errors"
	"fmt"
	"net/netip"
	"slices"
	"testing"
)

type testBuilder struct {
	added, excluded []netip.Prefix
	fail            netip.Prefix
}

var errRoute = errors.New("builder rejected route")

func (builder *testBuilder) AddRoute(address string, bits int32) error {
	route := netip.PrefixFrom(netip.MustParseAddr(address), int(bits))
	if route == builder.fail {
		return errRoute
	}
	builder.added = append(builder.added, route)
	return nil
}

func (builder *testBuilder) ExcludeRoute(address string, bits int32) error {
	route := netip.PrefixFrom(netip.MustParseAddr(address), int(bits))
	if route == builder.fail {
		return errRoute
	}
	builder.excluded = append(builder.excluded, route)
	return nil
}

func (builder *testBuilder) captures(address string) bool {
	addr := netip.MustParseAddr(address)
	matches := func(route netip.Prefix) bool { return route.Contains(addr) }
	return slices.ContainsFunc(builder.added, matches) && !slices.ContainsFunc(builder.excluded, matches)
}

func TestVPNCapture(t *testing.T) {
	prefix := netip.MustParsePrefix
	defaults := []netip.Prefix{prefix("0.0.0.0/0"), prefix("::/0")}
	local := []netip.Prefix{prefix("10.0.0.9/24"), prefix("fd00::9/64"), prefix("127.0.0.1/32"), prefix("::1/128")}
	tunnel := []netip.Prefix{prefix("100.64.0.8/10"), prefix("10.42.0.8/16"), prefix("fd7a:115c:a1e0::8/48")}
	exit := slices.Concat(tunnel, defaults)
	for _, sdk := range []int{32, 33} {
		for _, test := range []struct {
			name        string
			capture     Capture
			routes      []netip.Prefix
			public, lan bool
		}{
			{"network", Tunnel, tunnel, false, false},
			{"network-exit", Tunnel, exit, true, false},
			// Before API 33 the legacy firewall adds missing defaults after subtraction.
			{"legacy", LegacyFirewall, tunnel, true, sdk < 33},
			{"legacy-exit", LegacyFirewall, exit, true, false},
			{"all", AllTraffic, tunnel, true, true},
			{"all-exit", AllTraffic, exit, true, true},
		} {
			t.Run(fmt.Sprintf("sdk%d/%s", sdk, test.name), func(t *testing.T) {
				vpn := VPN{
					SDK: sdk, Capture: test.capture,
					Routes: slices.Clone(test.routes), LocalRoutes: slices.Clone(local),
				}
				var builder testBuilder
				if err := vpn.Apply(&builder, t.Logf); err != nil {
					t.Fatal(err)
				}
				if !slices.Equal(vpn.Routes, test.routes) || !slices.Equal(vpn.LocalRoutes, local) {
					t.Fatal("VPN changed the engine's tunnel or bypass routes")
				}
				if test.capture == AllTraffic && !slices.Equal(builder.added, defaults) {
					t.Fatalf("want both defaults once, got %v", builder.added)
				}
				var excluded []netip.Prefix
				if sdk >= 33 && test.capture != AllTraffic {
					excluded = []netip.Prefix{prefix("10.0.0.0/24"), prefix("fd00::/64")}
				}
				if !slices.Equal(builder.excluded, excluded) {
					t.Fatalf("excluded %v, want %v", builder.excluded, excluded)
				}
				for _, route := range builder.added {
					if route != route.Masked() {
						t.Fatalf("unmasked route %v", route)
					}
				}
				// Representative peers from Palladium's android-routes-v2.json, 26141c63.
				builder.check(t, true, "100.64.0.8", "100.64.0.9", "10.42.0.8", "fd7a:115c:a1e0::8")
				builder.check(t, test.public, "198.51.100.8", "2001:db8::8", "fe80::8")
				builder.check(t, test.lan, "10.0.0.8", "10.0.0.9", "fd00::8")
			})
		}
	}
}

func (builder *testBuilder) check(t *testing.T, want bool, addresses ...string) {
	t.Helper()
	for _, address := range addresses {
		if builder.captures(address) != want {
			t.Errorf("capture of %s should be %t", address, want)
		}
	}
}

func TestVPNDefaults(t *testing.T) {
	defaults := []netip.Prefix{netip.MustParsePrefix("0.0.0.0/0"), netip.MustParsePrefix("::/0")}
	for _, sdk := range []int{32, 33} {
		for _, existing := range defaults {
			var builder testBuilder
			vpn := VPN{SDK: sdk, Capture: LegacyFirewall, Routes: []netip.Prefix{existing}}
			if err := vpn.Apply(&builder, t.Logf); err != nil {
				t.Fatal(err)
			}
			if len(builder.added) != 2 || !slices.Contains(builder.added, defaults[0]) || !slices.Contains(builder.added, defaults[1]) {
				t.Errorf("SDK %d starting with %v: want one default per family, got %v", sdk, existing, builder.added)
			}
		}
	}
}

func TestVPNRouteFailures(t *testing.T) {
	prefix := netip.MustParsePrefix
	for _, test := range []struct {
		vpn  VPN
		fail netip.Prefix
	}{
		{VPN{Capture: AllTraffic}, prefix("0.0.0.0/0")},
		{VPN{Capture: AllTraffic}, prefix("::/0")},
		{VPN{SDK: 33, LocalRoutes: []netip.Prefix{prefix("10.0.0.8/24")}}, prefix("10.0.0.0/24")},
		{VPN{SDK: 32, Routes: []netip.Prefix{prefix("fd00::8/64")}}, prefix("fd00::/64")},
	} {
		builder := testBuilder{fail: test.fail}
		if err := test.vpn.Apply(&builder, t.Logf); !errors.Is(err, errRoute) {
			t.Errorf("failure adding %v returned %v", test.fail, err)
		}
	}
}
