//! The commands about the network on Windows and macOS: each is a request the desktop app makes
//! too, so both decide the same way.

use serde_json::Value;

use crate::backup;
use crate::cli::say;
use crate::desktop::Request;

/// Runs a command by the requests `ask` answers, or returns nothing for one it does not know.
pub fn run(
    arguments: &[String],
    ask: impl Fn(Request) -> Result<Value, String>,
) -> Option<Result<(), String>> {
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let request = match words.as_slice() {
        ["up"] => Request::Connect { on: true },
        ["down"] => Request::Connect { on: false },
        ["trusted"] | ["trusted", "list"] => return Some(list_trusted(ask)),
        ["trusted", "add", name, options @ ..] => match trust(name, options) {
            Ok(request) => request,
            Err(error) => return Some(Err(error)),
        },
        ["trusted", "remove", name] => Request::Distrust {
            name: (*name).into(),
        },
        ["trusted", "on"] => Request::PauseOnTrusted { on: true },
        ["trusted", "off"] => Request::PauseOnTrusted { on: false },
        ["trusted", "home", "pause"] => Request::AtHome { exit_only: false },
        ["trusted", "home", "exit"] => Request::AtHome { exit_only: true },
        ["backup" | "restore", ..] => return Some(copy(arguments, ask)),
        _ => return None,
    };
    Some(ask(request).map(drop))
}

fn trust(name: &str, options: &[&str]) -> Result<Request, String> {
    let (any, check) = match options {
        [] => (false, None),
        ["--any-ssid"] => (true, None),
        ["--check", check] => (false, Some(*check)),
        ["--any-ssid", "--check", check] | ["--check", check, "--any-ssid"] => (true, Some(*check)),
        _ => return Err(format!("unknown option: {}", options.join(" "))),
    };
    Ok(Request::Trust {
        name: name.into(),
        any,
        check: check.map(String::from),
    })
}

fn list_trusted(ask: impl Fn(Request) -> Result<Value, String>) -> Result<(), String> {
    let state = ask(Request::State)?;
    let trusted = &state["trusted"];
    let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
    let either = |flag: &str, yes, no| if trusted[flag] == true { yes } else { no };
    say(&format!(
        "Pause On Trusted Networks: {}",
        either("enabled", "on", "off")
    ));
    say(&format!(
        "At home: {}",
        either("exit_only", "exit node off", "paused")
    ));
    for (name, label) in [("paused", "Paused on"), ("anyway", "Connect Anyway on")] {
        if !text(&trusted[name]).is_empty() {
            say(&format!("{label}: {}", text(&trusted[name])));
        }
    }
    for network in trusted["networks"].as_array().into_iter().flatten() {
        let ssid = match text(&network["ssid"]) {
            name if name.is_empty() => "(any)".into(),
            name => name,
        };
        say(&format!(
            "{}\tWi-Fi {ssid}\trouter check {} {}",
            text(&network["name"]),
            text(&network["check"]),
            text(&network["pin"])
        ));
    }
    Ok(())
}

fn copy(
    arguments: &[String],
    ask: impl Fn(Request) -> Result<Value, String>,
) -> Result<(), String> {
    let document = || match ask(Request::Backup)? {
        Value::String(text) => Ok(text),
        _ => Err("ZTNET answered no backup".into()),
    };
    backup::run(arguments, document, |text| {
        let backup = text.to_string();
        let preview = ask(Request::Preview {
            backup: backup.clone(),
        })?;
        let preview = serde_json::from_value(preview).map_err(|error| error.to_string())?;
        let restore = || ask(Request::Restore { backup }).map(|answer| answer["pending"].as_u64());
        Ok((preview, restore))
    })
}
