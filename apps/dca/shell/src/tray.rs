//! The system tray menu: status, address, exit node, trusted network, firewall, and the way to
//! the window.

use serde_json::{Value, json};
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, Wry};
use tauri_plugin_clipboard_manager::ClipboardExt;

use crate::state::Watcher;
use crate::{helper, show};

const ID: &str = "ztnet";
#[cfg(not(target_os = "macos"))]
const ICON: &[u8] = include_bytes!("../../../../docs/brand/icons/icon-64.png");
/// One color, which the menu bar turns dark or light.
#[cfg(target_os = "macos")]
const ICON: &[u8] = include_bytes!("../../../dmg/menu-bar.png");

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    if exists(app) {
        return Ok(());
    }
    let latest = app
        .try_state::<Watcher>()
        .and_then(|watcher| watcher.latest());
    let tray = TrayIconBuilder::with_id(ID);
    #[cfg(target_os = "macos")]
    let tray = tray.icon_templated(Image::from_bytes(ICON)?);
    #[cfg(not(target_os = "macos"))]
    let tray = tray.icon(Image::from_bytes(ICON)?);
    tray.tooltip("ZTNET")
        .menu(&menu(app, &latest.unwrap_or_default())?)
        .on_menu_event(|app, event| chosen(app, event.id().as_ref()))
        .build(app)?;
    Ok(())
}

pub fn exists(app: &AppHandle) -> bool {
    app.tray_by_id(ID).is_some()
}

pub fn remove(app: &AppHandle) {
    app.remove_tray_by_id(ID);
}

pub fn update(app: &AppHandle, state: &Value) {
    let (handle, state) = (app.clone(), state.clone());
    // Menus belong to the main thread.
    let _ = app.run_on_main_thread(move || {
        if let (Some(tray), Ok(menu)) = (handle.tray_by_id(ID), menu(&handle, &state)) {
            let _ = tray.set_menu(Some(menu));
        }
    });
}

fn chosen(app: &AppHandle, id: &str) {
    let request = match id {
        "open" => return show(app),
        "quit" => return app.exit(0),
        "connect" => {
            let Some(state) = app.state::<Watcher>().latest() else {
                return;
            };
            json!({ "op": "connect", "on": !connected(&state) })
        }
        "address" => {
            let state = app.state::<Watcher>().latest().unwrap_or_default();
            let address = state["network"]["ipv4"].as_str().unwrap_or_default();
            let _ = app.clipboard().write_text(address);
            return;
        }
        _ => match id.split_once(':') {
            Some(("go", page)) => {
                let _ = app.emit("go", page);
                return show(app);
            }
            Some(("exit", exit)) => json!({ "op": "exit", "id": exit }),
            _ => return,
        },
    };
    let app = app.clone();
    std::thread::spawn(move || {
        // The window shows why it did not work, if it did not.
        if helper::network(&request).is_err() {
            show(&app);
        }
        app.state::<Watcher>().refresh();
    });
}

fn connected(state: &Value) -> bool {
    matches!(
        state["network"]["state"].as_str(),
        Some("Running" | "Starting")
    )
}

fn joined(state: &Value) -> bool {
    !matches!(
        state["network"]["state"].as_str(),
        None | Some("NoState" | "NeedsLogin" | "NeedsMachineAuth")
    )
}

fn status(state: &Value) -> String {
    let paused = state["trusted"]["paused"].as_str().unwrap_or_default();
    match state["network"]["state"].as_str() {
        None => "ZTNET Is Not Running".into(),
        Some("Running") => "Connected".into(),
        Some("Starting") => "Connecting".into(),
        Some("NeedsMachineAuth") => "Waiting For Approval".into(),
        Some("NoState" | "NeedsLogin") => "Not On A Network".into(),
        Some(_) if !paused.is_empty() => format!("Paused At {paused}"),
        Some(_) => "Turned Off".into(),
    }
}

