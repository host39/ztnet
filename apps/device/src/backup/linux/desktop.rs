//! Runs as the signed-in member. Only network settings go to the privileged desktop helper.
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use nix::sys::socket::{getsockopt, sockopt::PeerCredentials};
use nix::unistd::Uid;
use serde::Serialize;

use crate::backup::{self, Backup, Preview, VERSION, VERSIONED_FIREWALL_BACKUP};
use crate::control::{MAX_REQUEST, Response};
use crate::desktop::Request;
use crate::palladium::{self, Source};

const INVALID: &str = "Choose a valid Linux version 2 backup.";
const NETWORK: &str = "Could not preview the network and trusted settings.";
const POLICY: &str = "Palladium could not validate the saved policy. Check access, policy support and live container bindings.";
const TOO_LARGE: &str = "The backup or preview is too large.";

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum ResultView {
    PreviewOnly { preview: Preview, mixed: bool },
    Unavailable { message: &'static str },
}

pub fn run() -> Result<(), String> {
    if Uid::current().is_root() || Uid::effective().is_root() {
        return Err("Run desktop preview as the signed-in member.".into());
    }
    let view = preview().unwrap_or_else(|message| ResultView::Unavailable { message });
    let mut reply = serde_json::to_vec(&view).map_err(|_| INVALID)?;
    if reply.len() as u64 >= 2 * MAX_REQUEST {
        return Err(TOO_LARGE.into());
    }
    reply.push(b'\n');
    io::stdout()
        .write_all(&reply)
        .map_err(|error| error.to_string())
}

fn preview() -> Result<ResultView, &'static str> {
    let text = backup::read_source("-").map_err(|_| INVALID)?;
    let (mut wanted, import) = backup::linux::archive(&text).map_err(|_| INVALID)?;
    if wanted.version != VERSIONED_FIREWALL_BACKUP {
        return Err(INVALID);
    }
    let import = import.ok_or(INVALID)?;
    let apps = wanted.firewall.take().ok_or(INVALID)?;
    wanted.version = VERSION;
    let mut preview = network(&wanted)?;
    let mixed = !preview.changes.is_empty() || !preview.skipped.is_empty();
    let Some(Source::Versioned(current)) = palladium::discover().map_err(|_| POLICY)? else {
        return Err("This preview requires a running versioned Palladium service.");
    };
    let review = current.review(import).map_err(|_| POLICY)?;
    let mut changes = backup::rule_changes(&review.saved_apps(), &apps);
    changes.extend(review.container_changes());
    if review.changed() && changes.is_empty() {
        changes.push("Reorder saved application rules.".into());
    }
    changes.append(&mut preview.changes);
    preview.changes = changes;
    Ok(ResultView::PreviewOnly { preview, mixed })
}

fn network(wanted: &Backup) -> Result<Preview, &'static str> {
    let request = Request::Preview {
        backup: serde_json::to_string(wanted).map_err(|_| INVALID)?,
    };
    let mut frame = serde_json::to_vec(&request).map_err(|_| INVALID)?;
    frame.push(b'\n');
    if frame.len() as u64 > MAX_REQUEST {
        return Err(TOO_LARGE);
    }
    let mut stream = UnixStream::connect("/run/ztnet-desktop.sock").map_err(|_| NETWORK)?;
    if !getsockopt(&stream, PeerCredentials).is_ok_and(|peer| peer.uid() == 0) {
        return Err(NETWORK);
    }
    let timeout = Some(Duration::from_secs(12));
    stream.set_read_timeout(timeout).map_err(|_| NETWORK)?;
    stream.set_write_timeout(timeout).map_err(|_| NETWORK)?;
    stream.write_all(&frame).map_err(|_| NETWORK)?;
    let mut line = Vec::new();
    BufReader::new(stream)
        .take(MAX_REQUEST + 1)
        .read_until(b'\n', &mut line)
        .map_err(|_| NETWORK)?;
    if line.last() != Some(&b'\n') || line.len() as u64 > MAX_REQUEST {
        return Err(NETWORK);
    }
    match serde_json::from_slice::<Response>(&line).map_err(|_| NETWORK)? {
        Response {
            ok: true,
            result: Some(result),
            error: None,
        } => serde_json::from_value(result).map_err(|_| NETWORK),
        _ => Err(NETWORK),
    }
}
