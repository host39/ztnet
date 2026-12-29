// Copyright (c) ZTNET contributors
// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0

package libtailscale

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
