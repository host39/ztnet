//! Explicit reads against the proposed Palladium v2 socket. Unversioned callers remain on v1.

mod activity;
mod containers;

use std::io::{self, BufRead, BufReader, Read, Write};
use std::num::NonZeroU16;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[cfg(test)]
mod tests;

/// The socket limit includes the trailing newline.
const MAX_LINE_BYTES: u64 = 1 << 20;

#[derive(Deserialize, Serialize)]
struct Request<Op> {
    version: u8,
    #[serde(flatten)]
    op: Op,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Operation {
    Capabilities {},
    Status {},
    Rules {},
    Workloads {},
    /// Desktop projection only. Never sent to Palladium.
    Containers {},
    /// Abandon this window's traversal. No caller-supplied token.
    ActivityClose {},
    Activity {
        #[serde(skip_serializing_if = "Option::is_none")]
        filter: Option<activity::Filter>,
        #[serde(skip_serializing_if = "Option::is_none")]
        before: Option<activity::Cursor>,
        #[serde(skip_serializing_if = "Option::is_none")]
        limit: Option<NonZeroU16>,
    },
    ActivityChanges {
        cursor: activity::Cursor,
        limit: NonZeroU16,
    },
}

#[derive(Deserialize)]
struct Reply<T> {
    ok: bool,
    result: Option<T>,
    error: Option<Failure>,
}

#[derive(Deserialize, Serialize)]
struct Failure {
    code: String,
    message: String,
}

#[derive(Deserialize, Serialize)]
struct Capabilities {
    version: u8,
    device: String,
    grant_generation: String,
    permissions: Vec<String>,
    #[serde(
        default,
        deserialize_with = "operations",
        skip_serializing_if = "Option::is_none"
    )]
    operations: Option<Vec<String>>,
    revisions: Revisions,
    // Since Palladium #157, a policy-only caller may cross-check this stamp
    // without access to the host status itself.
    #[serde(skip)]
    policy_status_revision: Option<String>,
    cache: Cache,
    #[serde(skip_serializing_if = "Option::is_none")]
    workload_kinds: Option<Vec<Kind>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    policy_versions: Option<Vec<u8>>,
}

#[derive(Deserialize, Serialize, PartialEq)]
struct Cache {
    enabled: bool,
    generation: String,
    status_ttl_seconds: u64,
    rules_ttl_seconds: u64,
    activity_ttl_seconds: u64,
    max_memory_mb: u64,
}

#[derive(Deserialize, Serialize)]
struct Revisions {
    #[serde(skip_serializing_if = "Option::is_none")]
    inventory_revision: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rules_revision: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    status_revision: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    activity_generation: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    activity_sequence: Option<String>,
}

#[derive(Deserialize, Serialize)]
struct Snapshot<T> {
    #[serde(skip_serializing_if = "Option::is_none")]
    rules_revision: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    status_revision: Option<String>,
    #[serde(flatten)]
    data: T,
}

#[derive(Deserialize, Serialize)]
struct Status {
    on: bool,
    enforcing: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pending: Option<Pending>,
    #[serde(skip_serializing_if = "Option::is_none")]
    activity_generation: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    activity_sequence: Option<String>,
}

#[derive(Deserialize, Serialize)]
struct Pending {
    revision: String,
    deadline: String,
    effective: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    confirmable: Option<bool>,
}

#[derive(Deserialize, Serialize)]
struct Target {
    kind: Kind,
    id: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Application,
    Container,
}

#[derive(Deserialize, Serialize)]
struct Inventory {
    #[serde(skip_serializing_if = "Option::is_none")]
    inventory_revision: Option<String>,
    workloads: Vec<Workload>,
}

