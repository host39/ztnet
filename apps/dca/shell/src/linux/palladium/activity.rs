//! One live traversal for the desktop window. Only the daemon issues session tokens.
use std::io::{Read, Write};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::linux::palladium::{Capabilities, Operation, Target, ask, invalid, stale};

// Palladium's Linux history and change readers at d180733ac82e.
const MAX_PAGE: u16 = 256;
const DEFAULT_PAGE: u16 = 100;
const LIFETIME: Duration = Duration::from_secs(60);

#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Filter {
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<Kind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    search: Option<String>,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Allowed,
    Blocked,
    Change,
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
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
    kind: Kind,
    #[serde(skip_serializing_if = "Option::is_none")]
    target: Option<Target>,
    #[serde(skip_serializing_if = "Option::is_none")]
    incarnation: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    destination: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    domain: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    change: Option<String>,
    first: u64,
    last: u64,
    count: u64,
}

impl Event {
    fn valid(&self) -> bool {
        if self.id.is_empty() || self.count == 0 || self.first > self.last {
            return false;
        }
        if self.kind == Kind::Change {
            return self
                .change
                .as_ref()
                .is_some_and(|change| !change.is_empty())
                && self.target.is_none()
                && self.incarnation.is_none()
                && self.reason.is_none()
                && self.destination.is_none()
                && self.domain.is_none();
        }
        self.target
            .as_ref()
            .is_some_and(|target| !target.id.trim().is_empty())
            && self.change.is_none()
            && match self.kind {
                Kind::Blocked => self
                    .reason
                    .as_ref()
                    .is_some_and(|reason| !reason.is_empty()),
                Kind::Allowed => self.reason.is_none(),
                Kind::Change => false,
            }
    }
}

#[derive(Deserialize, Serialize)]
struct Response {
    generation: String,
    #[serde(deserialize_with = "Option::deserialize")]
    changes_cursor: Option<Cursor>,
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

fn reset() -> Value {
    json!({"code":"cursor_reset","message":"Activity changed or expired. Reload the authorized history."})
}

#[derive(Deserialize)]
struct Token {
    session: String,
}

#[derive(Serialize)]
struct Query<'a> {
    session: &'a str,
    #[serde(flatten)]
    op: &'a Operation,
}

struct Traversal {
    token: Token,
    started: Instant,
    access: Capabilities,
    filter: Option<Filter>,
    older: Option<Cursor>,
    changes: Option<Cursor>,
}

impl Traversal {
    fn close<Stream: Read + Write>(&self, stream: Stream) -> Result<(), Value> {
        #[derive(Deserialize)]
        struct Closed {
            closed: bool,
        }
        let result: Closed = ask(
            stream,
            &json!({"op":"close_session", "session":self.token.session}),
        )?;
        if !result.closed {
            return Err(invalid());
        }
        Ok(())
    }

    fn check(&self, access: &Capabilities, op: &Operation) -> Result<(), Value> {
        if self.started.elapsed() >= LIFETIME || generation(&self.access) != generation(access) {
            return Err(reset());
        }
        match op {
            Operation::Activity { before, filter, .. }
                if before == &self.older && filter == &self.filter =>
            {
                Ok(())
            }
            // The first page opens a change feed over the entire snapshot.
            // Its cursor can advance independently of historical pagination.
            Operation::ActivityChanges { cursor, .. } if Some(cursor) == self.changes.as_ref() => {
                Ok(())
            }
            _ => Err(reset()),
        }
    }

    fn validate(
        &mut self,
        op: &Operation,
        current: &Capabilities,
        mut response: Response,
    ) -> Result<Value, Value> {
        if self.started.elapsed() >= LIFETIME
            || generation(&self.access) != Some(&response.generation)
            || generation(current) != Some(&response.generation)
        {
            return Err(reset());
        }
        let entries = match (op, &mut response.records) {
            (
                Operation::Activity { limit, before, .. },
                Records::Page {
                    entries,
                    older_cursor,
                },
            ) => {
                let max = limit.map_or(DEFAULT_PAGE, |value| value.get());
                if entries.len() > usize::from(max)
                    || (older_cursor.is_some() && (entries.is_empty() || older_cursor == before))
                    || (before.is_some()
                        && response.changes_cursor.is_some()
                        && response.changes_cursor != self.changes)
                {
                    return Err(invalid());
                }
                self.older.clone_from(older_cursor);
                entries
            }
            (
                Operation::ActivityChanges { limit, cursor },
                Records::Changes {
                    upserts,
                    deleted,
                    has_more,
                },
                // The journal applies the limit before grouping. Each selected
                // ID contributes at most one update or one deletion.
            ) if upserts.len() + deleted.len() <= usize::from(limit.get())
                && !deleted.iter().any(String::is_empty)
                && response
                    .changes_cursor
                    .as_ref()
                    .is_some_and(|next| !*has_more || next != cursor) =>
            {
                upserts
            }
            _ => return Err(invalid()),
        };
        let kind = self.filter.as_ref().and_then(|filter| filter.kind);
        let destinations = self.access.has("destinations.read");
        for event in entries {
            if !event.valid() || kind.is_some_and(|kind| event.kind != kind) {
                return Err(invalid());
            }
            if !destinations {
                event.destination = None;
                event.domain = None;
            }
        }
        // Palladium issues the delta cursor with the first page. Older pages
        // describe the same snapshot and can return null for this field.
        if !matches!(
            op,
            Operation::Activity {
                before: Some(_),
                ..
            }
        ) {
            self.changes.clone_from(&response.changes_cursor);
        }
        Ok(json!(response))
    }
}

