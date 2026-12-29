//! Blocked attempts for the Activity list: repeats of the same app, destination and reason fold
//! into one entry; at most 1000 entries and 7 days; kept on the device only.

use std::fs;
use std::net::IpAddr;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::rules::Reason;

pub const MAX_ENTRIES: usize = 1000;
pub const MAX_AGE: u64 = 7 * 24 * 60 * 60;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub app: String,
    pub destination: IpAddr,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    pub reason: Reason,
    pub count: u64,
    /// Unix seconds.
    pub first: u64,
    pub last: u64,
}

#[derive(Debug, Default)]
pub struct Activity {
    entries: Vec<Entry>,
    pub changed: bool,
}

impl Activity {
    pub fn load(path: &Path, now: u64) -> Self {
        let entries = fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Vec<Entry>>(&bytes).ok())
            .unwrap_or_default();
        let mut activity = Self {
            entries,
            changed: false,
        };
        activity.trim(now);
        activity
    }

    pub fn record(
        &mut self,
        app: &str,
        destination: IpAddr,
        domain: Option<String>,
        reason: Reason,
        now: u64,
    ) {
        self.changed = true;
        if let Some(entry) = self.entries.iter_mut().find(|entry| {
            entry.app == app && entry.destination == destination && entry.reason == reason
        }) {
            entry.count += 1;
            entry.last = now;
            if domain.is_some() {
                entry.domain = domain;
            }
        } else {
            self.entries.push(Entry {
                app: app.into(),
                destination,
                domain,
                reason,
                count: 1,
                first: now,
                last: now,
            });
        }
        self.trim(now);
    }

    /// Moves entries to the program an app runs now, so they stay with its rule.
    #[cfg(any(windows, test))]
    pub fn rename(&mut self, current: impl Fn(&str) -> Option<String>) {
        for mut entry in std::mem::take(&mut self.entries) {
            if let Some(app) = current(&entry.app)
                && app != entry.app
            {
                entry.app = app;
                self.changed = true;
            }
            let same = self.entries.iter_mut().find(|one| {
                one.app == entry.app
                    && one.destination == entry.destination
                    && one.reason == entry.reason
            });
            if let Some(one) = same {
                one.count += entry.count;
                one.first = one.first.min(entry.first);
                one.last = one.last.max(entry.last);
                one.domain = one.domain.take().or(entry.domain);
            } else {
                self.entries.push(entry);
            }
        }
    }

    /// Drops entries older than seven days, then the least recent ones beyond the cap.
    fn trim(&mut self, now: u64) {
        self.entries
            .retain(|entry| now.saturating_sub(entry.last) <= MAX_AGE);
        if self.entries.len() > MAX_ENTRIES {
            self.entries
                .sort_by_key(|entry| std::cmp::Reverse(entry.last));
            self.entries.truncate(MAX_ENTRIES);
        }
    }

    /// Most recent first.
    pub fn list(&mut self, now: u64) -> Vec<Entry> {
        self.trim(now);
        let mut entries = self.entries.clone();
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.last));
        entries
    }

    /// Writes the list with a rename, so a crash leaves the old or the new file.
    pub fn save(&mut self, path: &Path) -> std::io::Result<()> {
        let temporary = path.with_extension("tmp");
        fs::write(&temporary, serde_json::to_vec(&self.entries)?)?;
        fs::rename(&temporary, path)?;
        self.changed = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_an_app_to_its_new_path() {
        let mut activity = Activity::default();
        let address: IpAddr = "192.0.2.1".parse().expect("ip");
        activity.record("/app-1/chat", address, None, Reason::App, 10);
        activity.record("/app-2/chat", address, None, Reason::App, 20);
        activity.rename(|_| Some("/app-2/chat".into()));
        let list = activity.list(20);
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].app.as_str(), list[0].count), ("/app-2/chat", 2));
    }

    #[test]
    fn folds_repeats_and_keeps_limits() {
        let mut activity = Activity::default();
        let address: IpAddr = "192.0.2.1".parse().expect("ip");
        activity.record("firefox", address, None, Reason::Sites, 10);
        activity.record(
            "firefox",
            address,
            Some("example.com".into()),
            Reason::Sites,
            20,
        );
        activity.record("firefox", address, None, Reason::App, 30);
        let list = activity.list(30);
        assert_eq!(list.len(), 2);
        assert_eq!(list[1].count, 2);
        assert_eq!((list[1].first, list[1].last), (10, 20));
        assert_eq!(list[1].domain.as_deref(), Some("example.com"));

        for index in 0..1100u32 {
            activity.record(
                "app",
                IpAddr::from(index.to_be_bytes()),
                None,
                Reason::App,
                100 + u64::from(index),
            );
        }
        assert_eq!(activity.list(1200).len(), MAX_ENTRIES);
        assert!(activity.list(1199 + MAX_AGE + 1).len() < MAX_ENTRIES);
        assert!(activity.list(2000 + MAX_AGE).is_empty());
    }

    #[test]
    fn survives_a_restart() {
        let directory = std::env::temp_dir().join(format!("ztnet-activity-{}", std::process::id()));
        fs::create_dir_all(&directory).expect("directory");
        let path = directory.join("activity.json");
        let mut activity = Activity::default();
        activity.record(
            "firefox",
            "2001:db8::1".parse().expect("ip"),
            None,
            Reason::App,
            50,
        );
        activity.save(&path).expect("save");
        let mut loaded = Activity::load(&path, 60);
        assert_eq!(loaded.list(60).len(), 1);
        fs::remove_dir_all(&directory).expect("cleanup");
    }
}
