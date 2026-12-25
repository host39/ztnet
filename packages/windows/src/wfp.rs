//! ZTNET's part of the Windows Filtering Platform: one provider, one sublayer and the filters in
//! it. Nothing here reads or changes another program's filters.

use std::collections::HashSet;
use std::ffi::c_void;
use std::io;
use std::net::{IpAddr, Ipv6Addr};
use std::path::Path;
use std::ptr::null_mut;
use std::sync::mpsc::Sender;

use windows::Win32::Foundation::{
    FWP_E_ALREADY_EXISTS, FWP_E_FILTER_NOT_FOUND, FWP_E_PROVIDER_NOT_FOUND,
    FWP_E_SUBLAYER_NOT_FOUND, HANDLE,
};
use windows::Win32::NetworkManagement::WindowsFilteringPlatform::{
    FWP_ACTION_BLOCK, FWP_ACTION_PERMIT, FWP_BYTE_BLOB, FWP_BYTE_BLOB_TYPE,
    FWP_CONDITION_FLAG_IS_LOOPBACK, FWP_CONDITION_VALUE0, FWP_CONDITION_VALUE0_0,
    FWP_FILTER_ENUM_OVERLAPPING, FWP_IP_VERSION_V4, FWP_MATCH_EQUAL, FWP_MATCH_FLAGS_ALL_SET,
    FWP_SECURITY_DESCRIPTOR_TYPE, FWP_UINT8, FWP_UINT16, FWP_UINT32, FWP_V4_ADDR_AND_MASK,
    FWP_V4_ADDR_MASK, FWP_V6_ADDR_AND_MASK, FWP_V6_ADDR_MASK, FWP_VALUE0, FWP_VALUE0_0,
    FWPM_ACTION0, FWPM_CONDITION_ALE_APP_ID, FWPM_CONDITION_ALE_USER_ID, FWPM_CONDITION_FLAGS,
    FWPM_CONDITION_IP_REMOTE_ADDRESS, FWPM_CONDITION_IP_REMOTE_PORT, FWPM_DISPLAY_DATA0,
    FWPM_ENGINE_COLLECT_NET_EVENTS, FWPM_FILTER_CONDITION0, FWPM_FILTER_ENUM_TEMPLATE0,
    FWPM_FILTER_FLAG_CLEAR_ACTION_RIGHT, FWPM_FILTER_FLAG_PERSISTENT, FWPM_FILTER_FLAGS,
    FWPM_FILTER0, FWPM_LAYER_ALE_AUTH_CONNECT_V4, FWPM_LAYER_ALE_AUTH_CONNECT_V6,
    FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4, FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6,
    FWPM_NET_EVENT_SUBSCRIPTION0, FWPM_NET_EVENT_TYPE_CLASSIFY_DROP, FWPM_NET_EVENT1,
    FWPM_PROVIDER_FLAG_PERSISTENT, FWPM_PROVIDER0, FWPM_SESSION_FLAG_DYNAMIC, FWPM_SESSION0,
    FWPM_SUBLAYER_FLAG_PERSISTENT, FWPM_SUBLAYER0, FwpmEngineClose0, FwpmEngineOpen0,
    FwpmEngineSetOption0, FwpmFilterAdd0, FwpmFilterCreateEnumHandle0, FwpmFilterDeleteById0,
    FwpmFilterDestroyEnumHandle0, FwpmFilterEnum0, FwpmFilterGetById0, FwpmFreeMemory0,
    FwpmGetAppIdFromFileName0, FwpmNetEventSubscribe0, FwpmNetEventUnsubscribe0, FwpmProviderAdd0,
    FwpmProviderDeleteByKey0, FwpmSubLayerAdd0, FwpmSubLayerDeleteByKey0, FwpmSubLayerGetByKey0,
    FwpmTransactionAbort0, FwpmTransactionBegin0, FwpmTransactionCommit0,
};
use windows::Win32::Storage::FileSystem::QueryDosDeviceW;
use windows::Win32::System::Rpc::RPC_C_AUTHN_WINNT;
use windows::core::{GUID, HRESULT, HSTRING, PCWSTR, PWSTR};

use crate::filter::{Action, Condition, Direction, Filter};
use crate::security::{Descriptor, wide};