#[derive(Deserialize, Serialize)]
struct Workload {
    target: Target,
    display_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    runtime: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    instance: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    owner_uid: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    incarnation: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    coverage: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

impl Workload {
    fn valid(&self, revisioned: bool) -> bool {
        if self.target.id.trim().is_empty() {
            return false;
        }
        match self.target.kind {
            Kind::Application => true,
            Kind::Container => {
                let present =
                    |value: &Option<String>| value.as_ref().is_some_and(|s| !s.trim().is_empty());
                present(&self.runtime)
                    && self.owner_uid.is_some()
                    && (!revisioned || (present(&self.instance) && present(&self.reason)))
                    && match self.coverage.as_deref() {
                        Some("offline") => self.incarnation.is_none(),
                        Some("unsupported") => present(&self.incarnation),
                        _ => false,
                    }
            }
        }
    }
}

#[derive(Deserialize, Serialize)]
struct Policy {
    #[serde(skip_serializing_if = "Option::is_none")]
    inventory_revision: Option<String>,
    rules: Vec<Rule>,
}

#[derive(Deserialize, Serialize)]
struct Rule {
    target: Target,
    #[serde(deserialize_with = "Option::deserialize")]
    saved_mode: Option<Mode>,
    #[serde(deserialize_with = "Option::deserialize")]
    effective_mode: Option<Mode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pending: Option<bool>,
    coverage: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sites: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    effective_sites: Option<Vec<String>>,
}

impl Rule {
    fn valid(&self) -> bool {
        // Palladium currently reports every container as offline or unsupported.
        if matches!(self.target.kind, Kind::Container)
            && (self.effective_mode.is_some()
                || !matches!(self.coverage.as_str(), "offline" | "unsupported"))
        {
            return false;
        }
        // Only a new rule under trial can lack a saved mode.
        !self.target.id.trim().is_empty()
            && (self.saved_mode.is_some() || (self.pending == Some(true) && self.sites.is_none()))
            && (self.effective_mode.is_some() || self.effective_sites.is_none())
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Allow,
    Limit,
    Except,
    Block,
}

fn invalid() -> Value {
    json!({"code": "invalid_response", "message": "Palladium returned an invalid response."})
}

fn stale() -> Value {
    json!({"code": "stale_read", "message": "Access or firewall state changed. Refresh the view."})
}

fn unavailable(error: io::Error) -> Value {
    match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => {
            json!({"code": "unavailable", "message": "Palladium is not running."})
        }
        io::ErrorKind::PermissionDenied => {
            json!({"code": "permission_denied", "message": "Palladium access denied."})
        }
        _ => json!({"code": "connection_error", "message": "Cannot reach Palladium."}),
    }
}

fn ask<T: DeserializeOwned>(
    mut stream: impl Read + Write,
    op: &impl Serialize,
) -> Result<T, Value> {
    let mut line = serde_json::to_vec(&Request { version: 2, op }).map_err(|_| invalid())?;
    line.push(b'\n');
    if line.len() as u64 > MAX_LINE_BYTES {
        return Err(
            json!({"code": "invalid_request", "message": "The firewall request is too large."}),
        );
    }
    stream.write_all(&line).map_err(unavailable)?;
    receive(stream)
}

fn receive<T: DeserializeOwned>(stream: impl Read) -> Result<T, Value> {
    let mut line = Vec::new();
    BufReader::new(stream.take(MAX_LINE_BYTES + 1))
        .read_until(b'\n', &mut line)
        .map_err(unavailable)?;
    if line.last() != Some(&b'\n') || line.len() as u64 > MAX_LINE_BYTES {
        return Err(invalid());
    }
    let reply: Reply<T> = serde_json::from_slice(&line).map_err(|_| invalid())?;
    match (reply.ok, reply.result, reply.error) {
        (true, Some(result), None) => Ok(result),
        (false, None, Some(error)) => Err(json!(error)),
        _ => Err(invalid()),
    }
}

// Early proposal fixtures omit this list. An explicit malformed list must not enable more reads.
fn operations<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<Vec<String>>, D::Error> {
    Vec::deserialize(input).map(Some)
}

impl Capabilities {
    fn authorize(&self, op: &Operation) -> Result<(), Value> {
        let (name, grant) = match op {
            Operation::Capabilities {} | Operation::ActivityClose {} => return Ok(()),
            Operation::Containers {} => {
                self.authorize(&Operation::Rules {})?;
                self.authorize(&Operation::Workloads {})?;
                if self.operations.is_none() {
                    return Err(
                        json!({"code":"unsupported","message":"Palladium did not advertise its reads."}),
                    );
                }
                return Ok(());
            }
            Operation::Status {} => ("status", "status.read"),
            Operation::Rules {} => ("rules", "policy.read"),
            Operation::Workloads {} => ("workloads", "policy.read"),
            Operation::Activity { .. } => ("activity", "activity.read"),
            Operation::ActivityChanges { .. } => ("activity_changes", "activity.read"),
        };
        if !self.has(grant) {
            return Err(
                json!({"code": "permission_denied", "message": "Palladium access denied."}),
            );
        }
        if self.operations.as_ref().is_some_and(|supported| {
            let missing = |op| !supported.iter().any(|entry| entry == op);
            missing(name)
                || (grant == "activity.read"
                    && (missing("open_session") || missing("close_session")))
        }) {
            return Err(
                json!({"code":"unsupported","message":"This operation is unavailable on the current service."}),
            );
        }
        Ok(())
    }

