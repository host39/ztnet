use super::*;

use std::os::unix::net::UnixStream;

// Responses from atb00ker/palladium#156, spec/firewall/local-api-v2.json at 906858f049be.
fn fixture(name: &str) -> Value {
    let mut examples: Value = serde_json::from_str(include_str!("reads.json")).unwrap();
    examples[name].take()
}

fn run(op: &str, replies: Vec<Value>) -> Result<Value, Value> {
    exchange(json!({"version": 2, "op": op}), replies)
}

fn exchange(query: Value, replies: Vec<Value>) -> Result<Value, Value> {
    let frames = replies
        .into_iter()
        .enumerate()
        .map(|(index, reply)| {
            if index == 1 {
                (query.clone(), reply)
            } else {
                discovery(reply)
            }
        })
        .collect();
    conversation(&Client::default(), query, frames)
}

fn conversation(
    client: &Client,
    query: Value,
    frames: Vec<(Value, Value)>,
) -> Result<Value, Value> {
    frames_on_wire(frames, |connect| client.read(query, connect))
}

fn frames_on_wire<T>(
    frames: Vec<(Value, Value)>,
    run: impl FnOnce(&mut dyn FnMut() -> io::Result<UnixStream>) -> T,
) -> T {
    let mut replies = frames.into_iter();
    let mut servers = Vec::new();
    let result = run(&mut || {
        let (expected, reply) = replies.next().expect("unexpected request");
        let (client, mut server) = UnixStream::pair()?;
        writeln!(server, "{reply}")?;
        servers.push((expected, server));
        Ok(client)
    });
    assert_eq!(replies.len(), 0);
    for (expected, mut server) in servers {
        let mut request = String::new();
        server.read_to_string(&mut request).unwrap();
        assert!(request.ends_with('\n'));
        assert_eq!(serde_json::from_str::<Value>(&request).unwrap(), expected);
    }
    result
}

#[test]
fn reads_shared_examples() {
    for (op, name) in [
        ("workloads", "container_inventory"),
        ("rules", "authorized_policy_read"),
        ("status", "status"),
        ("status", "status_during_remote_trial"),
    ] {
        let mut access = fixture("capabilities");
        let reply = fixture(name);
        access["result"]["revisions"]["status_revision"] =
            reply["result"]["status_revision"].clone();
        let result = run(op, vec![access.clone(), reply.clone(), access]).unwrap();
        let mut expected = reply["result"].clone();
        if op == "workloads" {
            expected["workloads"][1]
                .as_object_mut()
                .unwrap()
                .remove("incarnation");
        }
        assert_eq!(result, expected);
    }
}

#[test]
fn redacts_viewer_results() {
    let mut access = fixture("capabilities");
    access["result"]["permissions"] = json!(["status.read", "policy.read"]);
    for (op, original, reduced) in [
        (
            "rules",
            "authorized_policy_read",
            "rule_without_destination_grant",
        ),
        ("status", "status", "status_without_activity_grant"),
    ] {
        let result = run(op, vec![access.clone(), fixture(original), access.clone()]).unwrap();
        assert_eq!(result, fixture(reduced)["result"]);
    }
}

#[test]
fn checks_separate_grants() {
    let access = fixture("check_activity_versions_without_policy_or_status_grants");
    assert_eq!(
        run("capabilities", vec![access.clone()]).unwrap(),
        access["result"]
    );
    for op in ["status", "workloads", "rules"] {
        assert_eq!(
            run(op, vec![access.clone()]).unwrap_err()["code"],
            "permission_denied"
        );
    }
}

#[test]
fn drops_changed_reads() {
    let access = fixture("capabilities");
    for pointer in [
        "/device",
        "/grant_generation",
        "/permissions/0",
        "/cache/generation",
        "/revisions/rules_revision",
        "/revisions/status_revision",
    ] {
        let mut changed = access.clone();
        *changed["result"].pointer_mut(pointer).unwrap() = json!("changed");
        let error = run(
            "rules",
            vec![access.clone(), fixture("authorized_policy_read"), changed],
        )
        .unwrap_err();
        assert_eq!(error["code"], "stale_read");
    }
}

#[test]
fn never_falls_back() {
    let denied = fixture("deny_viewer_activity");
    assert_eq!(
        run("status", vec![fixture("capabilities"), denied.clone()]).unwrap_err(),
        denied["error"]
    );
    let legacy = json!({"ok":false, "error":"unreadable request"});
    assert_eq!(
        run("rules", vec![legacy]).unwrap_err()["code"],
        "invalid_response"
    );
    let offline = Client::default().read(json!({"op":"rules","version":2}), || {
        Err::<UnixStream, _>(io::ErrorKind::ConnectionRefused.into())
    });
    assert_eq!(offline.unwrap_err()["code"], "unavailable");
}

#[test]
fn rejects_other_requests() {
    for request in [
        json!({"version": 2, "op": "open_session"}),
        json!({"version": 2, "op": "close_session", "session": "local-admin"}),
        json!({"version": 2, "op": "apply"}),
        json!({"version": 2, "op": "confirm"}),
        json!({"version": 2, "op": "rules", "actor": "admin"}),
        json!({"version": 2, "op": "status", "session": "local-admin"}),
        json!({"version": 3, "op": "status"}),
    ] {
        let error = Client::default()
            .read::<UnixStream>(request, || panic!("unexpected connection"))
            .unwrap_err();
        assert_eq!(error["code"], "invalid_request");
    }
}