const PROVIDER: GUID = GUID::from_u128(0x3c0f1d5e_6b0a_4c57_9d0e_2a54e7e2b9a1);
const SUBLAYER: GUID = GUID::from_u128(0x8f4b7a02_51c6_4be0_8a4e_7f1d03c9e6d4);
const LAYERS: [GUID; 4] = [
    FWPM_LAYER_ALE_AUTH_CONNECT_V4,
    FWPM_LAYER_ALE_AUTH_CONNECT_V6,
    FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4,
    FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6,
];
/// The accounts of Windows' own services. `CC` is the right a filter asks for.
const SERVICE_ACCOUNTS: &str = "O:SYG:SYD:(A;;CC;;;SY)(A;;CC;;;LS)(A;;CC;;;NS)";

/// How long filters stay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lifetime {
    /// Until something removes them, also over a restart of Windows.
    Persistent,
    /// Until this engine closes, also when the program crashes.
    Session,
}

/// A connection to the filtering platform.
pub struct Engine {
    handle: HANDLE,
    lifetime: Lifetime,
}

// SAFETY: the platform serializes calls on one handle, from whatever thread.
unsafe impl Send for Engine {}

fn check(code: u32) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code.cast_signed()))
    }
}

/// `check`, but these results are fine too.
fn check_or(code: u32, fine: &[HRESULT]) -> io::Result<()> {
    if fine.iter().any(|one| one.0 == code.cast_signed()) {
        Ok(())
    } else {
        check(code)
    }
}

fn display(name: &mut [u16]) -> FWPM_DISPLAY_DATA0 {
    FWPM_DISPLAY_DATA0 {
        name: PWSTR(name.as_mut_ptr()),
        description: PWSTR::null(),
    }
}

