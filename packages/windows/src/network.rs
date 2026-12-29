use std::ffi::c_void;
use std::io;
use std::net::IpAddr;
use std::os::windows::io::AsRawSocket;
use std::ptr::null_mut;

use windows::Win32::Foundation::{ERROR_NOT_FOUND, HANDLE};
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetIfEntry2, GetIpForwardTable2, GetIpInterfaceEntry, GetUnicastIpAddressTable,
    IF_TYPE_PPP, IF_TYPE_PROP_VIRTUAL, IF_TYPE_TUNNEL, MIB_IF_ROW2, MIB_IPFORWARD_ROW2,
    MIB_IPINTERFACE_ROW, MIB_NOTIFICATION_TYPE, MIB_UNICASTIPADDRESS_ROW,
    NotifyUnicastIpAddressChange,
};
use windows::Win32::NetworkManagement::WiFi::{
    WLAN_CONNECTION_ATTRIBUTES, WlanCloseHandle, WlanEnumInterfaces, WlanFreeMemory,
    WlanOpenHandle, WlanQueryInterface, wlan_intf_opcode_current_connection,
};
use windows::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, AF_UNSPEC, IP_UNICAST_IF, IPPROTO_IP, IPPROTO_IPV6, IPV6_UNICAST_IF,
    SOCKADDR_INET, SOCKET, getsockopt, setsockopt,
};
use windows::core::PSTR;

use crate::security::check;

/// A route of this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub destination: IpAddr,
    pub prefix: u8,
    /// None for a network this computer is connected to itself.
    pub gateway: Option<IpAddr>,
    /// The destination is the subnet of an address on the interface.
    pub own: bool,
    /// The interface is hardware, not a VPN's or another virtual adapter.
    pub physical: bool,
    /// The interface is a VPN's or another tunnel. A TAP adapter passes as Ethernet.
    pub tunnel: bool,
    /// The name Windows shows for the interface, and its number.
    pub interface: String,
    pub interface_id: u128,
    pub interface_index: u32,
    /// The lower one wins between two routes to the same place.
    pub metric: u32,
}

pub fn routes() -> io::Result<Vec<Route>> {
    let mut table = null_mut();
    // SAFETY: the out pointer is valid for the call.
    let result = unsafe { GetIpForwardTable2(AF_UNSPEC, &mut table) };
    if result == ERROR_NOT_FOUND {
        return Ok(Vec::new());
    }
    check(result)?;
    // SAFETY: Windows returned a table with `NumEntries` rows, which lives until freed.
    unsafe {
        let first = (&raw const (*table).Table).cast::<MIB_IPFORWARD_ROW2>();
        let rows = std::slice::from_raw_parts(first, (*table).NumEntries as usize);
        let addresses = addresses();
        let routes = rows
            .iter()
            .filter_map(|row| route(row, addresses.as_deref().unwrap_or_default()))
            .collect();
        FreeMibTable(table.cast_const().cast());
        Ok(routes)
    }
}

/// An address of this computer, with the interface it is on and its subnet's length.
struct Address {
    interface: u64,
    address: IpAddr,
    prefix: u8,
}

fn addresses() -> io::Result<Vec<Address>> {
    let mut table = null_mut();
    // SAFETY: the out pointer is valid for the call.
    check(unsafe { GetUnicastIpAddressTable(AF_UNSPEC, &mut table) })?;
    // SAFETY: Windows returned a table with `NumEntries` rows, which lives until freed.
    unsafe {
        let first = (&raw const (*table).Table).cast::<MIB_UNICASTIPADDRESS_ROW>();
        let rows = std::slice::from_raw_parts(first, (*table).NumEntries as usize);
        let addresses = rows
            .iter()
            .filter_map(|row| {
                Some(Address {
                    interface: row.InterfaceLuid.Value,
                    address: address(&row.Address)?,
                    prefix: row.OnLinkPrefixLength,
                })
            })
            .collect();
        FreeMibTable(table.cast_const().cast());
        Ok(addresses)
    }
}

