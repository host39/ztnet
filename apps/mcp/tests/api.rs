//! The server against a fake Tailscale API on loopback: the OAuth grant, the reads each tool
//! makes, and the refusal of a client that could write.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use ztnet_mcp::{Api, Bridge, Config};

/// What the fake API saw: `METHOD /path?query` and, for API reads, the bearer token.
type Log = Arc<Mutex<Vec<String>>>;

struct Fake {
    /// The `scope` of the token answer.
    scope: &'static str,
    /// API reads answered with 401 before the first success, to test renewal.
    expired: usize,
}

async fn start(fake: Fake) -> (String, Log) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("address");
    let log: Log = Arc::default();
    let seen = log.clone();
    let state = Arc::new(Mutex::new((fake, 0_usize)));
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let seen = seen.clone();
            let state = state.clone();
            tokio::spawn(async move {
                let mut buffer = Vec::new();
                let mut chunk = [0_u8; 4096];
                let (head, body) = loop {
                    let read = stream.read(&mut chunk).await.expect("read");
                    if read == 0 {
                        return;
                    }
                    buffer.extend_from_slice(&chunk[..read]);
                    let text = String::from_utf8_lossy(&buffer).to_string();
                    if let Some(end) = text.find("\r\n\r\n") {
                        let head = text[..end].to_owned();
                        let length = head
                            .lines()
                            .find_map(|line| {
                                line.to_ascii_lowercase()
                                    .strip_prefix("content-length: ")
                                    .and_then(|value| value.trim().parse::<usize>().ok())
                            })
                            .unwrap_or(0);
                        if text.len() >= end + 4 + length {
                            break (head, text[end + 4..end + 4 + length].to_owned());
                        }
                    }
                };
                let line = head.lines().next().unwrap_or_default().to_owned();
                let mut parts = line.split(' ');
                let method = parts.next().unwrap_or_default().to_owned();
                let target = parts.next().unwrap_or_default().to_owned();
                let bearer = head
                    .lines()
                    .find_map(|line| line.strip_prefix("authorization: Bearer "))
                    .unwrap_or("-")
                    .to_owned();
                let (status, answer) = {
                    let mut state = state.lock().expect("state");
                    if target == "/api/v2/oauth/token" {
                        assert_eq!(method, "POST");
                        assert!(body.contains("grant_type=client_credentials"));
                        assert!(body.contains("client_id=reader"));
                        assert!(body.contains("client_secret=s3cret"));
                        state.1 += 1;
                        let token = format!("token-{}", state.1);
                        seen.lock().expect("log").push(format!("{method} {target}"));
                        (
                            200,
                            json!({ "access_token": token, "token_type": "Bearer", "expires_in": 3600, "scope": state.0.scope }),
                        )
                    } else {
                        seen.lock()
                            .expect("log")
                            .push(format!("{method} {target} {bearer}"));
                        if state.0.expired > 0 {
                            state.0.expired -= 1;
                            (401, json!({ "message": "token expired" }))
                        } else {
                            answer(&target)
                        }
                    }
                };
                let body = answer.to_string();
                let response = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
            });
        }
    });
    (format!("http://{address}"), log)
}

fn answer(target: &str) -> (u16, Value) {
    match target {
        "/api/v2/tailnet/-/devices?fields=all" => (
            200,
            json!({ "devices": [{ "id": "101", "name": "phone", "advertisedRoutes": [] }] }),
        ),
        "/api/v2/device/101/routes" => (
            200,
            json!({ "advertisedRoutes": ["0.0.0.0/0", "::/0"], "enabledRoutes": [] }),
        ),
        "/api/v2/tailnet/-/dns/nameservers" => (200, json!({ "dns": ["1.1.1.1"] })),
        "/api/v2/tailnet/-/dns/searchpaths" => (200, json!({ "searchPaths": [] })),
        "/api/v2/tailnet/-/dns/split-dns" => (200, json!({})),
        "/api/v2/tailnet/-/dns/preferences" => (200, json!({ "magicDNS": true })),
        "/api/v2/tailnet/-/acl" => (403, json!({ "message": "missing scope" })),
        _ => (404, json!({ "message": "not found" })),
    }
}

