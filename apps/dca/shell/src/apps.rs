//! The apps a rule can be about, by the names the firewall knows them by.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Serialize;

use crate::platform;

#[derive(Serialize)]
pub struct App {
    pub id: String,
    pub name: String,
    /// A data URL, or empty.
    pub icon: String,
    /// It came with the system; the others the member installed.
    pub system: bool,
    /// A rule for its ID does not reach it: D-Bus starts it in a unit that does not name it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub uncovered: bool,
    /// Shows web pages with the shared `WebView2`, which a rule for the app does not reach.
    pub webview: bool,
}

#[tauri::command(async)]
pub fn apps() -> Vec<App> {
    platform::apps()
}

pub fn data_url(kind: &str, bytes: &[u8]) -> String {
    format!("data:image/{kind};base64,{}", STANDARD.encode(bytes))
}