/// Whether two addresses of one family share their first `prefix` bits.
fn same_subnet(one: IpAddr, other: IpAddr, prefix: u8) -> bool {
    let bits = |address: IpAddr| match address {
        IpAddr::V4(address) => u128::from(address.to_bits()) << 96,
        IpAddr::V6(address) => address.to_bits(),
    };
    let kept = u128::MAX
        .checked_shl(128 - u32::from(prefix.min(128)))
        .unwrap_or(0);
    one.is_ipv4() == other.is_ipv4() && bits(one) & kept == bits(other) & kept
}

// Windows bindings represent BOOLEAN as either bool or u8.
fn boolean_is_true(value: impl Into<u8>) -> bool {
    value.into() != 0
}

fn route(row: &MIB_IPFORWARD_ROW2, addresses: &[Address]) -> Option<Route> {
    if boolean_is_true(row.Loopback) {
        return None;
    }
    let gateway = address(&row.NextHop)?;
    let mut interface = MIB_IF_ROW2 {
        InterfaceLuid: row.InterfaceLuid,
        ..Default::default()
    };
    // SAFETY: the row is valid and names its interface.
    check(unsafe { GetIfEntry2(&mut interface) }).ok()?;
    let mut settings = MIB_IPINTERFACE_ROW {
        // SAFETY: every address starts with its family.
        Family: unsafe { row.NextHop.si_family },
        InterfaceLuid: row.InterfaceLuid,
        ..Default::default()
    };
    // SAFETY: the row is valid and names its interface and family.
    check(unsafe { GetIpInterfaceEntry(&mut settings) }).ok()?;
    let name = &interface.Alias;
    let end = name.iter().position(|unit| *unit == 0)?;
    let destination = address(&row.DestinationPrefix.Prefix)?;
    let prefix = row.DestinationPrefix.PrefixLength;
    // SAFETY: the LUID is one number however it is read.
    let luid = unsafe { row.InterfaceLuid.Value };
    let own = addresses.iter().any(|entry| {
        entry.interface == luid
            && entry.prefix == prefix
            && same_subnet(entry.address, destination, prefix)
    });
    Some(Route {
        destination,
        prefix,
        own,
        gateway: (!gateway.is_unspecified()).then_some(gateway),
        // The first bit is `HardwareInterface`.
        physical: interface.InterfaceAndOperStatusFlags._bitfield & 1 != 0,
        tunnel: matches!(
            interface.Type,
            IF_TYPE_PPP | IF_TYPE_PROP_VIRTUAL | IF_TYPE_TUNNEL
        ),
        interface: String::from_utf16_lossy(&name[..end]),
        interface_id: interface.InterfaceGuid.to_u128(),
        interface_index: row.InterfaceIndex,
        metric: row.Metric.saturating_add(settings.Metric),
    })
}

fn address(address: &SOCKADDR_INET) -> Option<IpAddr> {
    // SAFETY: the family says which member is set, and each address is plain bytes.
    unsafe {
        match address.si_family {
            AF_INET => {
                let bytes = address.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes();
                Some(IpAddr::from(bytes))
            }
            AF_INET6 => Some(IpAddr::from(address.Ipv6.sin6_addr.u.Byte)),
            _ => None,
        }
    }
}

