//! The network this Mac is on, and the answers of a system without a firewall.

use std::net::Ipv4Addr;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use crate::control::Request;
use crate::desktop::preference;
use crate::network::{Attached, System};

/// Interfaces of tunnels, Tailscale's among them.
const TUNNELS: [&str; 3] = ["utun", "ipsec", "ppp"];

pub struct Mac;

impl System for Mac {
    /// A backup holds the rules on every system; here there are none.
    fn firewall(&self, request: Request) -> Result<Value, String> {
        match request {
            Request::Rules => Ok(json!({ "apps": [] })),
            _ => Err("ZTNET has no firewall on macOS".into()),
        }
    }

    fn disconnect(&self) -> Result<(), String> {
        preference("WantRunning", false.into()).map(drop)
    }

    /// macOS tells the Wi-Fi name only to apps that may know the location, which ZTNET does not
    /// ask for. The router check tells networks apart without it.
    fn attached() -> Option<Attached> {
        let table = Command::new("/usr/sbin/netstat")
            .args(["-rn", "-f", "inet"])
            .stdin(Stdio::null())
            .output()
            .inspect_err(|error| tracing::warn!(%error, "trusted.routes.unknown"))
            .ok()?;
        let (gateway, interface) = gateway(&String::from_utf8_lossy(&table.stdout))?;
        let interface = nix::net::if_::if_nametoindex(interface.as_str()).ok()?;
        Some(Attached {
            ssid: String::new(),
            router: Some(format!("{gateway}:443")),
            interface,
        })
    }
}

/// The router of the first way to the internet outside a tunnel, and its interface.
fn gateway(table: &str) -> Option<(Ipv4Addr, String)> {
    table.lines().find_map(|line| {
        let mut fields = line.split_whitespace();
        let (destination, gateway) = (fields.next()?, fields.next()?);
        let interface = fields.nth(1)?;
        if destination != "default" || TUNNELS.iter().any(|name| interface.starts_with(name)) {
            return None;
        }
        Some((gateway.parse().ok()?, interface.to_string()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_router_outside_the_tunnel() {
        let table = "\
Routing tables

Internet:
Destination        Gateway            Flags               Netif Expire
default            link#22            UCSg                utun4
default            10.8.0.1           UGScIg              utun6
default            192.168.1.1        UGScIg                en0
default            192.168.2.1        UGScIg                en7
127                127.0.0.1          UCS                   lo0
";
        assert_eq!(
            gateway(table),
            Some((Ipv4Addr::new(192, 168, 1, 1), "en0".to_string()))
        );
        assert_eq!(gateway("127  127.0.0.1  UCS  lo0\n"), None);
    }
}
