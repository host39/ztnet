//! The control server's API over HTTPS with hyper and rustls (aws-lc-rs with the hybrid
//! post-quantum key exchange X25519MLKEM768 first, Mozilla's root certificates).
//!
//! It signs in with the OAuth client credentials grant (`POST /api/v2/oauth/token`), keeps the
//! short-lived access token in memory until shortly before it expires, and refuses a token whose
//! scopes could change the tailnet. Every API request is a `GET`. Errors never carry the secret or
//! a token.

use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderValue, USER_AGENT};
use hyper::{Method, Request, Uri};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use rustls::{ClientConfig, RootCertStore};
use serde_json::Value;
use url::Url;
use url::form_urlencoded::Serializer;
use zeroize::Zeroizing;

use crate::config::{Config, read_only};
use crate::error::{McpError, McpResult};

pub const AGENT: &str = concat!("ztnet-mcp/", env!("CARGO_PKG_VERSION"));

/// Longest wait for a connection.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// Longest wait for a whole answer.
const TIMEOUT: Duration = Duration::from_secs(60);
/// The largest answer read; a full device list of a large home lab stays far below it.
const LIMIT: usize = 8 * 1024 * 1024;
/// A token is renewed this long before it expires.
const MARGIN: Duration = Duration::from_secs(60);
/// Lifetime assumed when the token answer names none (Tailscale's tokens last an hour).
const LIFETIME: u64 = 3600;

/// An answer: the status and the JSON body (`Null` when empty or not JSON).
struct Answer {
    status: u16,
    body: Value,
}

impl Answer {
    fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The Tailscale API's error body (`{ "message": ... }`) as an [`McpError`].
    fn error(&self) -> McpError {
        let message = self.body["message"]
            .as_str()
            .or_else(|| self.body["error_description"].as_str())
            .or_else(|| self.body["error"].as_str())
            .unwrap_or("no details");
        let hint = if self.status == 403 {
            " The OAuth client may lack the read scope this tool needs (docs/mcp.md)."
        } else {
            ""
        };
        McpError::Server {
            status: self.status,
            message: format!("{message}{hint}"),
        }
    }
}

struct Token {
    value: Zeroizing<String>,
    until: Instant,
}

pub struct Api {
    config: Config,
    client: Client<HttpsConnector<HttpConnector>, Full<Bytes>>,
    token: Option<Token>,
}

impl Api {
    pub fn new(config: Config) -> McpResult<Self> {
        let mut roots = RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let mut http = HttpConnector::new();
        http.enforce_http(false);
        http.set_connect_timeout(Some(CONNECT_TIMEOUT));
        let https = HttpsConnectorBuilder::new()
            .with_tls_config(tls(roots)?)
            .https_or_http()
            .enable_http1()
            .wrap_connector(http);
        Ok(Self {
            config,
            client: Client::builder(TokioExecutor::new()).build(https),
            token: None,
        })
    }

    pub fn tailnet(&self) -> &str {
        &self.config.tailnet
    }

    /// `GET`s the API path made of `segments` under `api/v2/` with `query`. A refused token is
    /// renewed once.
    pub async fn get(&mut self, segments: &[&str], query: &[(&str, &str)]) -> McpResult<Value> {
        let mut url = self.url(&["api", "v2"])?;
        url.path_segments_mut()
            .map_err(|()| McpError::Internal("the server address cannot take a path".into()))?
            .pop_if_empty()
            .extend(segments);
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        for attempt in 0..2 {
            let token = self.token().await?;
            let answer = self
                .send(Method::GET, &url, Some(token.as_str()), None)
                .await?;
            if answer.status == 401 && attempt == 0 {
                self.token = None;
                continue;
            }
            if answer.status == 401 {
                return Err(McpError::Unauthorized(401));
            }
            if !answer.ok() {
                return Err(answer.error());
            }
            return Ok(answer.body);
        }
        Err(McpError::Unauthorized(401))
    }