#[test]
fn rejects_invalid_frames() {
    let mut full = br#"{"ok":true,"result":true}"#.to_vec();
    let mut truncated = full.clone();
    full.resize(usize::try_from(MAX_LINE_BYTES).unwrap() - 1, b' ');
    full.push(b'\n');
    assert!(receive::<bool>(&full[..]).unwrap());
    full.insert(0, b' ');
    assert_eq!(
        receive::<bool>(&full[..]).unwrap_err()["code"],
        "invalid_response"
    );
    assert_eq!(
        receive::<bool>(&truncated[..]).unwrap_err()["code"],
        "invalid_response"
    );
    truncated.push(b'\n');
    assert!(receive::<bool>(&truncated[..]).unwrap());
    let both = b"{\"ok\":true,\"result\":true,\"error\":{\"code\":\"bad\",\"message\":\"bad\"}}\n";
    assert_eq!(
        receive::<bool>(&both[..]).unwrap_err()["code"],
        "invalid_response"
    );
}

#[test]
fn reads_mixed_inventory() {
    let access = fixture("capabilities");
    let mut reply = fixture("container_inventory");
    let workloads = reply["result"]["workloads"].as_array_mut().unwrap();
    workloads[1].as_object_mut().unwrap().remove("incarnation");
    workloads.push(json!({
        "target": fixture("authorized_policy_read")["result"]["rules"][0]["target"],
        "display_name": "Browser",
        "coverage": "active"
    }));
    let result = run(
        "workloads",
        vec![access.clone(), reply.clone(), access.clone()],
    )
    .unwrap();
    assert_eq!(result, reply["result"]);

    for field in ["target", "runtime", "owner_uid", "incarnation", "coverage"] {
        let mut malformed = reply.clone();
        malformed["result"]["workloads"][0]
            .as_object_mut()
            .unwrap()
            .remove(field);
        let error = run("workloads", vec![access.clone(), malformed]).unwrap_err();
        assert_eq!(error["code"], "invalid_response");
    }
    reply["result"]["workloads"][2]["target"]["id"] = json!("");
    let error = run("workloads", vec![access, reply]).unwrap_err();
    assert_eq!(error["code"], "invalid_response");
}

// Merged Palladium 906858f049be, api::inventory::View and State::api_rules.
fn container_access() -> Value {
    let mut access = application_access();
    let data = &mut access["result"];
    data["permissions"] = json!(["status.read", "policy.read"]);
    data["operations"] = json!(["capabilities", "rules", "workloads", "status"]);
    data["workload_kinds"] = json!(["application", "container"]);
    data["revisions"]["inventory_revision"] = json!("watcher:report");
    access
}

fn container_read(op: &str) -> Value {
    let mut result = json!({"rules_revision":"rules-3","status_revision":"status-7","inventory_revision":"watcher:report"});
    result[op] = if op == "workloads" {
        json!([{
            "target":{"kind":"container","id":"c1"},"display_name":"worker","runtime":"docker",
            "instance":"docker-main","owner_uid":0,"incarnation":"watcher:container",
            "coverage":"unsupported","reason":"first_packet_unverified"
        }])
    } else {
        json!([{"target":{"kind":"container","id":"c1"},"saved_mode":null,"effective_mode":null,
            "coverage":"unsupported","pending":true}])
    };
    json!({"ok":true,"result":result})
}

#[test]
fn checks_inventory_marker() {
    let access = container_access();
    for op in ["workloads", "rules"] {
        let reply = container_read(op);
        let result = run(op, vec![access.clone(), reply.clone(), access.clone()]).unwrap();
        assert_eq!(result, reply["result"]);
        for marker in [Value::Null, json!("another:report")] {
            let mut changed = access.clone();
            changed["result"]["revisions"]["inventory_revision"] = marker;
            for frames in [
                vec![changed.clone(), reply.clone(), access.clone()],
                vec![access.clone(), reply.clone(), changed],
            ] {
                assert_eq!(run(op, frames).unwrap_err()["code"], "stale_read");
            }
        }
        let mut stale = reply;
        stale["result"]["inventory_revision"] = json!("stale");
        assert_eq!(
            run(op, vec![access.clone(), stale, access.clone()]).unwrap_err()["code"],
            "stale_read"
        );
    }
    let status = run(
        "status",
        vec![
            access.clone(),
            fixture("status_without_activity_grant"),
            access.clone(),
        ],
    )
    .unwrap();
    assert!(status.get("inventory_revision").is_none());
    let mut restricted = access;
    restricted["result"]["permissions"] = json!(["status.read"]);
    let projected = run("capabilities", vec![restricted]).unwrap();
    assert!(projected["revisions"].get("inventory_revision").is_none());
    assert!(projected.get("workload_kinds").is_none());
}

#[test]
fn keeps_same_named_containers_separate() {
    let access = container_access();
    let mut reply = container_read("workloads");
    let source = reply["result"]["workloads"].as_array_mut().unwrap();
    let mut rootless = source[0].clone();
    rootless["target"]["id"] = json!("c2");
    rootless["runtime"] = json!("podman");
    rootless["instance"] = json!("podman-user");
    rootless["owner_uid"] = json!(1000);
    rootless["incarnation"] = json!("watcher:rootless");
    source.push(rootless);
    let result = run("workloads", vec![access.clone(), reply.clone(), access]).unwrap();
    assert_eq!(result, reply["result"]);
}

#[test]
fn rejects_missing_snapshot() {
    let mut access = container_access();
    access["result"]["workload_kinds"] = json!(["application"]);
    access["result"]["revisions"]
        .as_object_mut()
        .unwrap()
        .remove("inventory_revision");
    for op in ["rules", "workloads"] {
        let mut reply = container_read(op);
        reply["result"]["inventory_revision"] = Value::Null;
        let error = run(op, vec![access.clone(), reply, access.clone()]).unwrap_err();
        assert_eq!(error["code"], "stale_read");
    }
}