fn zero_ended(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

impl Engine {
    pub fn open(lifetime: Lifetime) -> io::Result<Self> {
        let mut name = zero_ended("ZTNET");
        let session = FWPM_SESSION0 {
            displayData: display(&mut name),
            flags: match lifetime {
                Lifetime::Persistent => 0,
                Lifetime::Session => FWPM_SESSION_FLAG_DYNAMIC,
            },
            ..Default::default()
        };
        let mut handle = HANDLE::default();
        // SAFETY: the session and its name outlive the call and the out pointer is valid.
        check(unsafe {
            FwpmEngineOpen0(
                PCWSTR::null(),
                RPC_C_AUTHN_WINNT,
                None,
                Some(&session),
                &mut handle,
            )
        })?;
        Ok(Self { handle, lifetime })
    }

    /// Does all of `work` or, when it fails, nothing.
    pub fn transaction<T>(&self, work: impl FnOnce(&Self) -> io::Result<T>) -> io::Result<T> {
        // SAFETY: the handle is open.
        check(unsafe { FwpmTransactionBegin0(self.handle, 0) })?;
        let result = work(self).and_then(|value| {
            // SAFETY: the handle is open and in a transaction.
            check(unsafe { FwpmTransactionCommit0(self.handle) }).map(|()| value)
        });
        if result.is_err() {
            // SAFETY: the handle is open. Aborting after a failed commit does nothing.
            unsafe { FwpmTransactionAbort0(self.handle) };
        }
        result
    }

    /// Adds ZTNET's provider and sublayer unless they are there.
    pub fn prepare(&self) -> io::Result<()> {
        let mut name = zero_ended("ZTNET");
        let provider = FWPM_PROVIDER0 {
            providerKey: PROVIDER,
            displayData: display(&mut name),
            flags: FWPM_PROVIDER_FLAG_PERSISTENT,
            ..Default::default()
        };
        let mut key = PROVIDER;
        let sublayer = FWPM_SUBLAYER0 {
            subLayerKey: SUBLAYER,
            displayData: display(&mut name),
            flags: FWPM_SUBLAYER_FLAG_PERSISTENT,
            providerKey: &mut key,
            weight: 0x8000,
            ..Default::default()
        };
        // SAFETY: both objects and what they point to outlive the calls.
        unsafe {
            check_or(
                FwpmProviderAdd0(self.handle, &provider, None),
                &[FWP_E_ALREADY_EXISTS],
            )?;
            check_or(
                FwpmSubLayerAdd0(self.handle, &sublayer, None),
                &[FWP_E_ALREADY_EXISTS],
            )
        }
    }

    /// Whether the platform holds ZTNET's sublayer.
    pub fn prepared(&self) -> bool {
        let mut sublayer = null_mut();
        // SAFETY: the out pointer is valid; what it receives is freed at once.
        unsafe {
            let found = FwpmSubLayerGetByKey0(self.handle, &SUBLAYER, &mut sublayer) == 0;
            if found {
                FwpmFreeMemory0((&raw mut sublayer).cast());
            }
            found
        }
    }

    /// Whether the platform holds the filter with this number.
    pub fn holds(&self, id: u64) -> bool {
        let mut filter = null_mut();
        // SAFETY: the out pointer is valid; what it receives is freed at once.
        unsafe {
            let found = FwpmFilterGetById0(self.handle, id, &mut filter) == 0;
            if found {
                FwpmFreeMemory0((&raw mut filter).cast());
            }
            found
        }
    }

    /// Adds a filter and returns its number.
    pub fn add(&self, filter: &Filter) -> io::Result<u64> {
        let mut values = Values::default();
        let mut conditions: Vec<FWPM_FILTER_CONDITION0> = filter
            .conditions
            .iter()
            .map(|condition| values.condition(condition))
            .collect::<io::Result<_>>()?;
        let mut name = zero_ended(&filter.name);
        let mut provider = PROVIDER;
        let persistent = self.lifetime == Lifetime::Persistent;
        let mut flags = FWPM_FILTER_FLAGS(0);
        if persistent {
            flags |= FWPM_FILTER_FLAG_PERSISTENT;
        }
        if filter.action == Action::Block {
            // No other program's filter can turn a block into a permit.
            flags |= FWPM_FILTER_FLAG_CLEAR_ACTION_RIGHT;
        }
        let layer = match (filter.direction, filter.ipv4) {
            (Direction::Outbound, true) => FWPM_LAYER_ALE_AUTH_CONNECT_V4,
            (Direction::Outbound, false) => FWPM_LAYER_ALE_AUTH_CONNECT_V6,
            (Direction::Inbound, true) => FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4,
            (Direction::Inbound, false) => FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6,
        };
        let raw = FWPM_FILTER0 {
            displayData: display(&mut name),
            flags,
            // `clear` finds the persistent filters by it and leaves the others alone.
            providerKey: if persistent {
                &mut provider
            } else {
                null_mut()
            },
            layerKey: layer,
            subLayerKey: SUBLAYER,
            weight: FWP_VALUE0 {
                r#type: FWP_UINT8,
                Anonymous: FWP_VALUE0_0 {
                    uint8: filter.weight,
                },
            },
            numFilterConditions: conditions.len() as u32,
            filterCondition: conditions.as_mut_ptr(),
            action: FWPM_ACTION0 {
                r#type: match filter.action {
                    Action::Permit => FWP_ACTION_PERMIT,
                    Action::Block => FWP_ACTION_BLOCK,
                },
                ..Default::default()
            },
            ..Default::default()
        };
        let mut id = 0;
        // SAFETY: the filter, its conditions and the values they point to outlive the call.
        check(unsafe { FwpmFilterAdd0(self.handle, &raw, None, Some(&mut id)) })?;
        Ok(id)
    }

    pub fn delete(&self, id: u64) -> io::Result<()> {
        // SAFETY: the handle is open.
        let code = unsafe { FwpmFilterDeleteById0(self.handle, id) };
        check_or(code, &[FWP_E_FILTER_NOT_FOUND])
    }

    /// Removes every persistent filter of ZTNET.
    pub fn clear(&self) -> io::Result<()> {
        let mut ids = HashSet::new();
        for layer in LAYERS {
            self.list(layer, &mut ids)?;
        }
        ids.into_iter().try_for_each(|id| self.delete(id))
    }

    fn list(&self, layer: GUID, ids: &mut HashSet<u64>) -> io::Result<()> {
        let mut provider = PROVIDER;
        let template = FWPM_FILTER_ENUM_TEMPLATE0 {
            providerKey: &mut provider,
            layerKey: layer,
            enumType: FWP_FILTER_ENUM_OVERLAPPING,
            actionMask: u32::MAX,
            ..Default::default()
        };
        let mut list = HANDLE::default();
        // SAFETY: the template and its provider outlive the call and the out pointer is valid.
        check(unsafe { FwpmFilterCreateEnumHandle0(self.handle, Some(&template), &mut list) })?;
        let result = loop {
            let mut entries = null_mut();
            let mut count = 0;
            // SAFETY: the list is open and the out pointers are valid.
            let code = unsafe { FwpmFilterEnum0(self.handle, list, 256, &mut entries, &mut count) };
            if code != 0 || count == 0 {
                break check(code);
            }
            // SAFETY: the platform returned `count` pointers to filters, which live until freed.
            unsafe {
                for entry in std::slice::from_raw_parts(entries, count as usize) {
                    ids.insert((**entry).filterId);
                }
                FwpmFreeMemory0((&raw mut entries).cast());
            }
        };
        // SAFETY: the list is open and not used again.
        unsafe { FwpmFilterDestroyEnumHandle0(self.handle, list) };
        result
    }

    /// Removes everything of ZTNET from the platform.
    pub fn remove(&self) -> io::Result<()> {
        self.transaction(|engine| {
            engine.clear()?;
            // SAFETY: the handle is open and the keys are constants.
            unsafe {
                check_or(
                    FwpmSubLayerDeleteByKey0(engine.handle, &SUBLAYER),
                    &[FWP_E_SUBLAYER_NOT_FOUND],
                )?;
                check_or(
                    FwpmProviderDeleteByKey0(engine.handle, &PROVIDER),
                    &[FWP_E_PROVIDER_NOT_FOUND],
                )
            }
        })
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // SAFETY: the handle is open and not used again.
        unsafe { FwpmEngineClose0(self.handle) };
    }
}

