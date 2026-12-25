//! The network this Mac is on, and the answers of a system without a firewall.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use crate::control::Request;
use crate::desktop::preference;
use crate::network::{Attached, System};
use crate::trusted::leads_to_internet;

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
        let table = |family: &str| {
            Command::new("/usr/sbin/netstat")
                .args(["-rn", "-f", family])
                .stdin(Stdio::null())
                .output()
                .inspect_err(|error| tracing::warn!(%error, "trusted.routes.unknown"))
                .ok()
                .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
        };
        let ipv4 = outside(&table("inet")?, false);
        let ipv6_only = ipv4.is_none();
        let (gateway, interface) = match ipv4 {
            Some(found) => found,
            None => outside(&table("inet6")?, true)?,
        };
        let interface = nix::net::if_::if_nametoindex(interface.as_str()).ok()?;
        Some(Attached {
            ssid: String::new(),
            // An IPv6 router's address holds only on its link, which a check cannot name.
            router: gateway
                .parse::<Ipv4Addr>()
                .ok()
                .map(|gateway| format!("{gateway}:443")),
            interface,
            ipv6_only,
        })
    }
}

/// The gateway and the interface of the first way to the internet outside a tunnel, in the
/// routing table of one family.
fn outside(table: &str, ipv6: bool) -> Option<(String, String)> {
    let routes: Vec<(IpAddr, u8, &str, &str)> = table
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let (destination, gateway) = (fields.next()?, fields.next()?);
            let interface = fields.nth(1)?;
            // A default route to a bridge of virtual machines or sharing has no router.
            if gateway.starts_with("link#")
                || TUNNELS.iter().any(|name| interface.starts_with(name))
            {
                return None;
            }
            let (address, prefix) = match destination {
                "default" => ("", 0),
                other => {
                    let (address, prefix) = other.split_once('/')?;
                    (address, prefix.parse().ok()?)
                }
            };
            // Only the prefix matters, and whether an IPv6 route is all of the internet.
            let address = match address.parse::<Ipv6Addr>() {
                Ok(address) => address.into(),
                Err(_) if ipv6 => Ipv6Addr::UNSPECIFIED.into(),
                Err(_) => Ipv4Addr::UNSPECIFIED.into(),
            };
            Some((address, prefix, gateway, interface))
        })
        .collect();
    routes
        .iter()
        .filter(|(_, prefix, ..)| *prefix <= 4)
        .find(|(.., interface)| {
            leads_to_internet(
                routes
                    .iter()
                    .filter(|other| other.3 == *interface)
                    .map(|other| (other.0, other.1)),
            )
        })
        .map(|(_, _, gateway, interface)| ((*gateway).to_string(), (*interface).to_string()))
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
            outside(table, false),
            Some(("192.168.1.1".to_string(), "en0".to_string()))
        );
        assert_eq!(outside("127  127.0.0.1  UCS  lo0\n", false), None);
        let halves = "0/1  10.0.0.1  UGSc  en0\n128.0/1  10.0.0.1  UGSc  en0\n";
        assert!(outside(halves, false).is_some());
        assert!(outside("0/1  10.0.0.1  UGSc  en0\n", false).is_none());
        assert!(outside("default  fe80::1%en0  UGcg  en0\n", true).is_some());
    }
}