#[test]
fn checks_trial_inventory() {
    let mut access = container_access();
    let mut reply = fixture("status_during_remote_trial");
    reply["result"]["pending"]["confirmable"] = json!(true);
    access["result"]["revisions"]["status_revision"] = reply["result"]["status_revision"].clone();
    let status = run(
        "status",
        vec![access.clone(), reply.clone(), access.clone()],
    )
    .unwrap();
    assert_eq!(status, reply["result"]);
    for marker in [Value::Null, json!("another:report")] {
        let mut changed = access.clone();
        changed["result"]["revisions"]["inventory_revision"] = marker;
        for frames in [
            vec![access.clone(), reply.clone(), changed.clone()],
            vec![changed.clone(), reply.clone(), access.clone()],
        ] {
            assert_eq!(run("status", frames).unwrap_err()["code"], "stale_read");
        }
        let mut scoped = access.clone();
        scoped["result"]["permissions"] = json!(["status.read"]);
        changed["result"]["permissions"] = json!(["status.read"]);
        let status = run("status", vec![scoped, reply.clone(), changed]).unwrap();
        assert!(status.get("inventory_revision").is_none());
        assert_eq!(status["pending"], reply["result"]["pending"]);
    }
}

#[test]
fn rejects_false_coverage() {
    for (op, field, value) in [
        ("workloads", "instance", Value::Null),
        ("workloads", "reason", Value::Null),
        ("workloads", "coverage", json!("offline")),
        ("workloads", "coverage", json!("active")),
        ("rules", "coverage", json!("active")),
        ("rules", "effective_mode", json!("allow")),
    ] {
        let mut reply = container_read(op);
        reply["result"][op][0][field] = value;
        assert_eq!(
            run(op, vec![container_access(), reply]).unwrap_err()["code"],
            "invalid_response"
        );
    }
}

#[test]
fn reads_offline_policy() {
    // When the watcher is down, saved rules remain visible without live bindings.
    let access = application_access();
    let mut reply = container_read("rules");
    reply["result"]["inventory_revision"] = Value::Null;
    let rule = &mut reply["result"]["rules"][0];
    rule["coverage"] = json!("offline");
    rule["saved_mode"] = json!("allow");
    rule["pending"] = json!(false);
    let result = run("rules", vec![access.clone(), reply.clone(), access]).unwrap();
    assert_eq!(result["rules"], reply["result"]["rules"]);
    assert!(result.get("inventory_revision").is_none());
}

// Palladium #152 at 42e5af846b20 lists saved applications without a coverage claim.
#[test]
fn reads_app_inventory() {
    let mut access = application_access();
    access["result"]["operations"]
        .as_array_mut()
        .unwrap()
        .push(json!("workloads"));
    let reply = json!({"ok":true,"result":{
        "rules_revision":"rules-3","status_revision":"status-7",
        "workloads":[{"target":{"kind":"application","id":"example-browser"},"display_name":"example-browser"}]
    }});
    let result = run("workloads", vec![access.clone(), reply.clone(), access]).unwrap();
    assert_eq!(result, reply["result"]);
}

#[test]
fn reads_trial_rules() {
    let mut access = application_access();
    let mut reply = json!({"ok":true,"result":{
        "rules_revision":"rules-3","status_revision":"status-7",
        "rules":[
            {"target":{"kind":"application","id":"old"},"saved_mode":"limit","effective_mode":null,
             "coverage":"inactive","pending":true,"sites":["old.example"]},
            {"target":{"kind":"application","id":"edited"},"saved_mode":"limit","effective_mode":"except",
             "coverage":"active","pending":true,"sites":["saved.example"],"effective_sites":["trial.example"]},
            {"target":{"kind":"application","id":"new"},"saved_mode":null,"effective_mode":"limit",
             "coverage":"active","pending":true,"effective_sites":["new.example"]},
            {"target":{"kind":"application","id":"inactive"},"saved_mode":null,"effective_mode":null,
             "coverage":"inactive","pending":true}
        ]
    }});
    let full = run("rules", vec![access.clone(), reply.clone(), access.clone()]).unwrap();
    assert_eq!(full, reply["result"]);
    access["result"]["permissions"] = json!(["status.read", "policy.read"]);
    let reduced = run("rules", vec![access.clone(), reply.clone(), access.clone()]).unwrap();
    for rule in reply["result"]["rules"].as_array_mut().unwrap() {
        let fields = rule.as_object_mut().unwrap();
        fields.remove("sites");
        fields.remove("effective_sites");
    }
    assert_eq!(reduced, reply["result"]);
    for field in ["saved_mode", "effective_mode", "pending"] {
        let mut malformed = reply.clone();
        malformed["result"]["rules"][2]
            .as_object_mut()
            .unwrap()
            .remove(field);
        let error = run("rules", vec![access.clone(), malformed]).unwrap_err();
        assert_eq!(error["code"], "invalid_response");
    }
}

#[test]
fn preserves_trial_status() {
    let mut access = application_access();
    let mut reply = fixture("status_during_remote_trial");
    access["result"]["revisions"]["status_revision"] = reply["result"]["status_revision"].clone();
    reply["result"]["pending"]["confirmable"] = json!(false);
    let status = run("status", vec![access.clone(), reply.clone(), access]).unwrap();
    assert_eq!(status, reply["result"]);
}

#[test]
fn rejects_stale_metadata() {
    let access = fixture("capabilities");
    let mut changed = access.clone();
    changed["result"]["revisions"]["activity_generation"] = json!("activity-2");
    let error = run("status", vec![access, fixture("status"), changed]).unwrap_err();
    assert_eq!(error["code"], "stale_read");
}

