//! What the member sets for the app itself: start on login and the system tray.

use std::fs;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};
use tauri_plugin_autostart::ManagerExt;

use crate::tray;

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Options {
    start_on_login: bool,
    pub tray: bool,
}

impl Options {
    /// The tray is on unless its file says otherwise; start on login is the desktop's own entry.
    pub fn read(app: &AppHandle) -> Self {
        Self {
            start_on_login: app.autolaunch().is_enabled().unwrap_or(false),
            tray: !tray_off(app).is_ok_and(|path| path.exists()),
        }
    }
}

fn tray_off(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    let directory = app
        .path()
        .app_config_dir()
        .map_err(|error| error.to_string())?;
    Ok(directory.join("tray-off"))
}

#[tauri::command]
pub fn options(app: AppHandle) -> Options {
    Options::read(&app)
}

#[tauri::command]
pub fn set_options(app: AppHandle, options: Options) -> Result<Options, String> {
    let now = Options::read(&app);
    if options.start_on_login != now.start_on_login {
        let autostart = app.autolaunch();
        if options.start_on_login {
            autostart.enable()
        } else {
            autostart.disable()
        }
        .map_err(|error| format!("cannot change start on login: {error}"))?;
    }
    if options.tray != now.tray {
        let path = tray_off(&app)?;
        if options.tray {
            fs::remove_file(&path).map_err(|error| error.to_string())?;
            tray::create(&app).map_err(|error| format!("cannot show the tray icon: {error}"))?;
        } else {
            path.parent()
                .map_or(Ok(()), fs::create_dir_all)
                .and_then(|()| fs::write(&path, ""))
                .map_err(|error| error.to_string())?;
            tray::remove(&app);
        }
    }
    Ok(Options::read(&app))
}
