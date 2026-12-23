use std::net::IpAddr;

/// What one filter of the Windows Filtering Platform does. Conditions of the same kind are
/// alternatives; conditions of different kinds must all hold.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Filter {
    pub name: String,
    pub ipv4: bool,
    pub direction: Direction,
    pub action: Action,
    /// 0 to 15; the heaviest filter that matches decides.
    pub weight: u8,
    pub conditions: Vec<Condition>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    Outbound,
    Inbound,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    Permit,
    Block,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Condition {
    /// The program, as `app_id` names it.
    App(Vec<u8>),
    /// The other side's address, with the length of its prefix.
    Remote(IpAddr, u8),
    RemotePort(u16),
    Loopback,
    /// One of the accounts Windows runs its own services under.
    ServiceAccount,
}