    fn has(&self, permission: &str) -> bool {
        self.permissions.iter().any(|grant| grant == permission)
    }

    fn fetch(stream: impl Read + Write) -> Result<Self, Value> {
        let mut access: Self = ask(stream, &Operation::Capabilities {})?;
        if access.version != 2 || access.device.is_empty() || access.grant_generation.is_empty() {
            return Err(invalid());
        }
        if !access.has("activity.read") {
            access.revisions.activity_generation = None;
            access.revisions.activity_sequence = None;
        }
        if !access.has("status.read") {
            access.policy_status_revision = access.revisions.status_revision.take();
        }
        if !access.has("policy.read") {
            access.revisions.rules_revision = None;
            access.revisions.inventory_revision = None;
            access.policy_versions = None;
            access.workload_kinds = None;
        }
        if let Some(marker) = &access.revisions.inventory_revision
            && (marker.trim().is_empty()
                || !access
                    .workload_kinds
                    .as_ref()
                    .is_some_and(|kinds| kinds.iter().any(|kind| matches!(kind, Kind::Container))))
        {
            return Err(invalid());
        }
        Ok(access)
    }

    fn policy(&self, stream: impl Read + Write) -> Result<Snapshot<Policy>, Value> {
        let mut policy: Snapshot<Policy> = ask(stream, &Operation::Rules {})?;
        if !policy.data.rules.iter().all(Rule::valid) {
            return Err(invalid());
        }
        if !self.has("destinations.read") {
            for rule in &mut policy.data.rules {
                rule.sites = None;
                rule.effective_sites = None;
            }
        }
        Ok(policy)
    }

    fn inventory(&self, stream: impl Read + Write) -> Result<Snapshot<Inventory>, Value> {
        let inventory: Snapshot<Inventory> = ask(stream, &Operation::Workloads {})?;
        let revisioned = inventory.data.inventory_revision.is_some();
        if !inventory
            .data
            .workloads
            .iter()
            .all(|row| row.valid(revisioned))
        {
            return Err(invalid());
        }
        Ok(inventory)
    }

    fn check_policy(&self, policy: &Policy, current: &Self) -> Result<(), Value> {
        self.check_inventory(&policy.inventory_revision, current, || {
            policy.rules.iter().any(|rule| {
                matches!(rule.target.kind, Kind::Container) && rule.coverage != "offline"
            })
        })
    }

    fn check_workloads(&self, inventory: &Inventory, current: &Self) -> Result<(), Value> {
        self.check_inventory(&inventory.inventory_revision, current, || {
            inventory
                .workloads
                .iter()
                .any(|row| matches!(row.target.kind, Kind::Container))
        })
    }

    fn check_inventory(
        &self,
        received: &Option<String>,
        current: &Self,
        needs_snapshot: impl FnOnce() -> bool,
    ) -> Result<(), Value> {
        if received != &self.revisions.inventory_revision
            || received != &current.revisions.inventory_revision
            || (self.operations.is_some() && received.is_none() && needs_snapshot())
        {
            return Err(stale());
        }
        Ok(())
    }

