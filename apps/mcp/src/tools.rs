//! The tools: names, input schemas and the API reads each one makes. Every tool only reads; the
//! traceability doc defers writes to a separate permission decision.
//!
//! Paths are the Tailscale API's (`api/v2/...`), which hosted Tailscale serves and Headscale
//! serves from 0.30 (ADR-001). Arguments become path segments or query values, never raw path
//! text, so a tool can only reach the reads listed here.

use serde_json::{Map, Value, json};

use crate::error::{McpError, McpResult};

pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: Value,
}

/// One `GET`: the path under `api/v2/` and the query.
#[derive(Debug, PartialEq)]
pub struct Read {
    pub path: Vec<String>,
    pub query: Vec<(&'static str, String)>,
}

/// What a tool reads: one answer as it is, or several under their names.
#[derive(Debug, PartialEq)]
pub enum Plan {
    One(Read),
    Many(Vec<(&'static str, Read)>),
}

/// User types `list_users` takes, as the API names them.
const USER_TYPES: [&str; 3] = ["member", "shared", "all"];
/// User roles `list_users` takes, as the API names them.
const ROLES: [&str; 7] = [
    "owner",
    "admin",
    "it-admin",
    "network-admin",
    "billing-admin",
    "auditor",
    "member",
];
/// The longest device id taken.
const ID_LENGTH: usize = 64;

fn object(properties: Vec<(&str, Value)>, required: &[&str]) -> Value {
    let properties: Map<String, Value> = properties
        .into_iter()
        .map(|(name, schema)| (name.to_owned(), schema))
        .collect();
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    })
}

fn device_only() -> Value {
    object(
        vec![(
            "deviceId",
            json!({ "type": "string", "description": "The device's id (`id` or `nodeId` from list_devices)." }),
        )],
        &["deviceId"],
    )
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "list_devices",
            description: "Every device in the tailnet with all fields: name, owner, addresses, OS and client version, last seen, authorization (approval), tags, key expiry, advertised and enabled routes (an exit node advertises 0.0.0.0/0 and ::/0) and connectivity.",
            schema: object(vec![], &[]),
        },
        Tool {
            name: "get_device",
            description: "One device with all fields.",
            schema: device_only(),
        },
        Tool {
            name: "get_device_routes",
            description: "The subnet and exit routes a device advertises and the ones the tailnet has enabled for it.",
            schema: device_only(),
        },
        Tool {
            name: "list_users",
            description: "The tailnet's users with role, status, device count and last seen.",
            schema: object(
                vec![
                    (
                        "type",
                        json!({ "type": "string", "enum": USER_TYPES, "description": "Only users of this type (default member)." }),
                    ),
                    (
                        "role",
                        json!({ "type": "string", "enum": ROLES, "description": "Only users with this role." }),
                    ),
                ],
                &[],
            ),
        },
        Tool {
            name: "get_policy",
            description: "The tailnet policy file as JSON: groups, tags, access rules (ACLs and grants), auto approvers for routes and exit nodes, SSH rules and tests. It says which devices may reach which, and who may use or offer an exit node.",
            schema: object(vec![], &[]),
        },
        Tool {
            name: "get_dns",
            description: "The tailnet's DNS: global nameservers, search domains, split DNS and whether MagicDNS is on.",
            schema: object(vec![], &[]),
        },
        Tool {
            name: "get_settings",
            description: "The tailnet's settings, including whether new devices and users need approval and how long device keys last.",
            schema: object(vec![], &[]),
        },
    ]
}

fn tailnet(tailnet: &str, rest: &[&str]) -> Vec<String> {
    let mut path = vec!["tailnet".to_owned(), tailnet.to_owned()];
    path.extend(rest.iter().map(|segment| (*segment).to_owned()));
    path
}

fn read(path: Vec<String>) -> Read {
    Read {
        path,
        query: Vec::new(),
    }
}

