//! A program the member adds to the firewall by its path.

use tauri::AppHandle;
use tauri_plugin_dialog::DialogExt;

use crate::platform;

/// The path the firewall knows a program by, for a path or the name of a command.
#[tauri::command(async)]
pub fn program(text: String) -> Result<String, String> {
    platform::resolve(&platform::find_program(text.trim())?)
}

/// Asks for a program's file. Returns nothing when the member chose none.
#[tauri::command(async)]
pub fn pick_program(app: AppHandle) -> Result<Option<String>, String> {
    let Some(file) = app.dialog().file().blocking_pick_file() else {
        return Ok(None);
    };
    let path = file.into_path().map_err(|error| error.to_string())?;
    platform::resolve(&path).map(Some)
}