// Wire fixtures from atb00ker/palladium#152, 42e5af846b20.
fn activity(name: &str) -> (Value, Value) {
    let mut examples: Value = serde_json::from_str(include_str!("activity.json")).unwrap();
    let example = &mut examples[name];
    (example["request"].take(), example["response"].take())
}

fn public(mut wire: Value) -> Value {
    wire.as_object_mut().unwrap().remove("session");
    wire
}

fn discovery(reply: Value) -> (Value, Value) {
    (json!({"version":2,"op":"capabilities"}), reply)
}

fn opening() -> (Value, Value) {
    (
        json!({"version":2,"op":"open_session"}),
        json!({"ok":true,"result":{"session":"traffic-session-1"}}),
    )
}

fn closing() -> (Value, Value) {
    (
        json!({"version":2,"op":"close_session","session":"traffic-session-1"}),
        json!({"ok":true,"result":{"closed":true}}),
    )
}

fn activity_access() -> Value {
    fixture("check_activity_versions_without_policy_or_status_grants")
}

fn linux_access() -> Value {
    let mut access = activity_access();
    access["result"]["operations"] =
        json!(["capabilities", "open_session", "close_session", "activity"]);
    access["result"]["revisions"]
        .as_object_mut()
        .unwrap()
        .remove("activity_sequence");
    access
}

fn first(client: &Client, access: &Value, mut wire: (Value, Value)) -> Value {
    wire.1["result"]["changes_cursor"] = Value::Null;
    let query = public(wire.0.clone());
    let expected = wire.1["result"].clone();
    let result = conversation(
        client,
        query,
        vec![
            discovery(access.clone()),
            opening(),
            wire,
            discovery(access.clone()),
        ],
    )
    .unwrap();
    assert_eq!(result, expected);
    result
}

#[test]
fn reads_linux_pages() {
    let client = Client::default();
    let access = linux_access();
    let first_page = first(&client, &access, activity("historical_activity"));
    assert!(first_page["changes_cursor"].is_null());
    let (wire, mut reply) = activity("older_page");
    reply["result"]["changes_cursor"] = Value::Null;
    let query = public(wire.clone());
    let result = conversation(
        &client,
        query.clone(),
        vec![
            discovery(access.clone()),
            (wire, reply.clone()),
            discovery(access.clone()),
            closing(),
        ],
    )
    .unwrap();
    assert_eq!(result, reply["result"]);
    let error = conversation(&client, query, vec![discovery(access)]).unwrap_err();
    assert_eq!(error["code"], "cursor_reset");
}

