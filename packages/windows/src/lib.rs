//! The Windows interfaces ZTNET uses, behind safe functions, so the apps themselves stay without
//! unsafe code. Empty on other systems, apart from the description of a filter.

mod filter;

/// The pipes of ZTNET's service. Only administrators can create one with this prefix, so what
/// answers there is ZTNET.
pub const FIREWALL_PIPE: &str = r"\\.\pipe\ProtectedPrefix\Administrators\ZTNET\firewall";
pub const NETWORK_PIPE: &str = r"\\.\pipe\ProtectedPrefix\Administrators\ZTNET\network";

#[cfg(windows)]
mod apps;
#[cfg(windows)]
mod dns;
#[cfg(windows)]
mod network;
#[cfg(windows)]
mod pipe;
#[cfg(windows)]
mod security;
#[cfg(windows)]
mod service;
#[cfg(windows)]
mod session;
#[cfg(windows)]
mod wfp;

pub use crate::filter::{Action, Condition, Direction, Filter};

#[cfg(windows)]
pub use crate::apps::{Icon, StartApp, start_apps};
#[cfg(windows)]
pub use crate::dns::{DnsAnswer, watch_dns};
#[cfg(windows)]
pub use crate::network::{
    Route, on_address_change, routes, set_unicast_interface, unicast_interface, wifi_name,
};
#[cfg(windows)]
pub use crate::pipe::{Connection, Listener, Stream, connect};
#[cfg(windows)]
pub use crate::security::private_directory;
#[cfg(windows)]
pub use crate::service::{Service, install, run, stop, uninstall};
#[cfg(windows)]
pub use crate::session::{User, signed_in};
#[cfg(windows)]
pub use crate::wfp::{Drops, Engine, Lifetime, app_id};
