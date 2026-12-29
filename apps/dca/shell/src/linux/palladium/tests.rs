use super::*;

use std::os::unix::net::UnixStream;

// Responses from atb00ker/palladium#149, spec/firewall/local-api-v2.json at 61bd86b44b72.
fn fixture(name: &str) -> Value {
    let mut examples: Value = serde_json::from_str(include_str!("reads.json")).unwrap();
    examples[name].take()
}

fn run(op: &str, replies: Vec<Value>) -> Result<Value, Value> {
    exchange(json!({"version": 2, "op": op}), replies)
}

fn exchange(query: Value, replies: Vec<Value>) -> Result<Value, Value> {
    let mut replies = replies.into_iter();
    let mut servers = Vec::new();
    let result = read(query.clone(), || {
        let reply = replies.next().expect("unexpected request");
        let (client, mut server) = UnixStream::pair()?;
        writeln!(server, "{reply}")?;
        servers.push(server);
        Ok(client)
    });
    assert_eq!(replies.len(), 0);
    for (index, mut server) in servers.into_iter().enumerate() {
        let expected = if index == 1 {
            query.clone()
        } else {
            json!({"version": 2, "op": "capabilities"})
        };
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
        assert_eq!(result, reply["result"]);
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
    let offline = read(json!({"op":"rules","version":2}), || {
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
        let error = read::<UnixStream>(request, || panic!("unexpected connection")).unwrap_err();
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

    for field in ["target", "runtime", "owner_uid", "incarnation"] {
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

#[test]
fn rejects_stale_metadata() {
    let access = fixture("capabilities");
    let mut changed = access.clone();
    changed["result"]["revisions"]["activity_generation"] = json!("activity-2");
    let error = run("status", vec![access, fixture("status"), changed]).unwrap_err();
    assert_eq!(error["code"], "stale_read");
}

fn activity(name: &str) -> (Value, Value) {
    let mut examples: Value = serde_json::from_str(include_str!("activity.json")).unwrap();
    let example = &mut examples[name];
    (example["request"].take(), example["response"].take())
}

fn activity_access() -> Value {
    fixture("check_activity_versions_without_policy_or_status_grants")
}

#[test]
fn reads_activity_pages() {
    for name in [
        "historical_activity",
        "older_page",
        "folded_activity_and_expiry",
    ] {
        let (query, reply) = activity(name);
        let mut current = activity_access();
        current["result"]["revisions"]["activity_sequence"] = json!("16");
        let result = exchange(query, vec![activity_access(), reply.clone(), current]).unwrap();
        assert_eq!(result, reply["result"]);
    }
}

#[test]
fn redacts_activity() {
    let mut access = activity_access();
    access["result"]["permissions"] = json!(["activity.read"]);
    for (name, field) in [
        ("historical_activity", "entries"),
        ("folded_activity_and_expiry", "upserts"),
    ] {
        let (query, mut reply) = activity(name);
        let result = exchange(query, vec![access.clone(), reply.clone(), access.clone()]).unwrap();
        reply["result"][field][0]
            .as_object_mut()
            .unwrap()
            .remove("destination");
        assert_eq!(result, reply["result"]);
    }
}

#[test]
fn checks_activity_grants() {
    let (query, reply) = activity("older_page");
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
    ] {
        let mut changed = activity_access();
        *changed["result"].pointer_mut(pointer).unwrap() = json!("changed");
        let error = exchange(
            query.clone(),
            vec![activity_access(), reply.clone(), changed],
        )
        .unwrap_err();
        assert_eq!(error["code"], "stale_read");
    }
}

#[test]
fn stops_on_cursor_reset() {
    let (query, reset) = activity("reset_after_clear");
    let error = exchange(query, vec![activity_access(), reset.clone()]).unwrap_err();
    assert_eq!(error, reset["error"]);

    let (query, mut reply) = activity("folded_activity_and_expiry");
    let mut cleared = activity_access();
    cleared["result"]["revisions"]["activity_generation"] = json!("activity-2");
    let error = exchange(
        query.clone(),
        vec![activity_access(), reply.clone(), cleared],
    )
    .unwrap_err();
    assert_eq!(error["code"], "cursor_reset");
    reply["result"]["generation"] = json!("stale");
    let error = exchange(query, vec![activity_access(), reply, activity_access()]).unwrap_err();
    assert_eq!(error["code"], "cursor_reset");
}

#[test]
fn rejects_bad_queries() {
    for request in [
        json!({"version": 2, "op": "activity", "limit": 0}),
        json!({"version": 2, "op": "activity", "limit": 65536}),
        json!({"version": 2, "op": "activity_changes", "limit": 65536, "cursor":"cursor"}),
        json!({"version": 2, "op": "activity", "limit": 1, "before": ""}),
        json!({"version": 2, "op": "activity", "limit": 1, "actor": "admin"}),
        json!({"version": 2, "op": "activity", "limit": 1, "filter": {"kind":"blocked","caller":"root"}}),
        json!({"version": 2, "op": "activity_changes", "limit": 1}),
        json!({"version": 2, "op": "activity_changes", "limit": 1, "cursor":""}),
    ] {
        let error = exchange(request, vec![]).unwrap_err();
        assert_eq!(error["code"], "invalid_request");
    }
}

#[test]
fn accepts_activity_limit_boundary() {
    for request in [
        json!({"version": 2, "op": "activity", "limit": u16::MAX}),
        json!({"version": 2, "op": "activity_changes", "limit": u16::MAX, "cursor":"cursor"}),
    ] {
        let parsed: Request<Operation> = serde_json::from_value(request.clone()).unwrap();
        assert_eq!(serde_json::to_value(parsed).unwrap(), request);
    }
}

#[test]
fn refuses_too_many_activity_upserts() {
    let (mut query, mut changes) = activity("folded_activity_and_expiry");
    query["limit"] = json!(1);
    let records = changes["result"]["upserts"].as_array_mut().unwrap();
    let mut additional = records[0].clone();
    additional["id"] = json!("event-over-limit");
    records.push(additional);
    let error = exchange(query, vec![activity_access(), changes, activity_access()]).unwrap_err();
    assert_eq!(error["code"], "invalid_response");
}

#[test]
fn rejects_mixed_pages() {
    let (page, mut history) = activity("historical_activity");
    let (updates, changes) = activity("folded_activity_and_expiry");
    let mut unfiltered = history.clone();
    unfiltered["result"]["entries"][0]["kind"] = json!("allowed");
    history["result"]
        .as_object_mut()
        .unwrap()
        .remove("older_cursor");
    for (query, reply) in [
        (page.clone(), changes),
        (updates, activity("older_page").1),
        (page.clone(), unfiltered),
    ] {
        let error = exchange(query, vec![activity_access(), reply, activity_access()]).unwrap_err();
        assert_eq!(error["code"], "invalid_response");
    }
    let error = exchange(page, vec![activity_access(), history]).unwrap_err();
    assert_eq!(error["code"], "invalid_response");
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
        activity("historical_activity").0,
        activity("folded_activity_and_expiry").0,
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