#[test]
fn reads_linux_events() {
    for authorized in [true, false] {
        let mut access = linux_access();
        if !authorized {
            access["result"]["permissions"] = json!(["activity.read"]);
        }
        let wire = json!({"version":2,"op":"activity","session":"traffic-session-1","filter":{"search":"test"}});
        let mut reply = json!({"ok":true,"result":{
            "generation":"activity-1","changes_cursor":null,"older_cursor":null,
            "entries":[
                {"id":"1","kind":"allowed","target":{"kind":"application","id":"test.browser"},"domain":"example.test","destination":"192.0.2.1","first":1,"last":2,"count":2},
                {"id":"2","kind":"change","change":"firewall_on","first":1,"last":1,"count":1}
            ]
        }});
        let result = conversation(
            &Client::default(),
            public(wire.clone()),
            vec![
                discovery(access.clone()),
                opening(),
                (wire, reply.clone()),
                discovery(access),
                closing(),
            ],
        )
        .unwrap();
        if !authorized {
            for field in ["domain", "destination"] {
                reply["result"]["entries"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove(field);
            }
        }
        assert_eq!(result, reply["result"]);
    }
}

#[test]
fn reads_activity_changes() {
    let client = Client::default();
    let mut access = activity_access();
    access["result"]["permissions"] = json!(["activity.read"]);
    for name in [
        "historical_activity",
        "older_page",
        "folded_activity_and_expiry",
        "reset_after_clear",
    ] {
        let (wire, mut reply) = activity(name);
        let mut frames = vec![discovery(access.clone())];
        if name == "historical_activity" {
            frames.push(opening());
        }
        frames.push((wire.clone(), reply.clone()));
        if name == "reset_after_clear" {
            frames.push(discovery(access.clone()));
            frames.push(closing());
            assert_eq!(
                conversation(&client, public(wire), frames).unwrap_err(),
                reply["error"]
            );
            break;
        }
        let mut current = access.clone();
        current["result"]["revisions"]["activity_sequence"] = json!("16");
        frames.push(discovery(current));
        let result = conversation(&client, public(wire), frames).unwrap();
        let field = if name == "folded_activity_and_expiry" {
            "upserts"
        } else {
            "entries"
        };
        reply["result"][field][0]
            .as_object_mut()
            .unwrap()
            .remove("destination");
        assert_eq!(result, reply["result"]);
    }
}

#[test]
fn bounds_the_combined_delta() {
    for (updates, deletions) in [(1, 0), (0, 1), (1, 1), (2, 0), (0, 2)] {
        let client = Client::default();
        let access = activity_access();
        let (wire, mut reply) = activity("historical_activity");
        reply["result"]["older_cursor"] = Value::Null;
        conversation(
            &client,
            public(wire.clone()),
            vec![
                discovery(access.clone()),
                opening(),
                (wire, reply),
                discovery(access.clone()),
            ],
        )
        .unwrap();
        let (mut wire, mut reply) = activity("folded_activity_and_expiry");
        wire["limit"] = json!(1);
        let row = reply["result"]["upserts"][0].clone();
        reply["result"]["upserts"] = json!(vec![row; updates]);
        reply["result"]["deleted"] = json!(vec!["expired"; deletions]);
        let mut frames = vec![
            discovery(access.clone()),
            (wire.clone(), reply),
            discovery(access),
        ];
        if updates + deletions > 1 {
            frames.push(closing());
            assert_eq!(
                conversation(&client, public(wire), frames).unwrap_err()["code"],
                "invalid_response"
            );
        } else {
            conversation(&client, public(wire), frames).unwrap();
        }
    }
}

#[test]
fn replaces_expired_pages() {
    let client = Client::default();
    let access = linux_access();
    first(&client, &access, activity("historical_activity"));
    let (mut wire, mut reply) = activity("historical_activity");
    wire["limit"] = json!(256);
    reply["result"]["changes_cursor"] = Value::Null;
    let frames = vec![
        discovery(access.clone()),
        closing(),
        opening(),
        (wire.clone(), reply),
        discovery(access.clone()),
    ];
    conversation(&client, public(wire), frames).unwrap();

    let wire = activity("older_page").0;
    let reset = activity("reset_after_clear").1;
    let mut denied = closing();
    denied.1 = fixture("deny_viewer_activity");
    let frames = vec![
        discovery(access.clone()),
        (wire.clone(), reset.clone()),
        discovery(access.clone()),
        denied,
    ];
    let error = conversation(&client, public(wire.clone()), frames).unwrap_err();
    assert_eq!(error, reset["error"]);
    let error = conversation(&client, public(wire), vec![discovery(access)]).unwrap_err();
    assert_eq!(error["code"], "cursor_reset");
}

#[test]
fn requires_session_support() {
    let query = public(activity("historical_activity").0);
    for missing in ["open_session", "close_session"] {
        let mut access = linux_access();
        access["result"]["operations"]
            .as_array_mut()
            .unwrap()
            .retain(|entry| entry != missing);
        let error = exchange(query.clone(), vec![access]).unwrap_err();
        assert_eq!(error["code"], "unsupported");
    }
    let mut empty = opening();
    empty.1["result"]["session"] = json!("");
    let error = conversation(
        &Client::default(),
        query,
        vec![discovery(linux_access()), empty],
    )
    .unwrap_err();
    assert_eq!(error["code"], "invalid_response");
}

#[test]
fn checks_activity_grants() {
    let (wire, reply) = activity("historical_activity");
    let query = public(wire.clone());
    let mut viewer = fixture("capabilities");
    viewer["result"]["permissions"] = json!(["status.read", "policy.read", "destinations.read"]);
    assert_eq!(
        exchange(query.clone(), vec![viewer]).unwrap_err()["code"],
        "permission_denied"
    );
    for pointer in [
        "/permissions/0",
        "/permissions/1",
        "/grant_generation",
        "/device",
        "/revisions/activity_generation",
    ] {
        let mut changed = activity_access();
        *changed["result"].pointer_mut(pointer).unwrap() = json!("changed");
        let mut frames = vec![
            discovery(activity_access()),
            opening(),
            (wire.clone(), reply.clone()),
            discovery(changed),
        ];
        if pointer.starts_with("/revisions") {
            frames.push(closing());
        }
        let error = conversation(&Client::default(), query.clone(), frames).unwrap_err();
        assert_eq!(
            error["code"],
            if pointer.starts_with("/revisions") {
                "cursor_reset"
            } else {
                "stale_read"
            }
        );
    }
}

#[test]
fn stops_stale_pages() {
    for field in [
        "before",
        "filter",
        "permissions",
        "device",
        "grant_generation",
    ] {
        let client = Client::default();
        let mut access = linux_access();
        first(&client, &access, activity("historical_activity"));
        let mut query = public(activity("older_page").0);
        match field {
            "before" => query["before"] = json!("unrecognized"),
            "filter" => query["filter"]["kind"] = json!("allowed"),
            "permissions" => access["result"]["permissions"] = json!([]),
            _ => access["result"][field] = json!("changed"),
        }
        let mut frames = vec![discovery(access)];
        if matches!(field, "before" | "filter") {
            frames.push(closing());
        }
        let error = conversation(&client, query, frames).unwrap_err();
        assert_eq!(
            error["code"],
            match field {
                "before" | "filter" => "cursor_reset",
                "permissions" => "permission_denied",
                _ => "stale_read",
            }
        );
    }
}

#[test]
fn closes_abandoned_pages() {
    let client = Client::default();
    let access = linux_access();
    first(&client, &access, activity("historical_activity"));
    client
        .history
        .release::<UnixStream>(false, || panic!("premature close"));
    frames_on_wire(vec![discovery(access), closing()], |connect| {
        client.history.release(true, connect)
    });
    client
        .history
        .release::<UnixStream>(true, || panic!("duplicate close"));
}

#[test]
fn reloads_after_restart() {
    for pointer in ["/cache/generation", "/grant_generation", "/device"] {
        let client = Client::default();
        let mut access = linux_access();
        first(&client, &access, activity("historical_activity"));
        *access["result"].pointer_mut(pointer).unwrap() = json!("next-epoch");
        let (mut wire, mut reply) = activity("historical_activity");
        let mut new_session = opening();
        new_session.1["result"]["session"] = json!("new-session");
        wire["session"] = json!("new-session");
        reply["result"]["changes_cursor"] = Value::Null;
        let frames = vec![
            discovery(access.clone()),
            new_session,
            (wire.clone(), reply.clone()),
            discovery(access),
        ];
        assert_eq!(
            conversation(&client, public(wire), frames).unwrap(),
            reply["result"]
        );
    }
}

#[test]
fn forgets_changed_device() {
    let client = Client::default();
    let access = linux_access();
    first(&client, &access, activity("historical_activity"));
    let mut changed = access.clone();
    changed["result"]["device"] = json!("another-device");
    let query = public(activity("older_page").0);
    let error = conversation(&client, query.clone(), vec![discovery(changed.clone())]).unwrap_err();
    assert_eq!(error["code"], "stale_read");
    let error = conversation(&client, query, vec![discovery(access.clone())]).unwrap_err();
    assert_eq!(error["code"], "cursor_reset");
    first(&client, &access, activity("historical_activity"));
    frames_on_wire(vec![discovery(changed)], |connect| {
        client.history.release(true, connect)
    });
}

#[test]
fn cancels_inflight_page() {
    let client = Client::default();
    let access = linux_access();
    let wire = activity("historical_activity");
    let query = public(wire.0.clone());
    let frames = vec![
        discovery(access.clone()),
        opening(),
        wire,
        discovery(access),
        closing(),
    ];
    let error = frames_on_wire(frames, |connect| {
        client.read(query.clone(), || {
            client
                .history
                .release::<UnixStream>(true, || panic!("read still in progress"));
            connect()
        })
    })
    .unwrap_err();
    assert_eq!(error["code"], "stale_read");
    assert_eq!(
        conversation(&client, query, vec![]).unwrap_err()["code"],
        "stale_read"
    );
}

#[test]
fn rejects_bad_queries() {
    for request in [
        json!({"version": 2, "op": "activity", "limit": 0}),
        json!({"version": 2, "op": "activity", "limit": 257}),
        json!({"version": 2, "op": "activity_changes", "limit": 65536, "cursor":"cursor"}),
        json!({"version": 2, "op": "activity", "limit": 1, "before": ""}),
        json!({"version": 2, "op": "activity", "limit": 1, "actor": "admin"}),
        json!({"version": 2, "op": "activity", "limit": 1, "filter": {"kind":"blocked","caller":"root"}}),
        json!({"version": 2, "op": "activity_changes", "limit": 1}),
        json!({"version": 2, "op": "activity_changes", "limit": 1, "cursor":""}),
        activity("historical_activity").0,
        activity("folded_activity_and_expiry").0,
    ] {
        let error = exchange(request, vec![]).unwrap_err();
        assert_eq!(error["code"], "invalid_request");
    }
}

#[test]
fn rejects_mixed_pages() {
    let (wire, reply) = activity("historical_activity");
    for field in [
        "older_cursor",
        "changes_cursor",
        "kind",
        "reason",
        "count",
        "changes",
    ] {
        let mut invalid = reply.clone();
        let entry = &mut invalid["result"]["entries"][0];
        match field {
            "kind" => entry["kind"] = json!("allowed"),
            "reason" => {
                entry.as_object_mut().unwrap().remove("reason");
            }
            "count" => entry["count"] = json!(0),
            "changes" => invalid = activity("folded_activity_and_expiry").1,
            _ => {
                invalid["result"].as_object_mut().unwrap().remove(field);
            }
        }
        let mut frames = vec![
            discovery(activity_access()),
            opening(),
            (wire.clone(), invalid),
        ];
        frames.push(discovery(activity_access()));
        frames.push(closing());
        let error = conversation(&Client::default(), public(wire.clone()), frames).unwrap_err();
        assert_eq!(error["code"], "invalid_response");
    }
}

// Palladium #152 (46bc135139ea) projects capabilities to the authenticated caller.
fn application_access() -> Value {
    let mut access = fixture("capabilities");
    let result = &mut access["result"];
    result["operations"] = json!(["capabilities", "status", "rules"]);
    result["workload_kinds"] = json!(["application"]);
    result["policy_versions"] = json!([1]);
    result["cache"] = json!({
        "enabled": false,
        "generation": "epoch-1",
        "max_memory_mb": 0,
        "status_ttl_seconds": 0,
        "rules_ttl_seconds": 0,
        "activity_ttl_seconds": 0
    });
    result["revisions"] = json!({"status_revision":"status-7","rules_revision":"rules-3"});
    access
}

#[test]
fn respects_operations() {
    let access = application_access();
    assert_eq!(
        run("capabilities", vec![access.clone()]).unwrap(),
        access["result"]
    );
    for query in [
        json!({"version":2, "op":"workloads"}),
        public(activity("historical_activity").0),
        public(activity("folded_activity_and_expiry").0),
    ] {
        let error = exchange(query, vec![access.clone()]).unwrap_err();
        assert_eq!(error["code"], "unsupported");
    }
    let mut changed = access.clone();
    changed["result"]["operations"] = json!(["capabilities", "rules"]);
    let error = run(
        "status",
        vec![access, fixture("status_without_activity_grant"), changed],
    )
    .unwrap_err();
    assert_eq!(error["code"], "stale_read");
}

#[test]
fn checks_scoped_revisions() {
    for (op, grant, revision, marker, example) in [
        (
            "status",
            "status.read",
            "status_revision",
            "status-7",
            "status_without_activity_grant",
        ),
        (
            "rules",
            "policy.read",
            "rules_revision",
            "rules-3",
            "rule_without_destination_grant",
        ),
    ] {
        let mut access = application_access();
        let data = &mut access["result"];
        data["permissions"] = json!([grant]);
        data["operations"] = json!(["capabilities", op]);
        data["revisions"] = json!({ (revision):marker });
        let mut reply = fixture(example);
        if op == "rules" {
            reply["result"]["rules"].as_array_mut().unwrap().truncate(1);
        }
        let result = run(op, vec![access.clone(), reply.clone(), access.clone()]).unwrap();
        let hidden = if op == "rules" {
            "status_revision"
        } else {
            "rules_revision"
        };
        reply["result"].as_object_mut().unwrap().remove(hidden);
        assert!(result.get(hidden).is_none());
        assert_eq!(result, reply["result"]);
        let projected = run(op, vec![access.clone(), reply.clone(), access.clone()]).unwrap();
        assert_eq!(projected, result);
        for next in [json!({}), json!({(revision):"later"})] {
            let mut changed = access.clone();
            changed["result"]["revisions"] = next;
            let error = run(op, vec![access.clone(), reply.clone(), changed]).unwrap_err();
            assert_eq!(error["code"], "stale_read");
        }
    }
}

#[test]
fn rejects_broken_discovery() {
    for operations in [Value::Null, json!("rules"), json!([true])] {
        let mut access = application_access();
        access["result"]["operations"] = operations;
        let error = run("rules", vec![access]).unwrap_err();
        assert_eq!(error["code"], "invalid_response");
    }
}

#[test]
fn projects_grant_metadata() {
    for (grant, expected) in [
        ("status.read", json!({"status_revision":"status-7"})),
        ("policy.read", json!({"rules_revision":"rules-3"})),
        (
            "activity.read",
            json!({"activity_generation":"activity-1","activity_sequence":"14"}),
        ),
        ("destinations.read", json!({})),
    ] {
        let mut access = fixture("capabilities");
        access["result"]["permissions"] = json!([grant]);
        let result = run("capabilities", vec![access]).unwrap();
        assert_eq!(result["revisions"], expected);
        for field in ["policy_versions", "workload_kinds"] {
            assert_eq!(result.get(field).is_some(), grant == "policy.read");
        }
    }
}

#[test]
fn hides_unrelated_markers() {
    for (op, grant, name, hidden) in [
        ("status", "status.read", "status", "rules_revision"),
        (
            "rules",
            "policy.read",
            "authorized_policy_read",
            "status_revision",
        ),
        (
            "workloads",
            "policy.read",
            "container_inventory",
            "status_revision",
        ),
    ] {
        let mut initial = fixture("capabilities");
        initial["result"]["permissions"] = json!([grant]);
        let mut current = initial.clone();
        current["result"]["revisions"][hidden] = json!("unrelated-change");
        let result = run(op, vec![initial, fixture(name), current]).unwrap();
        for field in [hidden, "activity_generation", "activity_sequence"] {
            assert!(result.get(field).is_none());
        }
        if op == "rules" {
            assert!(result["rules"][0].get("sites").is_none());
        }
    }
}

fn container_view(
    access: Value,
    inventory: Value,
    policy: Value,
    current: Value,
) -> Result<Value, Value> {
    let mut frames = vec![
        discovery(access.clone()),
        (json!({"version":2,"op":"workloads"}), inventory),
        (json!({"version":2,"op":"rules"}), policy),
    ];
    if access["result"]["permissions"]
        .as_array()
        .unwrap()
        .contains(&json!("status.read"))
    {
        frames.push((
            json!({"version":2,"op":"status"}),
            fixture("status_without_activity_grant"),
        ));
    }
    frames.push(discovery(current));
    conversation(
        &Client::default(),
        json!({"version":2,"op":"containers"}),
        frames,
    )
}

#[test]
fn joins_container_policy_by_typed_id_only() {
    let access = container_access();
    let mut inventory = container_read("workloads");
    let rows = inventory["result"]["workloads"].as_array_mut().unwrap();
    let mut second = rows[0].clone();
    second["owner_uid"] = json!(1000);
    second["target"]["id"] = json!("c2");
    rows.push(second);
    rows.push(json!({"target":{"kind":"application","id":"c1"},"display_name":"private"}));
    let mut policy = container_read("rules");
    policy["result"]["rules"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "target":{"kind":"application","id":"c2"},"coverage":"inactive",
            "saved_mode":"limit","effective_mode":null,"sites":["private.example"]
        }));
    let view = container_view(
        access.clone(),
        inventory.clone(),
        policy.clone(),
        access.clone(),
    )
    .unwrap();
    assert_eq!(view["inventory_available"], true);
    assert_eq!(
        view["status"]["on"],
        fixture("status_without_activity_grant")["result"]["on"]
    );
    assert_eq!(view["containers"].as_array().unwrap().len(), 2);
    for (index, uid) in [0, 1000].into_iter().enumerate() {
        let row = &view["containers"][index];
        assert_eq!(row["workload"]["name"], "worker");
        assert_eq!(row["workload"]["owner_uid"], uid);
        assert!(row["saved_mode"].is_null());
        assert_eq!(row["pending"], index == 0);
    }
    for hidden in ["watcher", "private", "revision", "activity", "sites"] {
        assert!(!view.to_string().contains(hidden));
    }
    inventory["result"]["workloads"][1]["target"]["id"] = json!("c1");
    assert_eq!(
        container_view(access.clone(), inventory, policy, access).unwrap_err()["code"],
        "invalid_response"
    );
}

