//! ZTNET for the desktop (`docs/desktop.md`): one window and a system tray menu. The app runs as
//! the member. Everything that needs more goes to ZTNET's service over two local sockets, on
//! Windows two pipes: one for the firewall, one for the network. macOS has no service and no
//! firewall; there the app runs the `ztnet` command it brings along.

// Without it Windows opens a console next to the window.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(target_os = "macos"))]
mod apps;
mod helper;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
mod options;
#[cfg(not(target_os = "macos"))]
mod program;
mod state;
mod tray;
#[cfg(windows)]
mod windows;

use serde_json::Value;
use tauri::{AppHandle, Manager, State, WindowEvent};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

#[cfg(target_os = "linux")]
use crate::linux as platform;
#[cfg(target_os = "macos")]
use crate::macos as platform;
use crate::options::Options;
use crate::state::Watcher;
#[cfg(windows)]
use crate::windows as platform;

/// What start on login passes: the app starts in the tray, without a window.
const HIDDEN: &str = "--hidden";

/// A backup is far smaller; `ztnet restore` reads no more either.
const MAX_BACKUP: u64 = 1 << 20;

fn main() {
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, arguments, _| {
            if !arguments.iter().any(|argument| argument == HIDDEN) {
                show(app);
            }
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![HIDDEN]),
        ))
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let handle = app.handle();
            // Without a tray, a hidden window could not come back.
            let tray = Options::read(handle).tray && tray::create(handle).is_ok();
            app.manage(Watcher::start(handle.clone()));
            #[cfg(target_os = "macos")]
            platform::follow_networks();
            if !tray || !std::env::args().any(|argument| argument == HIDDEN) {
                show(handle);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            #[cfg(target_os = "linux")]
            if matches!(
                event,
                WindowEvent::Focused(false)
                    | WindowEvent::CloseRequested { .. }
                    | WindowEvent::Destroyed
            ) {
                linux::preview::cancel();
            }
            if let WindowEvent::CloseRequested { api, .. } = event
                // On macOS an app stays without its window, and the Dock brings it back.
                && (cfg!(target_os = "macos") || tray::exists(window.app_handle()))
                && window.hide().is_ok()
            {
                api.prevent_close();
            }
        })
        .invoke_handler(tauri::generate_handler![
            state,
            refresh,
            network,
            #[cfg(not(target_os = "macos"))]
            firewall,
            #[cfg(not(target_os = "macos"))]
            apps::apps,
            #[cfg(not(target_os = "macos"))]
            program::program,
            #[cfg(not(target_os = "macos"))]
            program::pick_program,
            copy,
            open_sign_in,
            save_backup,
            open_backup,
            #[cfg(target_os = "linux")]
            preview_backup,
            options::options,
            options::set_options,
        ])
        .build(tauri::generate_context!());
    let Ok(app) = result else {
        std::process::exit(1);
    };
    app.run(|_app, _event| {
        #[cfg(target_os = "linux")]
        if let tauri::RunEvent::Exit = _event {
            linux::release_activity(true);
            linux::preview::cancel();
        }
        // A click on the app in the Dock.
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Reopen { .. } = _event {
            show(_app);
        }
    });
}

pub fn show(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        app.state::<Watcher>().refresh();
    }
}

/// The latest state, for a page that just loaded.
#[tauri::command]
fn state(watcher: State<'_, Watcher>) -> Option<Value> {
    watcher.latest()
}

#[tauri::command]
fn refresh(watcher: State<'_, Watcher>) {
    watcher.refresh();
}

#[tauri::command(async)]
fn network(request: Value, watcher: State<'_, Watcher>) -> Result<Value, String> {
    #[cfg(target_os = "linux")]
    linux::preview::network(&request)?;
    let result = helper::network(&request);
    watcher.refresh();
    result
}

#[cfg(not(target_os = "macos"))]
#[tauri::command(async)]
fn firewall(request: Value, watcher: State<'_, Watcher>) -> Result<Value, Value> {
    #[cfg(target_os = "linux")]
    if request.get("version").is_some() {
        return linux::FIREWALL.read(request, || {
            linux::firewall(std::time::Duration::from_secs(12))
        });
    }
    let result = helper::firewall(&request).map_err(Value::String);
    watcher.refresh();
    result
}

/// Through the shell: the page's own clipboard access needs a permission WebKitGTK lacks.
#[tauri::command]
fn copy(app: AppHandle, text: String) -> Result<(), String> {
    app.clipboard()
        .write_text(text)
        .map_err(|error| format!("cannot copy: {error}"))
}

/// Opens the server's sign-in page. The address comes from the server, so only a web address
/// leaves for the browser.
#[tauri::command]
fn open_sign_in(app: AppHandle, address: String) -> Result<(), String> {
    if !address.starts_with("https://") && !address.starts_with("http://") {
        return Err("the server sent no web address to sign in at".into());
    }
    app.opener()
        .open_url(address, None::<&str>)
        .map_err(|error| format!("cannot open the browser: {error}"))
}

/// Asks where to save a backup. Returns whether the member chose a file.
#[tauri::command(async)]
fn save_backup(app: AppHandle, backup: String) -> Result<bool, String> {
    use std::io::Write;

    let picked = app
        .dialog()
        .file()
        .add_filter("ZTNET Backup", &["json"])
        .set_file_name("ztnet-backup.json")
        .blocking_save_file();
    let Some(file) = picked else { return Ok(false) };
    let path = file.into_path().map_err(|error| error.to_string())?;
    // It names apps, sites and Wi-Fi networks, so only the member reads it.
    platform::private_file()
        .open(&path)
        .and_then(|mut file| writeln!(file, "{backup}").and_then(|()| file.sync_all()))
        .map(|()| true)
        .map_err(|error| format!("{}: {error}", path.display()))
}

/// Linux version 2 files return a one-shot selection handle instead of their contents.
#[tauri::command(async)]
fn open_backup(app: AppHandle) -> Result<Option<Value>, String> {
    use std::io::Read;

    #[cfg(target_os = "linux")]
    linux::preview::cancel();
    let picked = app
        .dialog()
        .file()
        .add_filter("ZTNET Backup", &["json"])
        .blocking_pick_file();
    let Some(file) = picked else { return Ok(None) };
    #[cfg(target_os = "linux")]
    let epoch = linux::preview::epoch();
    let path = file.into_path().map_err(|error| error.to_string())?;
    let mut text = String::new();
    #[cfg(target_os = "linux")]
    let file = linux::preview::regular(&path);
    #[cfg(not(target_os = "linux"))]
    let file = std::fs::File::open(&path);
    file.and_then(|file| file.take(MAX_BACKUP + 1).read_to_string(&mut text))
        .map_err(|error| format!("{}: {error}", path.display()))?;
    if text.len() as u64 > MAX_BACKUP {
        return Err("The backup exceeds 1 MiB.".into());
    }
    #[cfg(target_os = "linux")]
    let selected = linux::preview::select(text, epoch)?;
    #[cfg(not(target_os = "linux"))]
    let selected = Value::String(text);
    Ok(Some(selected))
}

#[cfg(target_os = "linux")]
#[tauri::command(async)]
fn preview_backup(app: AppHandle, handle: String) -> Result<Option<Value>, String> {
    linux::preview::preview(&handle, || {
        app.get_webview_window("main").is_some_and(|window| {
            window.is_visible().unwrap_or(false) && window.is_focused().unwrap_or(false)
        })
    })
}
