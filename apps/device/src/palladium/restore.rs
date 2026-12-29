//! Prepare a whole saved-policy replacement at the revision and bindings shown to the caller.
use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::palladium::{
    BackupCapabilities, Current, ExportedPolicy, RulesExport, SOCKET, versioned_read,
};
use crate::rules::{Mode, Rules};

mod session;

const CHANGED: &str =
    "The Palladium service, access or saved policy changed. Review the backup again.";

pub struct Import {
    policy: RulesExport,
    wire: Value,
}

impl Import {
    pub fn new(policy: RulesExport, wire: Value) -> Self {
        Self { policy, wire }
    }

    pub fn legacy(rules: &Rules) -> Self {
        Self::new(
            RulesExport {
                version: 2,
                policy: ExportedPolicy {
                    version: 1,
                    apps: rules.apps.clone(),
                },
                containers: Vec::new(),
            },
            json!({"version":1,"rules":rules}),
        )
    }

    pub fn apps(&self) -> Rules {
        Rules {
            apps: self.policy.policy.apps.clone(),
        }
    }
}

pub struct Review {
    current: Box<Current>,
    wanted: RulesExport,
    proposal: Value,
    changes: Vec<String>,
}

fn read<T: serde::de::DeserializeOwned>(request: &Value, operation: &str) -> Result<T, String> {
    versioned_read(Path::new(SOCKET), request, operation)
}

impl BackupCapabilities {
    fn permits(&self, operations: &[&str], permissions: &[&str]) -> bool {
        self.version == 2
            && operations
                .iter()
                .all(|op| self.operations.iter().any(|name| name == op))
            && permissions
                .iter()
                .all(|grant| self.permissions.iter().any(|name| name == grant))
    }

    fn revision(&self, name: &str) -> Result<&str, String> {
        self.revisions[name]
            .as_str()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("Missing Palladium {name}."))
    }

    fn require_session(&self) -> Result<(), String> {
        let lifecycle = [
            "status",
            "open_session",
            "close_session",
            "replace",
            "confirm",
            "rollback",
        ];
        if self.device.is_empty()
            || self.grant_generation.is_empty()
            || self.cache["generation"].as_str().is_none_or(str::is_empty)
            || !self.policy_versions.contains(&1)
            || !self.permits(&lifecycle, &["status.read"])
        {
            return Err("Palladium did not authorize a versioned confirmation session.".into());
        }
        self.revision("status_revision")?;
        Ok(())
    }

    fn fresh(&self) -> Result<Self, String> {
        let latest: Self = read(&json!({"op":"capabilities","version":2}), "capabilities")?;
        if self.device != latest.device
            || self.version != latest.version
            || self.grant_generation != latest.grant_generation
            || self.cache["generation"] != latest.cache["generation"]
            || self.permissions != latest.permissions
            || self.operations != latest.operations
            || self.policy_versions != latest.policy_versions
        {
            return Err(CHANGED.into());
        }
        Ok(latest)
    }

    fn unchanged(&self) -> Result<(), String> {
        let latest = self.fresh()?;
        for key in ["rules_revision", "status_revision", "inventory_revision"] {
            if self.revisions[key] != latest.revisions[key] {
                return Err(CHANGED.into());
            }
        }
        Ok(())
    }
}