#[test]
fn shows_offline_rules_without_status_or_inventory() {
    let mut access = container_access();
    access["result"]["permissions"] = json!(["policy.read"]);
    access["result"]["revisions"]["inventory_revision"] = Value::Null;
    let mut inventory = container_read("workloads");
    inventory["result"]["inventory_revision"] = Value::Null;
    inventory["result"]["workloads"] = json!([]);
    let mut policy = container_read("rules");
    policy["result"]["inventory_revision"] = Value::Null;
    policy["result"]["rules"][0] = json!({"target":{"kind":"container","id":"c1"},
        "saved_mode":"allow","effective_mode":null,"coverage":"offline"});
    let view = container_view(
        access.clone(),
        inventory.clone(),
        policy.clone(),
        access.clone(),
    )
    .unwrap();
    assert_eq!(
        view,
        json!({"inventory_available":false,"status":null,"containers":[
            {"id":"c1","workload":null,"saved_mode":"allow","pending":false,"coverage":"offline"}
        ]})
    );
    let mut changed = access.clone();
    changed["result"]["revisions"]["status_revision"] = json!("status-8");
    assert_eq!(
        container_view(access, inventory, policy, changed).unwrap_err()["code"],
        "stale_read"
    );
}

#[test]
fn discards_mixed_container_views() {
    let access = container_access();
    let inventory = container_read("workloads");
    let policy = container_read("rules");
    let mut denied = access.clone();
    denied["result"]["permissions"] = json!(["status.read"]);
    assert_eq!(
        run("containers", vec![denied.clone()]).unwrap_err()["code"],
        "permission_denied"
    );
    assert_eq!(
        run("containers", vec![fixture("capabilities")]).unwrap_err()["code"],
        "unsupported"
    );
    let mut restarted = access.clone();
    restarted["result"]["revisions"]["inventory_revision"] = json!("new");
    let mut mixed = policy.clone();
    mixed["result"]["rules_revision"] = json!("new");
    for (reply, current) in [
        (policy.clone(), denied),
        (policy, restarted),
        (mixed, access.clone()),
    ] {
        assert_eq!(
            container_view(access.clone(), inventory.clone(), reply, current).unwrap_err()["code"],
            "stale_read"
        );
    }
}

