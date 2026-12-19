//! `ztnet-mcp`: read-only administration of a tailnet for AI clients (`docs/mcp.md`).
//!
//! It speaks MCP over stdio and reads the control server through the Tailscale API shape
//! (ADR-001, ADR-002): hosted Tailscale today, Headscale's `/api/v2` once Headscale 0.30 is a
//! stable release. It signs in with an OAuth client that may only read, refuses a token that
//! could write, and only ever sends `GET` requests.

pub mod client;
pub mod config;
pub mod error;
pub mod rpc;
pub mod serve;
pub mod tools;

pub use crate::client::Api;
pub use crate::config::Config;
pub use crate::error::{McpError, McpResult};
pub use crate::serve::Bridge;