#[derive(Default)]
struct Slot {
    live: Option<Traversal>,
    reading: bool,
    abandoned: bool,
    exiting: bool,
}

#[derive(Default)]
pub(crate) struct History(Mutex<Slot>);

impl History {
    pub(super) fn page<Stream: Read + Write>(
        &self,
        op: &Operation,
        mut open: impl FnMut() -> Result<Stream, Value>,
    ) -> Result<Value, Value> {
        if let Operation::Activity {
            limit: Some(limit), ..
        }
        | Operation::ActivityChanges { limit, .. } = op
            && limit.get() > MAX_PAGE
        {
            return Err(
                json!({"code":"invalid_request","message":format!("Choose an Activity page size from 1 to {MAX_PAGE}.")}),
            );
        }
        let previous = {
            let mut slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            if slot.exiting {
                return Err(stale());
            }
            if slot.reading {
                return Err(json!({"code":"busy","message":"An Activity read is in progress."}));
            }
            slot.reading = true;
            slot.abandoned = false;
            slot.live.take()
        };

        // Leave the slot unlocked during socket I/O so shutdown can cancel the read.
        let result = Self::request(op, previous, &mut open);
        let mut slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        slot.reading = false;
        let (live, page) = result?;
        if slot.exiting || slot.abandoned {
            drop(slot);
            let _ = open().and_then(|stream| live.close(stream));
            return Err(stale());
        }
        if live.older.is_some() || live.changes.is_some() {
            slot.live = Some(live);
        } else {
            drop(slot);
            live.close(open()?)?;
        }
        Ok(page)
    }

    fn request<Stream: Read + Write>(
        op: &Operation,
        previous: Option<Traversal>,
        open: &mut impl FnMut() -> Result<Stream, Value>,
    ) -> Result<(Traversal, Value), Value> {
        let access = Capabilities::fetch(open()?)?;
        access.authorize(op)?;
        if generation(&access).is_none() {
            return Err(invalid());
        }
        let mut live = if let Operation::Activity {
            before: None,
            filter,
            ..
        } = op
        {
            // A restart or grant rotation already invalidated the previous session.
            if let Some(old) = previous
                && old.access.same_access(&access)
            {
                let _ = open().and_then(|stream| old.close(stream));
            }
            let token: Token = ask(open()?, &json!({"op":"open_session"}))?;
            if token.session.is_empty() {
                return Err(invalid());
            }
            Traversal {
                token,
                started: Instant::now(),
                access,
                filter: filter.clone(),
                older: None,
                changes: None,
            }
        } else {
            let live = previous.ok_or_else(reset)?;
            if !live.access.same_access(&access) {
                return Err(stale());
            }
            if let Err(error) = live.check(&access, op) {
                let _ = open().and_then(|stream| live.close(stream));
                return Err(error);
            }
            live
        };
        let query = Query {
            session: &live.token.session,
            op,
        };
        let response = ask(open()?, &query);
        // Even a failed page can coincide with a restart. Recheck before closing.
        let current = Capabilities::fetch(open()?)?;
        if !live.access.same_access(&current) {
            return Err(stale());
        }
        match response.and_then(|page| live.validate(op, &current, page)) {
            Ok(page) => Ok((live, page)),
            Err(error) => {
                let _ = open().and_then(|stream| live.close(stream));
                Err(error)
            }
        }
    }

    pub(super) fn abandon<Stream: Read + Write>(
        &self,
        connect: impl FnMut() -> std::io::Result<Stream>,
    ) {
        let mut slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        slot.abandoned = true;
        let live = slot.live.take();
        drop(slot);
        Self::close(live, connect);
    }

    pub(crate) fn release<Stream: Read + Write>(
        &self,
        exiting: bool,
        connect: impl FnMut() -> std::io::Result<Stream>,
    ) {
        let mut slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        slot.exiting |= exiting;
        let live = slot
            .live
            .take_if(|live| exiting || live.started.elapsed() >= LIFETIME);
        drop(slot);
        Self::close(live, connect);
    }

    fn close<Stream: Read + Write>(
        live: Option<Traversal>,
        mut connect: impl FnMut() -> std::io::Result<Stream>,
    ) {
        if let Some(live) = live
            && let Ok(stream) = connect()
            && let Ok(access) = Capabilities::fetch(stream)
            && live.access.same_access(&access)
            && let Ok(stream) = connect()
        {
            let _ = live.close(stream);
        }
    }
}
