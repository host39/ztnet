# ProtonVPN Exit Node

[`apps/exit/compose.yaml`](../apps/exit/compose.yaml) runs an exit node in the lab that leaves through ProtonVPN ([ADR-007](adr/007-provider-exits.md)): the [proton-pack](https://github.com/atb00ker/proton-pack) container holds the Proton session and its WireGuard tunnel, and the official Tailscale container shares its network and offers itself to the tailnet. Members pick it like any other exit node, on hosted Tailscale and Headscale; nothing changes in the ZTNET clients.

| Traffic of a device using the exit | Path |
| --- | --- |
| Internet, and DNS that the exit answers | Lab, then ProtonVPN |
| Tailnet devices | Direct, as without an exit |
| The device's own LAN | Direct ([LAN access](access.md#lan-access-through-an-exit-node)) |

The connections between the exit and the devices (Tailscale's own encrypted packets, control server and relays) use the lab's uplink, not the Proton tunnel.

## Requirements

- An always-on x86-64 Linux host with Docker Compose, WireGuard in the kernel (Linux 5.6 or later) and `/dev/net/tun`. Leave IPv6 off on the Docker network (Docker's default): Proton hands out IPv4 only.
- A Proton account. Each exit node uses one of its VPN connections.
- The [reference policy](access.md#access-policy), or your own with `tag:exit` in `autoApprovers.exitNode`.

## Set Up

Build the proton-pack image from its repository root; it has no published image.

```sh
docker build -f apps/api/Dockerfile -t proton-pack .
```

Create an auth key with the tag `tag:exit`, on hosted Tailscale under Settings, Keys, or on Headscale:

```sh
headscale preauthkeys create --user <admin user id> --tags tag:exit --expiration 1h
```

Put it and a random proton-pack administrator token in files only root can read. `PROTON_COUNTRY` is a two-letter code in lower case; the node is named after it (`exit-proton-ch`). Leave out `TS_LOGIN_SERVER` for hosted Tailscale.

```sh
sudo install -d -m 0700 /etc/ztnet-exit
openssl rand -hex 32 | sudo install -m 0600 /dev/stdin /etc/ztnet-exit/admin-token
sudo install -m 0600 /dev/stdin /etc/ztnet-exit/tailscale-auth-key   # paste the key, then Ctrl+D

cd apps/exit
export PROTON_COUNTRY=ch TS_LOGIN_SERVER=https://headscale.example.com
docker compose up -d
docker compose exec protonvpn /server login
```

The last command asks for the Proton account, password and second factor, and stores only the session, in the `protonvpn-state` volume. The exit joins the tailnet within a minute of the tunnel coming up. The auth key is needed only that once; afterwards the node's identity is in the `tailscale-state` volume.

## Countries

Each country is its own exit node, so members choose a country by choosing the exit. Repeat the last three commands with another `PROTON_COUNTRY`, and an auth key that is still valid; Compose keeps the projects and their volumes apart, and each signs in to Proton once. proton-pack picks the best server in the country and moves to another when it stops answering.

## When the Tunnel Is Down

- Traffic waits in the tunnel interface; it never falls back to the lab's own uplink. If the interface itself is gone, a firewall rule in the container drops the traffic. The rule covers what the exit forwards, not the DNS questions that it answers itself for devices: without the interface those can leave through the lab's own line until the exit is withdrawn.
- About three minutes after Proton's last answer the exit is withdrawn, and it is offered again once the tunnel is back. A device that still has it selected has no internet until then, or until it picks another exit.
- The exit joins the tailnet only after Proton first connects.
- Both containers come back by themselves after a crash or a reboot. After stopping `protonvpn` by hand, run `docker compose up -d`: Docker does not start the Tailscale container again while the network it joins is gone.

`docker compose logs protonvpn` says why a connection fails; an expired session means running `/server login` again.

## Logs

Neither container records traffic ([ADR-004](adr/004-no-traffic-logs.md)), and Tailscale's log upload is off (`--no-logs-no-support`).

## Test

`sudo scripts/test-exit-proton.sh <tailscaled> <tailscale> <headscale>` runs this recipe with a stand-in for ProtonVPN, a local Headscale and two real devices, and checks the paths and failures above ([docs/dev.md](dev.md)). It does not sign in to Proton.
