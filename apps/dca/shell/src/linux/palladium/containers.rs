//! One grant- and revision-consistent view. The window needs neither application
//! policy nor destinations, activity markers, trial tokens or live incarnations.
use std::collections::BTreeMap;
use std::io::{Read, Write};

use serde_json::{Value, json};

use crate::linux::palladium::{
    Capabilities, Kind, Operation, Rule, Snapshot, Status, Workload, ask, invalid, stale,
};

#[derive(Default)]
struct Container<'a> {
    workload: Option<&'a Workload>,
    rule: Option<&'a Rule>,
}

pub(super) fn read<Stream: Read + Write>(
    access: Capabilities,
    mut open: impl FnMut() -> Result<Stream, Value>,
) -> Result<Value, Value> {
    // Older policy-only discovery (906858f049be) cannot bracket changes
    // to effective policy. Leave the existing individual reads available.
    if !access.has("status.read") && access.policy_status_revision.is_none() {
        return Err(
            json!({"code":"unsupported","message":"Upgrade Palladium to check policy status."}),
        );
    }
    let inventory = access.inventory(open()?)?;
    let policy = access.policy(open()?)?;
    let status = if access.has("status.read") {
        access.authorize(&Operation::Status {})?;
        Some(ask::<Snapshot<Status>>(open()?, &Operation::Status {})?)
    } else {
        None
    };
    let current = Capabilities::fetch(open()?)?;
    access.verify(&inventory, &current)?;
    access.verify(&policy, &current)?;
    access.check_workloads(&inventory.data, &current)?;
    access.check_policy(&policy.data, &current)?;
    if let Some(snapshot) = &status {
        access.verify(snapshot, &current)?;
    } else if access.policy_status_revision != current.policy_status_revision
        || access.policy_status_revision != policy.status_revision
        || inventory.status_revision != policy.status_revision
        || policy
            .status_revision
            .as_ref()
            .is_none_or(|stamp| stamp.trim().is_empty())
    {
        return Err(stale());
    }

    // Display names may repeat across runtimes and owners. Only typed IDs bind rules.
    let mut containers = BTreeMap::<&str, Container>::new();
    for row in &inventory.data.workloads {
        if matches!(row.target.kind, Kind::Container)
            && containers
                .entry(&row.target.id)
                .or_default()
                .workload
                .replace(row)
                .is_some()
        {
            return Err(invalid());
        }
    }
    for rule in &policy.data.rules {
        if matches!(rule.target.kind, Kind::Container)
            && containers
                .entry(&rule.target.id)
                .or_default()
                .rule
                .replace(rule)
                .is_some()
        {
            return Err(invalid());
        }
    }

    let mut rows = Vec::new();
    for (id, Container { workload, rule }) in containers {
        if rule.is_some_and(|r| r.coverage == "unsupported")
            && !workload.is_some_and(|w| w.coverage.as_deref() == Some("unsupported"))
        {
            return Err(invalid());
        }
        rows.push(json!({
            "id": id,
            "workload": workload.map(|w| json!({
                "name": w.display_name, "runtime": w.runtime, "instance": w.instance,
                "owner_uid": w.owner_uid, "reason": w.reason
            })),
            "coverage": rule.map(|r| r.coverage.as_str()).or_else(|| workload.and_then(|w| w.coverage.as_deref())),
            "saved_mode": rule.and_then(|r| r.saved_mode.as_ref()),
            "pending": rule.is_some_and(|r| r.pending == Some(true))
        }));
    }
    Ok(json!({
        "inventory_available": inventory.data.inventory_revision.is_some(),
        "status": status.map(|s| json!({"on": s.data.on, "enforcing": s.data.enforcing})),
        "containers": rows
    }))
}