/// Keeps what the conditions of one filter point to. Boxes stay where they are while the list
/// grows.
#[derive(Default)]
struct Values(Vec<Value>);

enum Value {
    Program {
        _id: Vec<u8>,
        _blob: Box<FWP_BYTE_BLOB>,
    },
    Accounts {
        _descriptor: Descriptor,
        _blob: Box<FWP_BYTE_BLOB>,
    },
    Ipv4 {
        _range: Box<FWP_V4_ADDR_AND_MASK>,
    },
    Ipv6 {
        _range: Box<FWP_V6_ADDR_AND_MASK>,
    },
}

impl Values {
    fn condition(&mut self, condition: &Condition) -> io::Result<FWPM_FILTER_CONDITION0> {
        let mut matching = FWP_MATCH_EQUAL;
        let (field, kind, value) = match condition {
            Condition::App(id) => {
                let mut id = id.clone();
                let mut blob = Box::new(FWP_BYTE_BLOB {
                    size: id.len() as u32,
                    data: id.as_mut_ptr(),
                });
                let pointer = &raw mut *blob;
                self.0.push(Value::Program {
                    _id: id,
                    _blob: blob,
                });
                let value = FWP_CONDITION_VALUE0_0 { byteBlob: pointer };
                (FWPM_CONDITION_ALE_APP_ID, FWP_BYTE_BLOB_TYPE, value)
            }
            Condition::ServiceAccount => {
                let descriptor = Descriptor::parse(SERVICE_ACCOUNTS)?;
                let mut blob = Box::new(FWP_BYTE_BLOB {
                    size: descriptor.length,
                    data: descriptor.as_ptr(),
                });
                let pointer = &raw mut *blob;
                self.0.push(Value::Accounts {
                    _descriptor: descriptor,
                    _blob: blob,
                });
                let value = FWP_CONDITION_VALUE0_0 { sd: pointer };
                let kind = FWP_SECURITY_DESCRIPTOR_TYPE;
                (FWPM_CONDITION_ALE_USER_ID, kind, value)
            }
            Condition::Remote(IpAddr::V4(address), prefix) => {
                let mut range = Box::new(FWP_V4_ADDR_AND_MASK {
                    addr: u32::from(*address),
                    mask: u32::MAX.checked_shl(32 - u32::from(*prefix)).unwrap_or(0),
                });
                let pointer = &raw mut *range;
                self.0.push(Value::Ipv4 { _range: range });
                let value = FWP_CONDITION_VALUE0_0 {
                    v4AddrMask: pointer,
                };
                (FWPM_CONDITION_IP_REMOTE_ADDRESS, FWP_V4_ADDR_MASK, value)
            }
            Condition::Remote(IpAddr::V6(address), prefix) => {
                let mut range = Box::new(FWP_V6_ADDR_AND_MASK {
                    addr: address.octets(),
                    prefixLength: *prefix,
                });
                let pointer = &raw mut *range;
                self.0.push(Value::Ipv6 { _range: range });
                let value = FWP_CONDITION_VALUE0_0 {
                    v6AddrMask: pointer,
                };
                (FWPM_CONDITION_IP_REMOTE_ADDRESS, FWP_V6_ADDR_MASK, value)
            }
            Condition::RemotePort(port) => {
                let value = FWP_CONDITION_VALUE0_0 { uint16: *port };
                (FWPM_CONDITION_IP_REMOTE_PORT, FWP_UINT16, value)
            }
            Condition::Loopback => {
                matching = FWP_MATCH_FLAGS_ALL_SET;
                let value = FWP_CONDITION_VALUE0_0 {
                    uint32: FWP_CONDITION_FLAG_IS_LOOPBACK,
                };
                (FWPM_CONDITION_FLAGS, FWP_UINT32, value)
            }
        };
        Ok(FWPM_FILTER_CONDITION0 {
            fieldKey: field,
            matchType: matching,
            conditionValue: FWP_CONDITION_VALUE0 {
                r#type: kind,
                Anonymous: value,
            },
        })
    }
}

