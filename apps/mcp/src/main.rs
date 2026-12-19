//! `ztnet-mcp`: see the library docs and `docs/mcp.md`.

use std::io::Write;
use std::process::ExitCode;

use ztnet_mcp::{Api, Bridge, Config, McpError, McpResult};

const USAGE: &str = "\
ztnet-mcp: read-only administration of a ZTNET tailnet for AI clients, over MCP on stdio.

Usage:
  ztnet-mcp          serve MCP on stdin and stdout (what the AI client runs)
  ztnet-mcp help     this text

Settings come from the environment:
  ZTNET_MCP_CLIENT_ID, ZTNET_MCP_CLIENT_SECRET  an OAuth client with read scopes only (required)
  ZTNET_MCP_SERVER   the control server's API (default https://api.tailscale.com)
  ZTNET_MCP_TAILNET  the tailnet to read (default -, the OAuth client's own)
  ZTNET_MCP_SCOPES   read scopes to ask for, space separated (default: every scope the client has)

It refuses to run with a client that can change the tailnet, and only ever reads.";

fn say(text: &str) {
    let mut stderr = std::io::stderr();
    // Nothing better to do if stderr is gone.
    let _ = writeln!(stderr, "{text}");
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_max_level(tracing::Level::WARN)
        .init();
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            say(&error.to_string());
            ExitCode::FAILURE
        }
    }
}

async fn run() -> McpResult<()> {
    match std::env::args().nth(1).as_deref() {
        None | Some("serve") => {}
        Some("help" | "--help" | "-h") => {
            say(USAGE);
            return Ok(());
        }
        Some(other) => {
            return Err(McpError::Config(format!(
                "Unknown command '{other}'.\n\n{USAGE}"
            )));
        }
    }
    let api = Api::new(Config::environment()?)?;
    Bridge::new(api).run().await
}
