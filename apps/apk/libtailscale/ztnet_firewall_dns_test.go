// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

//go:build !ztnet_nofirewall

package libtailscale

import (
	"net/netip"
	"slices"
	"testing"
)

func TestFirewallDNSServers(t *testing.T) {
	config := "bad 127.0.0.1 0.0.0.0 ::1 :: ::ffff:127.0.0.1 ::ffff:0.0.0.0 " +
		"192.0.2.53 fe80::53%wlan0 2001:db8::53\n198.51.100.53 search.example"
	want := []netip.Addr{
		netip.MustParseAddr("192.0.2.53"),
		netip.MustParseAddr("fe80::53%wlan0"),
		netip.MustParseAddr("2001:db8::53"),
	}
	if got := firewallDNSServers(config); !slices.Equal(got, want) {
		t.Errorf("resolvers = %v, want %v", got, want)
	}
	if got := firewallDNSServers("bad 127.0.0.1 ::"); got != nil {
		t.Errorf("unusable resolvers should leave Android's defaults, got %v", got)
	}
}