fn firewall(state: &Value) -> String {
    if state["firewall"].is_null() {
        return "Not Running".into();
    }
    if state["firewall"]["status"]["on"] == false {
        return "Off".into();
    }
    let blocked = state["firewall"]["rules"]["apps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|rule| rule["mode"] == "block")
        .count();
    format!("{blocked} Blocked")
}

fn trusted(state: &Value) -> String {
    let name = |key: &str| {
        state["trusted"][key]
            .as_str()
            .filter(|name| !name.is_empty())
    };
    name("paused")
        .or(name("anyway"))
        .unwrap_or("Not On One")
        .into()
}

fn menu(app: &AppHandle, state: &Value) -> tauri::Result<Menu<Wry>> {
    let item =
        |id: &str, text: &str, enabled| MenuItem::with_id(app, id, text, enabled, None::<&str>);
    let line = || PredefinedMenuItem::separator(app);
    let menu = Menu::new(app)?;
    menu.append(&item("status", &status(state), false)?)?;
    if joined(state) {
        let on = connected(state);
        menu.append(&CheckMenuItem::with_id(
            app,
            "connect",
            "Connect",
            true,
            on,
            None::<&str>,
        )?)?;
        if let Some(address) = state["network"]["ipv4"]
            .as_str()
            .filter(|text| !text.is_empty())
        {
            menu.append(&item("address", &format!("Copy {address}"), true)?)?;
        }
        menu.append(&line()?)?;
        menu.append(&exits(app, state)?)?;
    }
    menu.append(&item(
        "go:trusted",
        &format!("Trusted Network: {}", trusted(state)),
        true,
    )?)?;
    if !cfg!(target_os = "macos") {
        menu.append(&item(
            "go:firewall",
            &format!("Firewall: {}", firewall(state)),
            true,
        )?)?;
    }
    menu.append(&line()?)?;
    menu.append(&item("open", "Open ZTNET", true)?)?;
    menu.append(&item("go:settings", "Settings", true)?)?;
    menu.append(&item("quit", "Quit ZTNET", true)?)?;
    Ok(menu)
}

fn exits(app: &AppHandle, state: &Value) -> tauri::Result<Submenu<Wry>> {
    let chosen = state["network"]["exit"].as_str().unwrap_or_default();
    let mut title = "None";
    let mut items = vec![CheckMenuItem::with_id(
        app,
        "exit:",
        "None (Direct)",
        true,
        chosen.is_empty(),
        None::<&str>,
    )?];
    for exit in state["network"]["exits"].as_array().into_iter().flatten() {
        let (Some(id), Some(name)) = (exit["id"].as_str(), exit["name"].as_str()) else {
            continue;
        };
        if id == chosen {
            title = name;
        }
        items.push(CheckMenuItem::with_id(
            app,
            format!("exit:{id}"),
            name,
            exit["online"] == true,
            id == chosen,
            None::<&str>,
        )?);
    }
    let items: Vec<&dyn IsMenuItem<Wry>> = items.iter().map(|item| item as _).collect();
    Submenu::with_items(app, format!("Exit Node: {title}"), true, &items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_the_connection_does() {
        let state = |backend: &str, paused: &str| json!({ "network": { "state": backend }, "trusted": { "paused": paused } });
        assert_eq!(status(&json!({ "network": null })), "ZTNET Is Not Running");
        assert_eq!(status(&state("Running", "")), "Connected");
        assert_eq!(status(&state("Stopped", "Home")), "Paused At Home");
        assert_eq!(status(&state("Stopped", "")), "Turned Off");
        assert_eq!(trusted(&state("Stopped", "Home")), "Home");
        assert!(joined(&state("Stopped", "")) && !joined(&state("NeedsLogin", "")));
    }

    #[test]
    fn counts_blocked_apps() {
        let mut state = json!({ "firewall": {
            "status": { "on": true },
            "rules": { "apps": [{ "app": "a", "mode": "block" }, { "app": "b", "mode": "allow" }] },
        } });
        assert_eq!(firewall(&state), "1 Blocked");
        state["firewall"]["status"]["on"] = json!(false);
        assert_eq!(firewall(&state), "Off");
        assert_eq!(firewall(&json!({ "firewall": null })), "Not Running");
    }
}