impl Current {
    pub fn review(mut self: Box<Self>, mut import: Import) -> Result<Review, String> {
        let scope = &self.capabilities;
        if !scope.permits(&["validate_replace"], &["policy.manage"]) {
            return Err("Palladium did not authorize restore preview for this session.".into());
        }
        if import.policy.policy.version != 1
            || (!scope.policy_versions.is_empty() && !scope.policy_versions.contains(&1))
            || self.export.policy.version != import.policy.policy.version
        {
            return Err("Palladium cannot preserve this application policy version.".into());
        }
        let mut proposal = json!({
            "version":2, "op":"validate_replace", "backup":import.wire,
            "expected_revision":scope.revision("rules_revision")?,
        });
        self.export
            .containers
            .sort_by(|left, right| left.id.cmp(&right.id));
        import
            .policy
            .containers
            .sort_by(|left, right| left.id.cmp(&right.id));
        if self.export.containers.iter().any(|saved| {
            import
                .policy
                .containers
                .binary_search_by(|row| row.id.cmp(&saved.id))
                .is_err()
        }) {
            return Err(
                "Remove omitted container rules explicitly in Palladium before restoring.".into(),
            );
        }
        let mut changes = Vec::new();
        if import
            .policy
            .containers
            .iter()
            .chain(&self.export.containers)
            .any(|row| row.rule.mode != Mode::Allow || !row.rule.sites.is_empty())
        {
            return Err("This service cannot restore restrictive container rules.".into());
        }
        if !import.policy.containers.is_empty() {
            let bindings = scope.bindings()?;
            let mut incarnations = BTreeMap::new();
            for row in &import.policy.containers {
                let binding = bindings
                    .get(&row.id)
                    .ok_or("A saved container has no live, verified binding.")?;
                incarnations.insert(&row.id, &binding.incarnation);
                if self
                    .export
                    .containers
                    .binary_search_by(|saved| saved.id.cmp(&row.id))
                    .is_err()
                {
                    changes.push(format!("Container {:?} ({}, owner {}, ID {}): no rule -> Allow Everything (enforcement unavailable)", binding.display_name,binding.runtime,binding.owner_uid,row.id));
                }
            }
            proposal["container_incarnations"] = json!(incarnations);
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Validation {
            can_activate: bool,
        }
        let result: Validation = read(&proposal, "restore preview")?;
        if !result.can_activate {
            return Err("Palladium did not validate the proposed firewall rules.".into());
        }
        scope.unchanged()?;
        Ok(Review {
            current: self,
            wanted: import.policy,
            proposal,
            changes,
        })
    }
}

impl Review {
    pub fn saved_apps(&self) -> Rules {
        Rules {
            apps: self.current.export.policy.apps.clone(),
        }
    }
    pub fn changed(&self) -> bool {
        self.current.export != self.wanted
    }
    pub fn container_changes(&self) -> impl Iterator<Item = String> + '_ {
        self.changes.iter().cloned()
    }
}

#[derive(Deserialize)]
struct Binding {
    runtime: String,
    owner_uid: u32,
    display_name: String,
    incarnation: String,
}

impl BackupCapabilities {
    fn bindings(&self) -> Result<BTreeMap<String, Binding>, String> {
        let inventory = self.revision("inventory_revision")?;
        if !self.permits(&["workloads"], &["policy.read"]) {
            return Err("Palladium did not authorize container inventory.".into());
        }
        let reply: Value = read(
            &json!({"version":2,"op":"workloads"}),
            "container inventory",
        )?;
        if reply["rules_revision"] != self.revision("rules_revision")?
            || reply["status_revision"] != self.revision("status_revision")?
            || reply["inventory_revision"] != inventory
        {
            return Err(CHANGED.into());
        }
        let mut bindings = BTreeMap::new();
        let mut seen = std::collections::HashSet::new();
        for row in reply["workloads"]
            .as_array()
            .ok_or("Invalid Palladium workloads.")?
        {
            if row["target"]["kind"] != "container" {
                continue;
            }
            let id = row["target"]["id"]
                .as_str()
                .ok_or("Missing container identity.")?;
            if !seen.insert(id) {
                return Err("Ambiguous container identity.".into());
            }
            if row["coverage"] != "unsupported" || row["reason"] != "first_packet_unverified" {
                continue;
            }
            let binding: Binding =
                serde_json::from_value(row.clone()).map_err(|_| "Invalid Palladium binding.")?;
            if binding.incarnation.is_empty()
                || !matches!(binding.runtime.as_str(), "docker" | "podman")
            {
                return Err("Invalid Palladium binding.".into());
            }
            bindings.insert(id.to_owned(), binding);
        }
        Ok(bindings)
    }
}
