//! The settings, read from the environment so MCP hosts that start stdio servers with
//! environment variables only (Copilot, Claude Code, Claude Desktop) can run it.

use url::{Host, Url};
use zeroize::Zeroizing;

use crate::error::{McpError, McpResult};

/// Hosted Tailscale's API.
pub const TAILSCALE: &str = "https://api.tailscale.com";

/// The OAuth client's own tailnet.
pub const OWN_TAILNET: &str = "-";

pub struct Config {
    /// The control server's API (`https://api.tailscale.com`).
    pub server: Url,
    /// The tailnet to read; `-` is the OAuth client's own.
    pub tailnet: String,
    pub client_id: String,
    pub client_secret: Zeroizing<String>,
    /// Scopes to ask for; empty asks for every scope the client has.
    pub scopes: Vec<String>,
}

impl Config {
    /// Reads `ZTNET_MCP_*` from the process environment.
    pub fn environment() -> McpResult<Self> {
        Self::read(|name| std::env::var(name).ok())
    }

    /// Reads the settings through `variable`.
    pub fn read(variable: impl Fn(&str) -> Option<String>) -> McpResult<Self> {
        let value = |name: &str| variable(name).filter(|value| !value.trim().is_empty());
        let required = |name: &str| {
            value(name).ok_or_else(|| {
                McpError::Config(format!(
                    "{name} is not set. Create an OAuth client with read scopes only and set ZTNET_MCP_CLIENT_ID and ZTNET_MCP_CLIENT_SECRET."
                ))
            })
        };
        let server = parse(&value("ZTNET_MCP_SERVER").unwrap_or_else(|| TAILSCALE.to_owned()))?;
        let tailnet = value("ZTNET_MCP_TAILNET").unwrap_or_else(|| OWN_TAILNET.to_owned());
        let client_id = required("ZTNET_MCP_CLIENT_ID")?.trim().to_owned();
        let client_secret = Zeroizing::new(required("ZTNET_MCP_CLIENT_SECRET")?.trim().to_owned());
        let scopes: Vec<String> = value("ZTNET_MCP_SCOPES")
            .unwrap_or_default()
            .split([' ', ','])
            .filter(|scope| !scope.is_empty())
            .map(str::to_owned)
            .collect();
        if let Some(scope) = scopes.iter().find(|scope| !read_only(scope)) {
            return Err(McpError::Config(format!(
                "ZTNET_MCP_SCOPES may only list read scopes; '{scope}' is not one."
            )));
        }
        Ok(Self {
            server,
            tailnet: tailnet.trim().to_owned(),
            client_id,
            client_secret,
            scopes,
        })
    }
}

/// Whether a scope only reads: Tailscale's read scopes end in `:read` (`all:read`,
/// `devices:core:read`).
pub fn read_only(scope: &str) -> bool {
    scope.ends_with(":read")
}

/// Reads a server address: `https`, or `http` for `localhost` and loopback addresses only, so
/// the client secret never crosses a network in the clear.
pub fn parse(base: &str) -> McpResult<Url> {
    let mut url = Url::parse(base.trim())
        .map_err(|_| McpError::Config(format!("'{base}' is not a server address.")))?;
    let loopback = match url.host() {
        Some(Host::Domain(name)) => name == "localhost",
        Some(Host::Ipv4(address)) => address.is_loopback(),
        Some(Host::Ipv6(address)) => address.is_loopback(),
        None => false,
    };
    match url.scheme() {
        "https" => {}
        "http" if loopback => {}
        _ => {
            return Err(McpError::Config(
                "ZTNET_MCP_SERVER must start with https:// (http:// only for localhost).".into(),
            ));
        }
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(McpError::Config(
            "ZTNET_MCP_SERVER must not hold a user name or password.".into(),
        ));
    }
    url.set_query(None);
    url.set_fragment(None);
    if !url.path().ends_with('/') {
        let path = format!("{}/", url.path());
        url.set_path(&path);
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(pairs: &[(&str, &str)]) -> McpResult<Config> {
        let pairs: Vec<(String, String)> = pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        Config::read(|name| {
            pairs
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
        })
    }

    #[test]
    fn defaults_to_hosted_tailscale_and_the_own_tailnet() {
        let config = config(&[
            ("ZTNET_MCP_CLIENT_ID", "id"),
            ("ZTNET_MCP_CLIENT_SECRET", "secret"),
        ])
        .expect("config");
        assert_eq!(config.server.as_str(), "https://api.tailscale.com/");
        assert_eq!(config.tailnet, "-");
        assert!(config.scopes.is_empty());
    }

    #[test]
    fn needs_the_client_credentials() {
        assert!(config(&[("ZTNET_MCP_CLIENT_ID", "id")]).is_err());
        assert!(config(&[("ZTNET_MCP_CLIENT_SECRET", "secret")]).is_err());
        assert!(
            config(&[
                ("ZTNET_MCP_CLIENT_ID", " "),
                ("ZTNET_MCP_CLIENT_SECRET", "secret")
            ])
            .is_err()
        );
    }

    #[test]
    fn asks_only_for_read_scopes() {
        let base = [
            ("ZTNET_MCP_CLIENT_ID", "id"),
            ("ZTNET_MCP_CLIENT_SECRET", "secret"),
        ];
        let read = config(&[
            base[0],
            base[1],
            ("ZTNET_MCP_SCOPES", "devices:core:read, dns:read"),
        ])
        .expect("config");
        assert_eq!(read.scopes, ["devices:core:read", "dns:read"]);
        assert!(config(&[base[0], base[1], ("ZTNET_MCP_SCOPES", "all")]).is_err());
        assert!(config(&[base[0], base[1], ("ZTNET_MCP_SCOPES", "devices:core")]).is_err());
    }

    #[test]
    fn addresses_need_https_off_loopback() {
        assert!(parse("https://headscale.example.com").is_ok());
        assert!(parse("http://localhost:8080").is_ok());
        assert!(parse("http://127.0.0.1:8080").is_ok());
        assert!(parse("http://[::1]:8080").is_ok());
        assert!(parse("http://headscale.example.com").is_err());
        assert!(parse("http://192.168.1.10:8080").is_err());
        assert!(parse("ftp://example.com").is_err());
        assert!(parse(&format!("https://{}@example.com", "me:secret")).is_err());
        assert_eq!(
            parse("https://example.com/headscale")
                .expect("url")
                .join("api/v2/oauth/token")
                .expect("join")
                .as_str(),
            "https://example.com/headscale/api/v2/oauth/token"
        );
    }
}