fn bridge(server: &str) -> Bridge {
    let config = Config::read(|name| match name {
        "ZTNET_MCP_SERVER" => Some(server.to_owned()),
        "ZTNET_MCP_CLIENT_ID" => Some("reader".into()),
        "ZTNET_MCP_CLIENT_SECRET" => Some("s3cret".into()),
        _ => None,
    })
    .expect("config");
    Bridge::new(Api::new(config).expect("api"))
}

async fn call(bridge: &mut Bridge, name: &str, arguments: Value) -> Value {
    let message = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": arguments } });
    bridge.line(&message.to_string()).await.expect("answer")["result"].clone()
}

#[tokio::test]
async fn reads_with_one_token() {
    let (server, log) = start(Fake {
        scope: "devices:core:read devices:routes:read dns:read",
        expired: 0,
    })
    .await;
    let mut bridge = bridge(&server);
    let devices = call(&mut bridge, "list_devices", json!({})).await;
    assert_eq!(devices["isError"], false);
    assert_eq!(devices["structuredContent"]["devices"][0]["name"], "phone");
    let routes = call(
        &mut bridge,
        "get_device_routes",
        json!({ "deviceId": "101" }),
    )
    .await;
    assert_eq!(
        routes["structuredContent"]["advertisedRoutes"],
        json!(["0.0.0.0/0", "::/0"])
    );
    let dns = call(&mut bridge, "get_dns", json!({})).await;
    assert_eq!(dns["structuredContent"]["preferences"]["magicDNS"], true);
    assert_eq!(dns["structuredContent"]["nameservers"]["dns"][0], "1.1.1.1");
    let log = log.lock().expect("log").clone();
    assert_eq!(log[0], "POST /api/v2/oauth/token");
    assert_eq!(
        log.iter().filter(|line| line.contains("oauth")).count(),
        1,
        "one grant for every read: {log:?}"
    );
    assert!(
        log[1..]
            .iter()
            .all(|line| line.starts_with("GET ") && line.ends_with(" token-1")),
        "{log:?}"
    );
}

#[tokio::test]
async fn refuses_a_client_that_can_write() {
    let (server, log) = start(Fake {
        scope: "devices:core:read devices:core",
        expired: 0,
    })
    .await;
    let mut bridge = bridge(&server);
    let result = call(&mut bridge, "list_devices", json!({})).await;
    assert_eq!(result["isError"], true);
    let text = result["content"][0]["text"].as_str().expect("text");
    assert!(text.contains("can change the tailnet"), "{text}");
    assert!(text.contains("devices:core"));
    assert!(!text.contains("s3cret"));
    let log = log.lock().expect("log").clone();
    assert_eq!(log, ["POST /api/v2/oauth/token"], "no read with that token");
}

#[tokio::test]
async fn renews_a_refused_token_once() {
    let (server, log) = start(Fake {
        scope: "all:read",
        expired: 1,
    })
    .await;
    let mut bridge = bridge(&server);
    let result = call(&mut bridge, "list_devices", json!({})).await;
    assert_eq!(result["isError"], false, "{result}");
    let log = log.lock().expect("log").clone();
    assert_eq!(
        log,
        [
            "POST /api/v2/oauth/token",
            "GET /api/v2/tailnet/-/devices?fields=all token-1",
            "POST /api/v2/oauth/token",
            "GET /api/v2/tailnet/-/devices?fields=all token-2",
        ]
    );
}

#[tokio::test]
async fn api_errors_become_tool_errors() {
    let (server, _) = start(Fake {
        scope: "all:read",
        expired: 0,
    })
    .await;
    let mut bridge = bridge(&server);
    let result = call(&mut bridge, "get_policy", json!({})).await;
    assert_eq!(result["isError"], true);
    let text = result["content"][0]["text"].as_str().expect("text");
    assert!(
        text.contains("403") && text.contains("read scope"),
        "{text}"
    );
    let result = call(&mut bridge, "get_device", json!({ "deviceId": "../acl" })).await;
    assert_eq!(result["isError"], true);
}
