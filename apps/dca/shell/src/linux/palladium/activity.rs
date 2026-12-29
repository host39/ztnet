//! Cursors are opaque. The daemon binds each to the caller, live session, projection and filter.

use std::io::{Read, Write};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::linux::palladium::{Capabilities, Operation, Target, ask, invalid, stale};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Filter {
    kind: Decision,
}

#[derive(Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Decision {
    Allowed,
    Blocked,
}

#[derive(Deserialize, Serialize)]
#[serde(try_from = "String")]
pub(super) struct Cursor(String);

impl TryFrom<String> for Cursor {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.is_empty() {
            return Err("Missing Activity cursor");
        }
        Ok(Self(value))
    }
}

#[derive(Deserialize, Serialize)]
struct Event {
    id: String,
    kind: Decision,
    target: Target,
    #[serde(skip_serializing_if = "Option::is_none")]
    incarnation: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    destination: Option<String>,
    reason: String,
    first: u64,
    last: u64,
    count: u64,
}

#[derive(Deserialize, Serialize)]
struct History {
    generation: String,
    changes_cursor: Cursor,
    #[serde(flatten)]
    records: Records,
}

#[derive(Deserialize, Serialize)]
#[serde(untagged, deny_unknown_fields)]
enum Records {
    Page {
        entries: Vec<Event>,
        #[serde(deserialize_with = "Option::deserialize")]
        older_cursor: Option<Cursor>,
    },
    Changes {
        upserts: Vec<Event>,
        deleted: Vec<String>,
        has_more: bool,
    },
}

fn generation(access: &Capabilities) -> Option<&str> {
    access
        .revisions
        .activity_generation
        .as_deref()
        .filter(|value| !value.is_empty())
}

pub(super) fn read<Stream: Read + Write>(
    op: &Operation,
    access: &Capabilities,
    mut open: impl FnMut() -> Result<Stream, Value>,
) -> Result<Value, Value> {
    let initial = generation(access).ok_or_else(invalid)?;
    let mut history: History = ask(open()?, op)?;
    let current = Capabilities::fetch(open()?)?;
    if !access.same_access(&current) {
        return Err(stale());
    }
    // A folded event can advance the sequence while older pages still belong to the same snapshot.
    if history.generation != initial || generation(&current) != Some(initial) {
        return Err(
            json!({"code":"cursor_reset","message":"Activity changed. Reload the authorized history."}),
        );
    }
    let entries = match (op, &mut history.records) {
        (Operation::Activity { filter, limit, .. }, Records::Page { entries, .. }) => {
            if entries.len() as u64 > u64::from(limit.get())
                || filter
                    .as_ref()
                    .is_some_and(|filter| entries.iter().any(|entry| entry.kind != filter.kind))
            {
                return Err(invalid());
            }
            entries
        }
        (
            Operation::ActivityChanges { limit, .. },
            Records::Changes {
                upserts, deleted, ..
            },
        ) if upserts.len() <= usize::from(limit.get()) && !deleted.iter().any(String::is_empty) => {
            upserts
        }
        _ => return Err(invalid()),
    };
    let show_destinations = access.has("destinations.read");
    for event in entries {
        if event.id.is_empty()
            || event.target.id.trim().is_empty()
            || event.count == 0
            || event.first > event.last
        {
            return Err(invalid());
        }
        if !show_destinations {
            event.destination = None;
        }
    }
    Ok(json!(history))
}