    /// A valid access token, from memory or a new client credentials grant.
    async fn token(&mut self) -> McpResult<Zeroizing<String>> {
        if let Some(token) = &self.token
            && Instant::now() + MARGIN < token.until
        {
            return Ok(token.value.clone());
        }
        let mut form = Serializer::new(String::new());
        form.append_pair("grant_type", "client_credentials")
            .append_pair("client_id", &self.config.client_id)
            .append_pair("client_secret", &self.config.client_secret);
        if !self.config.scopes.is_empty() {
            form.append_pair("scope", &self.config.scopes.join(" "));
        }
        let form = Zeroizing::new(form.finish());
        let url = self.url(&["api", "v2", "oauth", "token"])?;
        let answer = self
            .send(Method::POST, &url, None, Some(form.as_str()))
            .await?;
        if matches!(answer.status, 400 | 401 | 403) {
            return Err(McpError::Unauthorized(answer.status));
        }
        if !answer.ok() {
            return Err(answer.error());
        }
        let value = answer.body["access_token"]
            .as_str()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| McpError::Refused("the token answer has no access token".into()))?;
        let value = Zeroizing::new(value.to_owned());
        check(answer.body["scope"].as_str())?;
        let lifetime = answer.body["expires_in"].as_u64().unwrap_or(LIFETIME);
        let token = Token {
            value: value.clone(),
            until: Instant::now() + Duration::from_secs(lifetime),
        };
        self.token = Some(token);
        Ok(value)
    }

    fn url(&self, segments: &[&str]) -> McpResult<Url> {
        let mut url = self.config.server.clone();
        url.path_segments_mut()
            .map_err(|()| McpError::Internal("the server address cannot take a path".into()))?
            .pop_if_empty()
            .extend(segments);
        Ok(url)
    }

    async fn send(
        &self,
        method: Method,
        url: &Url,
        token: Option<&str>,
        form: Option<&str>,
    ) -> McpResult<Answer> {
        let uri: Uri = url
            .as_str()
            .parse()
            .map_err(|_| McpError::Config("The server address is not a valid URL.".into()))?;
        let mut request = Request::builder()
            .method(method)
            .uri(uri)
            .header(USER_AGENT, AGENT)
            .header(ACCEPT, "application/json");
        if form.is_some() {
            request = request.header(CONTENT_TYPE, "application/x-www-form-urlencoded");
        }
        if let Some(token) = token {
            let mut value = HeaderValue::from_str(&format!("Bearer {token}"))
                .map_err(|_| McpError::Refused("the access token is not a header value".into()))?;
            value.set_sensitive(true);
            request = request.header(AUTHORIZATION, value);
        }
        let body = Bytes::from(form.unwrap_or_default().to_owned());
        let request = request
            .body(Full::new(body))
            .map_err(|error| McpError::Internal(error.to_string()))?;
        let exchange = async {
            let response = self
                .client
                .request(request)
                .await
                .map_err(|error| McpError::Network(error.to_string()))?;
            let status = response.status().as_u16();
            let bytes = Limited::new(response.into_body(), LIMIT)
                .collect()
                .await
                .map_err(|error| McpError::Network(error.to_string()))?
                .to_bytes();
            let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            Ok(Answer { status, body })
        };
        tokio::time::timeout(TIMEOUT, exchange)
            .await
            .map_err(|_| McpError::Network("no answer in time".into()))?
    }
}

/// Refuses a token whose granted scopes (`scope` in the token answer) include one that can
/// change the tailnet. A server that names no scopes passes: the server still sends only `GET`.
pub fn check(scope: Option<&str>) -> McpResult<()> {
    let Some(scope) = scope else {
        return Ok(());
    };
    let writable: Vec<&str> = scope
        .split_whitespace()
        .filter(|scope| !read_only(scope))
        .collect();
    if writable.is_empty() {
        Ok(())
    } else {
        Err(McpError::Writable(writable.join(" ")))
    }
}

/// A client configuration on aws-lc-rs that trusts `roots`. With rustls's `prefer-post-quantum`
/// feature the provider lists the hybrid group `X25519MLKEM768` first and falls back to `X25519`.
fn tls(roots: RootCertStore) -> McpResult<ClientConfig> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    Ok(ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|error| McpError::Internal(error.to_string()))?
        .with_root_certificates(roots)
        .with_no_client_auth())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_hybrid_post_quantum_key_exchange() {
        let tls = tls(RootCertStore::empty()).expect("configuration");
        let groups: Vec<rustls::NamedGroup> = tls
            .crypto_provider()
            .kx_groups
            .iter()
            .map(|group| group.name())
            .collect();
        assert_eq!(groups.first(), Some(&rustls::NamedGroup::X25519MLKEM768));
        assert!(groups.contains(&rustls::NamedGroup::X25519));
    }

    #[test]
    fn refuses_scopes_that_write() {
        assert!(check(None).is_ok());
        assert!(check(Some("")).is_ok());
        assert!(check(Some("all:read")).is_ok());
        assert!(check(Some("devices:core:read dns:read")).is_ok());
        let Err(McpError::Writable(scopes)) = check(Some("devices:core:read dns all")) else {
            panic!("refused");
        };
        assert_eq!(scopes, "dns all");
    }
}
