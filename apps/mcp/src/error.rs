//! What can go wrong, in words a person (or the model reading a tool result) can act on.
//! No variant ever carries the client secret or a token.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum McpError {
    /// The environment is missing or holds a bad setting.
    #[error("{0}")]
    Config(String),
    /// A tool argument the API would refuse anyway.
    #[error("{0}")]
    Usage(String),
    /// The control server granted a scope that can change the tailnet.
    #[error(
        "The OAuth client can change the tailnet (scopes: {0}). ZTNET's MCP server only runs with a client that has read scopes alone; create one with read scopes and use it instead."
    )]
    Writable(String),
    /// The control server refused the OAuth client.
    #[error(
        "The control server refused the OAuth client ({0}). Check ZTNET_MCP_CLIENT_ID and ZTNET_MCP_CLIENT_SECRET."
    )]
    Unauthorized(u16),
    /// The API answered with an error.
    #[error("The control server answered {status}: {message}")]
    Server { status: u16, message: String },
    /// The API sent an answer that cannot be used.
    #[error("The control server sent an answer that cannot be used: {0}")]
    Refused(String),
    /// The network or TLS failed.
    #[error("Could not reach the control server: {0}")]
    Network(String),
    /// Anything else.
    #[error("{0}")]
    Internal(String),
}

pub type McpResult<T> = Result<T, McpError>;