#[test]
fn requires_policy_discovery_stamps() {
    let mut access = container_access();
    access["result"]["permissions"] = json!(["policy.read"]);
    let mut missing = access.clone();
    missing["result"]["revisions"]["status_revision"] = Value::Null;
    // 906858f049be omits this marker for policy-only discovery. We cannot
    // safely bracket a combined read, even if both policy replies agree.
    for memory in [0, 64] {
        missing["result"]["cache"]["max_memory_mb"] = json!(memory);
        assert_eq!(
            run("containers", vec![missing.clone()]).unwrap_err()["code"],
            "unsupported"
        );
    }
    let mut inventory = container_read("workloads");
    let mut policy = container_read("rules");
    missing["result"]["cache"] = access["result"]["cache"].clone();
    assert_eq!(
        container_view(access.clone(), inventory.clone(), policy.clone(), missing).unwrap_err()["code"],
        "stale_read"
    );
    for marker in [Value::Null, json!(" "), json!("different")] {
        inventory["result"]["status_revision"] = marker.clone();
        assert_eq!(
            container_view(
                access.clone(),
                inventory.clone(),
                policy.clone(),
                access.clone()
            )
            .unwrap_err()["code"],
            "stale_read"
        );
    }
    for value in [&mut access, &mut inventory, &mut policy] {
        let data = &mut value["result"];
        let fields = if data.get("revisions").is_some() {
            &mut data["revisions"]
        } else {
            data
        };
        fields["status_revision"] = json!(" ");
    }
    assert_eq!(
        container_view(access.clone(), inventory, policy, access).unwrap_err()["code"],
        "stale_read"
    );
}

