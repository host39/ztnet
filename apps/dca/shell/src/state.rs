//! Reads both helpers every few seconds and tells the window and the tray what changed.

use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, Manager};

use crate::{helper, tray};

const VISIBLE: Duration = Duration::from_secs(2);
const HIDDEN: Duration = Duration::from_secs(10);

pub struct Watcher {
    wake: SyncSender<()>,
    latest: Arc<Mutex<Option<Value>>>,
}

impl Watcher {
    pub fn start(app: AppHandle) -> Self {
        let (wake, woken) = sync_channel(1);
        let latest = Arc::new(Mutex::new(None));
        let kept = Arc::clone(&latest);
        thread::spawn(move || watch(&app, &woken, &kept));
        Self { wake, latest }
    }

    /// Reads again now. A full channel means that is about to happen anyway.
    pub fn refresh(&self) {
        let _ = self.wake.try_send(());
    }

    pub fn latest(&self) -> Option<Value> {
        self.latest
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

fn watch(app: &AppHandle, woken: &Receiver<()>, latest: &Mutex<Option<Value>>) {
    loop {
        #[cfg(target_os = "linux")]
        crate::linux::release_activity(false);
        let state = read();
        let changed = {
            let mut kept = latest.lock().unwrap_or_else(PoisonError::into_inner);
            let changed = kept.as_ref() != Some(&state);
            *kept = Some(state.clone());
            changed
        };
        if changed {
            let _ = app.emit("state", &state);
            tray::update(app, &state);
        }
        let visible = app
            .get_webview_window("main")
            .is_some_and(|window| window.is_visible().unwrap_or(false));
        // Both a wake and the end of the wait mean: read again.
        let _ = woken.recv_timeout(if visible { VISIBLE } else { HIDDEN });
    }
}

fn read() -> Value {
    let mut state = match helper::network(&json!({ "op": "state" })) {
        Ok(mut state) => {
            state["error"] = json!("");
            state
        }
        Err(error) => json!({ "network": null, "trusted": null, "changes": [], "error": error }),
    };
    (state["firewall"], state["firewall_error"]) = match firewall() {
        Ok(firewall) => (firewall, json!("")),
        Err(error) => (Value::Null, json!(error)),
    };
    #[cfg(target_os = "linux")]
    {
        let installed = |path: &str| std::path::Path::new(path).is_file();
        state["palladium_installed"] =
            json!(installed("/usr/bin/palladium-firewalld") || !state["firewall"].is_null());
        state["headquarter_installed"] = json!(
            installed("/usr/bin/headquarter-agent") || installed("/usr/sbin/headquarter-agent")
        );
    }
    state
}

#[cfg(windows)]
fn firewall() -> Result<Value, String> {
    let ask = |op: &str| helper::firewall(&json!({ "op": op }));
    let status = ask("status")?;
    Ok(json!({ "status": status, "rules": ask("rules")?, "activity": ask("activity")? }))
}

#[cfg(target_os = "linux")]
fn firewall() -> Result<Value, String> {
    let ask = |op: &str| helper::firewall(&json!({ "op": op }));
    let status = ask("status")?;
    let rules = ask("rules")?;
    let activity = helper::firewall(&json!({ "op": "activity", "filter": { "kind": "blocked" } }))
        .or_else(|_| ask("activity"));
    let (activity, activity_error) = match activity {
        Ok(Value::Array(entries)) => (Value::Array(entries), Value::Null),
        Ok(mut answer) => (answer["entries"].take(), Value::Null),
        Err(error) => (json!([]), json!(error)),
    };
    Ok(
        json!({ "status": status, "rules": rules, "activity": activity, "activity_error": activity_error }),
    )
}

/// macOS has none, and the page shows none.
#[cfg(target_os = "macos")]
fn firewall() -> Result<Value, String> {
    Ok(Value::Null)
}