    fn same_access(&self, current: &Self) -> bool {
        current.device == self.device
            && current.grant_generation == self.grant_generation
            && current.permissions == self.permissions
            && current.operations == self.operations
            && current.cache == self.cache
    }

    fn verify<T>(&self, snapshot: &Snapshot<T>, current: &Self) -> Result<(), Value> {
        if !self.same_access(current) || !self.matches(snapshot) || !current.matches(snapshot) {
            return Err(stale());
        }
        Ok(())
    }

    fn deliver<T: Serialize>(
        &self,
        mut snapshot: Snapshot<T>,
        current: Self,
    ) -> Result<Value, Value> {
        self.verify(&snapshot, &current)?;
        // Some daemons send both markers on every snapshot, even for single-grant callers.
        snapshot.rules_revision = current.revisions.rules_revision;
        snapshot.status_revision = current.revisions.status_revision;
        Ok(json!(snapshot))
    }

    fn matches<T>(&self, snapshot: &Snapshot<T>) -> bool {
        let fresh = |grant, marker: &Option<String>, received: &Option<String>| {
            !self.has(grant)
                || (marker.as_ref().is_some_and(|value| !value.is_empty()) && marker == received)
        };
        fresh(
            "policy.read",
            &self.revisions.rules_revision,
            &snapshot.rules_revision,
        ) && fresh(
            "status.read",
            &self.revisions.status_revision,
            &snapshot.status_revision,
        )
    }
}

#[derive(Default)]
pub(crate) struct Client {
    pub(crate) history: activity::History,
}

impl Client {
    pub(crate) fn read<Stream: Read + Write>(
        &self,
        request: Value,
        mut connect: impl FnMut() -> io::Result<Stream>,
    ) -> Result<Value, Value> {
        let Ok(Request { version: 2, op }) = serde_json::from_value(request) else {
            return Err(
                json!({"code": "invalid_request", "message": "Unsupported firewall read."}),
            );
        };
        if matches!(op, Operation::ActivityClose {}) {
            self.history.abandon(connect);
            return Ok(Value::Null);
        }
        let mut open = || connect().map_err(unavailable);
        if matches!(
            op,
            Operation::Activity { .. } | Operation::ActivityChanges { .. }
        ) {
            return self.history.page(&op, open);
        }
        let access = Capabilities::fetch(open()?)?;
        access.authorize(&op)?;
        match op {
            Operation::Capabilities {} => Ok(json!(access)),
            Operation::Status {} => {
                let mut status: Snapshot<Status> = ask(open()?, &op)?;
                if !access.has("activity.read") {
                    status.data.activity_generation = None;
                    status.data.activity_sequence = None;
                }
                let current = Capabilities::fetch(open()?)?;
                // A watcher restart can invalidate trial confirmation without changing status_revision.
                if status.data.pending.is_some()
                    && access.revisions.inventory_revision != current.revisions.inventory_revision
                {
                    return Err(stale());
                }
                if (status.data.activity_generation.is_some()
                    || status.data.activity_sequence.is_some())
                    && (status.data.activity_generation != current.revisions.activity_generation
                        || status.data.activity_sequence != current.revisions.activity_sequence)
                {
                    return Err(stale());
                }
                access.deliver(status, current)
            }
            Operation::Containers {} => containers::read(access, open),
            Operation::Rules {} => {
                let policy = access.policy(open()?)?;
                let current = Capabilities::fetch(open()?)?;
                access.check_policy(&policy.data, &current)?;
                access.deliver(policy, current)
            }
            Operation::Workloads {} => {
                let inventory = access.inventory(open()?)?;
                let current = Capabilities::fetch(open()?)?;
                access.check_workloads(&inventory.data, &current)?;
                access.deliver(inventory, current)
            }
            Operation::Activity { .. }
            | Operation::ActivityChanges { .. }
            | Operation::ActivityClose {} => Err(invalid()),
        }
    }
}
