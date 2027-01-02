// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

//go:build !ztnet_nofirewall

package libtailscale

import (
	"net/netip"
	"strings"
)

// firewallDNSServers uses Android's configured resolvers. An empty list lets
// Android pick its defaults. The firewall never forces a DNS provider or blocks
// encrypted DNS transport to learn names.
func firewallDNSServers(platformConfig string) []netip.Addr {
	line, _, _ := strings.Cut(platformConfig, "\n")
	var configured []netip.Addr
	for _, value := range strings.Fields(line) {
		addr, err := netip.ParseAddr(value)
		if err != nil {
			continue
		}
		// Android rejects either address when establishing the VPN, including
		// IPv4-mapped forms. Preserve usable resolvers exactly as configured.
		if bare := addr.Unmap().WithZone(""); !bare.IsLoopback() && !bare.IsUnspecified() {
			configured = append(configured, addr)
		}
	}
	return configured
}