/// Makes a socket leave through one interface only (`IP_UNICAST_IF`), whatever other routes say.
pub fn set_unicast_interface(socket: &impl AsRawSocket, index: u32, ipv4: bool) -> io::Result<()> {
    let socket = SOCKET(socket.as_raw_socket() as usize);
    // IPv4 takes the index in network byte order, IPv6 in the host's.
    let (level, option, value) = if ipv4 {
        (IPPROTO_IP.0, IP_UNICAST_IF, index.to_be())
    } else {
        (IPPROTO_IPV6.0, IPV6_UNICAST_IF, index)
    };
    // SAFETY: the socket is borrowed for the call, and the value is four bytes.
    match unsafe { setsockopt(socket, level, option, Some(&value.to_ne_bytes())) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

/// The interface [`set_unicast_interface`] chose.
pub fn unicast_interface(socket: &impl AsRawSocket, ipv4: bool) -> io::Result<u32> {
    let socket = SOCKET(socket.as_raw_socket() as usize);
    let (level, option) = if ipv4 {
        (IPPROTO_IP.0, IP_UNICAST_IF)
    } else {
        (IPPROTO_IPV6.0, IPV6_UNICAST_IF)
    };
    let mut value = [0; 4];
    let mut length = 4;
    // SAFETY: the socket is borrowed for the call, and the buffer has the length given.
    let result =
        unsafe { getsockopt(socket, level, option, PSTR(value.as_mut_ptr()), &mut length) };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    let value = u32::from_ne_bytes(value);
    Ok(if ipv4 { u32::from_be(value) } else { value })
}

/// Calls `tell` whenever this computer gets or loses an address, until the program ends.
pub fn on_address_change(tell: impl Fn() + Send + Sync + 'static) -> io::Result<()> {
    let tell: Box<Box<dyn Fn() + Send + Sync>> = Box::new(Box::new(tell));
    let mut handle = HANDLE::default();
    // SAFETY: the callback's context is leaked, so it is valid for as long as Windows calls it.
    check(unsafe {
        NotifyUnicastIpAddressChange(
            AF_UNSPEC,
            Some(changed),
            Some(Box::into_raw(tell).cast_const().cast()),
            Default::default(), // Skip the initial notification.
            &mut handle,
        )
    })
}

/// # Safety
///
/// Windows calls it with the context given at the registration.
unsafe extern "system" fn changed(
    context: *const c_void,
    _row: *const MIB_UNICASTIPADDRESS_ROW,
    _kind: MIB_NOTIFICATION_TYPE,
) {
    // SAFETY: as above.
    let tell = unsafe { &*context.cast::<Box<dyn Fn() + Send + Sync>>() };
    tell();
}

/// The name of the Wi-Fi network an interface is on. None for a wired one, and where Windows keeps
/// the name from programs that may not know the location.
pub fn wifi_name(interface_id: u128) -> Option<String> {
    let mut client = HANDLE::default();
    let mut version = 0;
    // SAFETY: the out pointers are valid for the call.
    if unsafe { WlanOpenHandle(2, None, &mut version, &mut client) } != 0 {
        return None;
    }
    let name = connected_name(client, interface_id);
    // SAFETY: the handle is open and not used again.
    unsafe { WlanCloseHandle(client, None) };
    name
}

fn connected_name(client: HANDLE, interface_id: u128) -> Option<String> {
    let mut list = null_mut();
    // SAFETY: the handle is open and the out pointer valid for the call.
    if unsafe { WlanEnumInterfaces(client, None, &mut list) } != 0 {
        return None;
    }
    // SAFETY: Windows returned a list of `dwNumberOfItems` interfaces, which lives until freed.
    unsafe {
        let first = (&raw const (*list).InterfaceInfo).cast();
        let count = (*list).dwNumberOfItems as usize;
        let interfaces: &[windows::Win32::NetworkManagement::WiFi::WLAN_INTERFACE_INFO] =
            std::slice::from_raw_parts(first, count);
        let name = interfaces.iter().find_map(|interface| {
            if interface.InterfaceGuid.to_u128() != interface_id {
                return None;
            }
            let mut size = 0;
            let mut data = null_mut();
            let code = WlanQueryInterface(
                client,
                &interface.InterfaceGuid,
                wlan_intf_opcode_current_connection,
                None,
                &mut size,
                &mut data,
                None,
            );
            if code != 0 {
                return None;
            }
            let connection = data.cast::<WLAN_CONNECTION_ATTRIBUTES>().read_unaligned();
            WlanFreeMemory(data);
            let ssid = connection.wlanAssociationAttributes.dot11Ssid;
            let bytes = ssid.ucSSID.get(..ssid.uSSIDLength as usize)?;
            Some(String::from_utf8_lossy(bytes).into_owned())
        });
        WlanFreeMemory(list.cast_const().cast());
        name.filter(|name| !name.is_empty())
    }
}
