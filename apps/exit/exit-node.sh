#!/bin/sh
# Entry point of the tailscale container: offers the exit node only while proton-pack's tunnel
# is up, and never lets a device's internet traffic out any other way.
set -eu
trap 'exit 0' TERM INT

health() { wget -q -T 5 -O /dev/null "http://127.0.0.1:3000$1" 2> /dev/null; }

# tailscaled starts after the first connection: proton-pack puts its routing rules ahead of all
# existing ones, and ahead of tailscaled's they would send tailnet traffic to Proton.
#
# When proton-pack restarts, it gets a new network namespace and this one is dead. Ending here,
# and in the loop below, makes Docker start this container again in the new one.
until health /health/ready; do
  health /health || exit 1
  sleep 5
done

# If proton0 ever goes away, traffic would leave through the lab's own uplink. The rule is in the
# mangle table because tailscaled puts its own accept rules first in the filter table. It uses
# the nftables variants because most hosts no longer load the legacy tables.
for tables in iptables-nft ip6tables-nft; do
  # A host without IPv6 has nothing to guard there.
  [ "$tables" = iptables-nft ] || [ -e /proc/net/if_inet6 ] || continue
  "$tables" -t mangle -C FORWARD -i tailscale0 ! -o proton0 -j DROP 2> /dev/null ||
    "$tables" -t mangle -A FORWARD -i tailscale0 ! -o proton0 -j DROP
done

/usr/local/bin/containerboot &
boot=$!
offered=unknown
while kill -0 "$boot" 2> /dev/null && health /health; do
  if health /health/ready; then ready=true; else ready=false; fi
  if [ "$offered" != "$ready" ] && tailscale status --peers=false > /dev/null 2>&1; then
    tailscale set --advertise-exit-node="$ready" && offered=$ready
  fi
  sleep 5
done
exit 1
