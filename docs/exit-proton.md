# ProtonVPN Exit Node

[`apps/exit`](../apps/exit) runs an exit node in the lab that leaves through ProtonVPN ([ADR-007](adr/007-provider-exits.md)), on Podman with the [Quadlet files](../apps/exit/quadlet) or on Docker with the [Compose file](../apps/exit/compose.yaml): the [proton-pack](https://github.com/atb00ker/proton-pack) container holds the Proton session and its WireGuard tunnel, and the official Tailscale container shares its network and offers itself to the tailnet. Members pick it like any other exit node, on hosted Tailscale and Headscale; nothing changes in the ZTNET clients.

| Traffic of a device using the exit | Path |
| --- | --- |
| Internet, and DNS that the exit answers | Lab, then ProtonVPN |
| Tailnet devices | Direct, as without an exit |
| The device's own LAN | Direct ([LAN access](access.md#lan-access-through-an-exit-node)) |

The connections between the exit and the devices (Tailscale's own encrypted packets, control server and relays) use the lab's uplink, not the Proton tunnel.

## Requirements

- An always-on x86-64 Linux host with WireGuard in the kernel (Linux 5.6 or later) and `/dev/net/tun`, and either Podman 4.9 or later with systemd, or Docker Compose. Leave IPv6 off on the container network, as it is by default: Proton hands out IPv4 only.
- Root. The containers set up routes and the tunnel, so on Podman they are system services, beside whatever runs rootless.
- A Proton account. Each exit node uses one of its VPN connections.
- The [reference policy](access.md#access-policy), or your own with `tag:exit` in `autoApprovers.exitNode`.

## Set Up

Build the proton-pack image from its repository root; it has no published image. On Docker the command is `docker build` with the same arguments.

```sh
sudo podman build -f apps/api/Dockerfile -t proton-pack .
```

Create an auth key with the tag `tag:exit`, on hosted Tailscale under Settings, Keys, or on Headscale:

```sh
headscale preauthkeys create --user <admin user id> --tags tag:exit --expiration 1h
```

Put it and a random proton-pack administrator token in files only root can read:

```sh
sudo install -d -m 0700 /etc/ztnet-exit
openssl rand -hex 32 | sudo install -m 0600 /dev/stdin /etc/ztnet-exit/admin-token
sudo install -m 0600 /dev/stdin /etc/ztnet-exit/tailscale-auth-key   # paste the key, then Ctrl+D
```

The country is a two-letter code in lower case, here `ch`; the node is named after it (`exit-proton-ch`). For hosted Tailscale, leave out the lines and variables with `TS_LOGIN_SERVER`.

### On Podman

```sh
cd apps/exit
sudo install -m 0644 exit-node.sh tunnel-resolv.conf /etc/ztnet-exit/
echo TS_LOGIN_SERVER=https://headscale.example.com | sudo tee /etc/ztnet-exit/env
sudo install -D -m 0644 -t /etc/containers/systemd quadlet/*
sudo ln -s exit-proton@.container /etc/containers/systemd/exit-proton@ch.container
sudo systemctl daemon-reload
sudo systemctl start exit-proton@ch
sudo podman exec -it exit-proton-ch /server login
```

The link is what starts the country at boot. `exit-proton@ch` holds the tunnel and brings `exit-proton-tailscale@ch` with it; starting, stopping or restarting the first does the same to the second.

### On Docker

```sh
cd apps/exit
export PROTON_COUNTRY=ch TS_LOGIN_SERVER=https://headscale.example.com
docker compose up -d
docker compose exec protonvpn /server login
```

### After Either

The login asks for the Proton account, password and second factor, and stores only the session, in the volume of the `protonvpn` container. The exit joins the tailnet within a minute of the tunnel coming up. The auth key is needed only that once; afterwards the node's identity is in the Tailscale container's volume.

## Countries

Each country is its own exit node, so members choose a country by choosing the exit. Repeat the steps from the link on (Podman) or the last three commands (Docker) with another country, and an auth key that is still valid. Each country has its own containers and volumes, and signs in to Proton once. proton-pack picks the best server in the country and moves to another when it stops answering.

## When the Tunnel Is Down

- Traffic waits in the tunnel interface; it never falls back to the lab's own uplink. If the interface itself is gone, a firewall rule in the container drops the traffic. The Proton Pack firewall allows forwarded IPv4 traffic only through `proton0`. The Tailscale sidecar uses Proton's DNS resolver at `10.2.0.1`, so DNS queries it answers for the tailnet also stop when the tunnel drops. The broker uses its own marked DNS path for Proton control requests.
- About three minutes after Proton's last answer the exit is withdrawn, and it is offered again once the tunnel is back. A device that still has it selected has no internet until then, or until it picks another exit.
- The exit joins the tailnet only after Proton first connects.
- Both containers come back by themselves after a crash or a reboot. On Docker, run `docker compose up -d` after stopping `protonvpn` by hand: Docker does not start the Tailscale container again while the network it joins is gone.

`sudo journalctl -u exit-proton@ch` or `docker compose logs protonvpn` says why a connection fails; an expired session means running `/server login` again.

## Logs

Neither container records traffic ([ADR-004](adr/004-no-traffic-logs.md)), and Tailscale's log upload is off (`--no-logs-no-support`).

## Test

`sudo scripts/test-exit-proton.sh <docker|podman> <tailscaled> <tailscale> <headscale>` runs this recipe with a stand-in for ProtonVPN, a local Headscale and two real devices, and checks the paths and failures above ([docs/dev.md](dev.md)). It does not sign in to Proton.