/// The name the platform knows a program by: its path on the disk's device, in lower case.
pub fn app_id(program: &Path) -> io::Result<Vec<u8>> {
    let name = wide(program);
    let mut blob = null_mut();
    // SAFETY: the name ends with a zero and the out pointer is valid.
    if unsafe { FwpmGetAppIdFromFileName0(PCWSTR(name.as_ptr()), &mut blob) } == 0 {
        // SAFETY: the platform returned a blob of `size` bytes, which lives until freed.
        return Ok(unsafe {
            let id = std::slice::from_raw_parts((*blob).data, (*blob).size as usize).to_vec();
            FwpmFreeMemory0((&raw mut blob).cast());
            id
        });
    }
    // The platform names only files that exist. A rule must hold before its program is back.
    let text = program.to_string_lossy();
    let (disk, rest) = text
        .split_once('\\')
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let mut device = [0; 512];
    // SAFETY: the buffer is valid for the call.
    if unsafe { QueryDosDeviceW(&HSTRING::from(disk), Some(&mut device)) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let end = device.iter().position(|unit| *unit == 0).unwrap_or(0);
    let device = String::from_utf16_lossy(&device[..end]);
    let path = format!("{device}\\{rest}").to_lowercase();
    Ok(zero_ended(&path)
        .into_iter()
        .flat_map(u16::to_le_bytes)
        .collect())
}

/// Reports what filters blocked, for as long as it lives.
pub struct Drops {
    engine: Engine,
    subscription: HANDLE,
    /// The platform's callback holds a pointer to it.
    sender: *mut Sender<(u64, IpAddr)>,
}

// SAFETY: the sender may be used and dropped on any thread, and the platform serializes calls.
unsafe impl Send for Drops {}

impl Drops {
    /// Sends the number of the filter that blocked and the address on the other side.
    pub fn watch(sender: Sender<(u64, IpAddr)>) -> io::Result<Self> {
        // Windows sets this option from no dynamic session.
        let engine = Engine::open(Lifetime::Persistent)?;
        let on = FWP_VALUE0 {
            r#type: FWP_UINT32,
            Anonymous: FWP_VALUE0_0 { uint32: 1 },
        };
        // SAFETY: the handle is open and the value outlives the call.
        check(unsafe { FwpmEngineSetOption0(engine.handle, FWPM_ENGINE_COLLECT_NET_EVENTS, &on) })?;
        let mut drops = Self {
            engine,
            subscription: HANDLE::default(),
            sender: Box::into_raw(Box::new(sender)),
        };
        // SAFETY: the callback gets the sender, which lives until the subscription ended.
        check(unsafe {
            FwpmNetEventSubscribe0(
                drops.engine.handle,
                &FWPM_NET_EVENT_SUBSCRIPTION0::default(),
                Some(dropped),
                Some(drops.sender.cast_const().cast()),
                &mut drops.subscription,
            )
        })?;
        Ok(drops)
    }
}

impl Drop for Drops {
    fn drop(&mut self) {
        // SAFETY: unsubscribing waits for running callbacks, so nothing uses the sender after it.
        unsafe {
            if !self.subscription.is_invalid() {
                FwpmNetEventUnsubscribe0(self.engine.handle, self.subscription);
            }
            drop(Box::from_raw(self.sender));
        }
    }
}

/// # Safety
///
/// The platform calls it with the sender given at the subscription and a valid event.
unsafe extern "system" fn dropped(context: *mut c_void, event: *const FWPM_NET_EVENT1) {
    // SAFETY: as above. The event's type says which member of each union is set.
    let (id, address) = unsafe {
        let event = &*event;
        if event.r#type != FWPM_NET_EVENT_TYPE_CLASSIFY_DROP {
            return;
        }
        let address = if event.header.ipVersion == FWP_IP_VERSION_V4 {
            IpAddr::from(event.header.Anonymous2.remoteAddrV4.to_be_bytes())
        } else {
            let bytes = event.header.Anonymous2.remoteAddrV6.byteArray16;
            IpAddr::V6(Ipv6Addr::from(bytes))
        };
        ((*event.Anonymous.classifyDrop).filterId, address)
    };
    // SAFETY: as above; the platform calls back one event at a time.
    let sender = unsafe { &*context.cast::<Sender<(u64, IpAddr)>>() };
    let _ = sender.send((id, address));
}