#[test]
fn interleaves_deltas_and_older_pages() {
    let client = Client::default();
    let access = activity_access();
    let mut next = None;
    for name in [
        "historical_activity",
        "folded_activity_and_expiry",
        "older_page",
        "folded_activity_and_expiry",
    ] {
        let (mut wire, mut reply) = activity(name);
        let mut frames = vec![discovery(access.clone())];
        match name {
            "historical_activity" => frames.push(opening()),
            "older_page" => reply["result"]["changes_cursor"] = Value::Null,
            _ => {
                if let Some(cursor) = &next {
                    wire["cursor"] = json!(cursor);
                    reply["result"]["upserts"] = json!([]);
                    reply["result"]["deleted"] = json!([]);
                }
                next = Some(reply["result"]["changes_cursor"].clone());
            }
        }
        frames.push((wire.clone(), reply));
        frames.push(discovery(access.clone()));
        conversation(&client, public(wire), frames).unwrap();
    }
    let close = json!({"version":2,"op":"activity_close"});
    conversation(
        &client,
        close.clone(),
        vec![discovery(access.clone()), closing()],
    )
    .unwrap();
    conversation(&client, close, vec![]).unwrap();
    let query = public(activity("older_page").0);
    assert_eq!(
        conversation(&client, query, vec![discovery(access)]).unwrap_err()["code"],
        "cursor_reset"
    );
}

#[test]
fn abandons_inflight_history_without_exiting() {
    let client = Client::default();
    let access = linux_access();
    let wire = activity("historical_activity");
    let query = public(wire.0.clone());
    let frames = vec![
        discovery(access.clone()),
        opening(),
        wire,
        discovery(access.clone()),
        closing(),
    ];
    let mut count = 0;
    let error = frames_on_wire(frames, |connect| {
        client.read(query, || {
            count += 1;
            if count == 4 {
                conversation(&client, json!({"version":2,"op":"activity_close"}), vec![]).unwrap();
            }
            connect()
        })
    })
    .unwrap_err();
    assert_eq!(error["code"], "stale_read");
    first(&client, &access, activity("historical_activity"));
    let mut changed = access;
    changed["result"]["device"] = json!("another");
    conversation(
        &client,
        json!({"version":2,"op":"activity_close"}),
        vec![discovery(changed)],
    )
    .unwrap();
    for query in [
        json!({"version":2,"op":"activity_close","session":"external"}),
        json!({"version":2,"op":"activity_changes","cursor":"x","limit":257}),
    ] {
        assert_eq!(
            conversation(&client, query, vec![]).unwrap_err()["code"],
            "invalid_request"
        );
    }
}