/// A device id: letters and digits only.
fn device(arguments: &Value) -> McpResult<String> {
    let id = arguments["deviceId"]
        .as_str()
        .map(str::trim)
        .unwrap_or_default();
    let valid = !id.is_empty()
        && id.len() <= ID_LENGTH
        && id.chars().all(|char| char.is_ascii_alphanumeric());
    if valid {
        Ok(id.to_owned())
    } else {
        Err(McpError::Usage(
            "deviceId must be a device id from list_devices.".into(),
        ))
    }
}

/// An optional argument that must be one of `allowed`.
fn choice(arguments: &Value, name: &str, allowed: &[&str]) -> McpResult<Option<String>> {
    match &arguments[name] {
        Value::Null => Ok(None),
        Value::String(value) if allowed.contains(&value.as_str()) => Ok(Some(value.clone())),
        _ => Err(McpError::Usage(format!(
            "{name} must be one of: {}.",
            allowed.join(", ")
        ))),
    }
}

/// The reads of tool `name` with `arguments` on `tailnet_name`; `None` for an unknown tool.
pub fn plan(name: &str, arguments: &Value, tailnet_name: &str) -> McpResult<Option<Plan>> {
    let all = || vec![("fields", "all".to_owned())];
    Ok(Some(match name {
        "list_devices" => Plan::One(Read {
            path: tailnet(tailnet_name, &["devices"]),
            query: all(),
        }),
        "get_device" => Plan::One(Read {
            path: vec!["device".into(), device(arguments)?],
            query: all(),
        }),
        "get_device_routes" => Plan::One(read(vec![
            "device".into(),
            device(arguments)?,
            "routes".into(),
        ])),
        "list_users" => {
            let mut query = Vec::new();
            if let Some(kind) = choice(arguments, "type", &USER_TYPES)? {
                query.push(("type", kind));
            }
            if let Some(role) = choice(arguments, "role", &ROLES)? {
                query.push(("role", role));
            }
            Plan::One(Read {
                path: tailnet(tailnet_name, &["users"]),
                query,
            })
        }
        "get_policy" => Plan::One(read(tailnet(tailnet_name, &["acl"]))),
        "get_dns" => Plan::Many(vec![
            (
                "nameservers",
                read(tailnet(tailnet_name, &["dns", "nameservers"])),
            ),
            (
                "searchPaths",
                read(tailnet(tailnet_name, &["dns", "searchpaths"])),
            ),
            (
                "splitDns",
                read(tailnet(tailnet_name, &["dns", "split-dns"])),
            ),
            (
                "preferences",
                read(tailnet(tailnet_name, &["dns", "preferences"])),
            ),
        ]),
        "get_settings" => Plan::One(read(tailnet(tailnet_name, &["settings"]))),
        _ => return Ok(None),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_has_a_plan() {
        let arguments = json!({ "deviceId": "12345" });
        for tool in tools() {
            assert!(
                plan(tool.name, &arguments, "-").expect("plan").is_some(),
                "{}",
                tool.name
            );
        }
        assert!(
            plan("delete_device", &arguments, "-")
                .expect("plan")
                .is_none()
        );
    }

    #[test]
    fn device_ids_are_plain_segments() {
        let Some(Plan::One(read)) = plan(
            "get_device_routes",
            &json!({ "deviceId": "nAbC123CNTRL" }),
            "-",
        )
        .expect("plan") else {
            panic!("one read");
        };
        assert_eq!(read.path, ["device", "nAbC123CNTRL", "routes"]);
        for bad in [
            json!({}),
            json!({ "deviceId": "../acl" }),
            json!({ "deviceId": 7 }),
        ] {
            assert!(plan("get_device", &bad, "-").is_err());
        }
    }

    #[test]
    fn user_filters_take_only_known_values() {
        let Some(Plan::One(read)) =
            plan("list_users", &json!({ "role": "admin" }), "example.com").expect("plan")
        else {
            panic!("one read");
        };
        assert_eq!(read.path, ["tailnet", "example.com", "users"]);
        assert_eq!(read.query, [("role", "admin".to_owned())]);
        assert!(plan("list_users", &json!({ "role": "root" }), "-").is_err());
    }
}
