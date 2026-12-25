//! Who asks the service, and the network Windows is on.

use serde_json::Value;
use ztnet_windows::{Connection, signed_in, wifi_name};

use crate::control::Request;
use crate::desktop::preference;
use crate::network::{Attached, System};
use crate::trusted::leads_to_internet;
use crate::windows::service::{Shared, answer};

const TAILSCALE: &str = "Tailscale";

/// This computer, for one request of a member or for the service itself.
pub struct Member<'a> {
    pub shared: &'a Shared,
    pub connection: Option<&'a Connection>,
    /// Whether the member sits at the computer.
    pub local: bool,
}

impl System for Member<'_> {
    fn firewall(&self, request: Request) -> Result<Value, String> {
        let response = answer(self.shared, request, self.local);
        if response.ok {
            Ok(response.result.unwrap_or_default())
        } else {
            Err(response.error.unwrap_or_default())
        }
    }

    /// On Windows a network belongs to the person who joined it.
    fn as_member<T>(&self, work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        match self.connection {
            Some(connection) => connection
                .as_client(work)
                .map_err(|error| format!("cannot act for you: {error}"))?,
            None => work(),
        }
    }

    /// Tailscale lets only the person who joined the network disconnect it. The service itself
    /// asks as whoever is signed in.
    fn disconnect(&self) -> Result<(), String> {
        let off = || preference("WantRunning", false.into()).map(|_| ());
        if self.connection.is_some() {
            return self.as_member(off);
        }
        let mut refused = "nobody is signed in to Windows".to_string();
        for user in signed_in().map_err(|error| error.to_string())? {
            match user.act(off).map_err(|error| error.to_string()).flatten() {
                Ok(()) => return Ok(()),
                Err(error) => refused = error,
            }
        }
        Err(refused)
    }

    fn attached() -> Option<Attached> {
        let routes = ztnet_windows::routes()
            .inspect_err(|error| tracing::warn!(%error, "trusted.routes.unknown"))
            .ok()?;
        let outside: Vec<_> = routes
            .into_iter()
            .filter(|route| !route.tunnel && route.interface != TAILSCALE)
            .collect();
        // IPv4 first; hardware before what is no tunnel, such as a Hyper-V switch.
        let route = outside
            .iter()
            .filter(|route| {
                leads_to_internet(
                    outside
                        .iter()
                        .filter(|other| {
                            other.interface_index == route.interface_index
                                && other.destination.is_ipv4() == route.destination.is_ipv4()
                        })
                        .map(|other| (other.destination, other.prefix)),
                ) && route.prefix <= 4
            })
            .min_by_key(|route| (!route.destination.is_ipv4(), !route.physical, route.metric))?;
        let ipv4 = route.destination.is_ipv4();
        Some(Attached {
            ssid: wifi_name(route.interface_id).unwrap_or_default(),
            // An IPv6 router's address holds only on its link, which a check cannot name.
            router: route
                .gateway
                .filter(|_| ipv4)
                .map(|gateway| format!("{gateway}:443")),
            interface: route.interface_index,
            ipv6_only: !ipv4,
        })
    }
}
