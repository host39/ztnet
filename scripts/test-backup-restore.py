"""Drive the normal Linux restore command through both terminal prompts."""
import errno
import json
import os
from pathlib import Path
import pty
import select
import socketserver
import subprocess
import sys
import threading
import time

helper, directory, service = sys.argv[1:]
work = Path(directory)
if os.environ.get("ZTNET_TEST_BACKUP_PRIVATE") != "1" or service not in ("mock", "live"):
    raise SystemExit("Run through scripts/test-backup.sh in its private fixture")
archive = work / "terminal-backup"
network = work / "tailscaled.json"
trusted = work / "state/trusted-networks"
wrapper = ["bash", str(work / "ztnet"), "restore", str(archive)]


class Service(socketserver.StreamRequestHandler):
    def handle(self):
        message = json.loads(self.rfile.readline(1 << 20))
        op = message["op"]
        server = self.server
        server.calls.append(op)
        if "version" not in message:
            assert op == "status"
            self.reply({"on": True, "enforcing": True, "apps": 1, "cgroups": 0})
            return
        assert message["version"] == 2
        revisions = {"rules_revision": str(server.revision), "status_revision": f"state-{server.sequence}"}
        if op in ("replace", "confirm", "rollback", "close_session"):
            assert message["session"] == "private-session" and server.opened
        if op in ("validate_replace", "replace"):
            assert message["expected_revision"] == str(server.revision)
            if message["backup"]["version"] == 2:
                assert message["container_incarnations"] == {"id-one": "live-one", "id-two": "live-two"}
            if op == "replace":
                assert message["backup"] == server.reviewed
                server.sequence += 1
                server.pending = {"revision": "pending", "effective": message["backup"]["version"] == 1 and server.mode != "unconfirmed",
                                  "deadline": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(time.time()+60))}
        if op in ("confirm", "rollback"):
            assert message["pending_revision"] == "pending" and server.pending
        match op:
            case "capabilities":
                self.reply({"version": 2, "device": "here", "grant_generation": server.generation,
                            "cache": {"generation": "epoch"}, "policy_versions": [1],
                            "permissions": ["status.read", "policy.read", "policy.manage", "destinations.read"],
                            "operations": ["open_session", "close_session", "export", "status", "workloads",
                                           "validate_replace", "replace", "confirm", "rollback"],
                            "revisions": {**revisions, "inventory_revision": server.inventory}})
            case "workloads":
                self.reply({**revisions, "inventory_revision": server.inventory,
                            "workloads": server.workloads})
            case "export":
                if server.mode != "export-failed":
                    self.reply(server.saved)
            case "status":
                state = {**revisions, "on": True, "enforcing": server.mode != "unconfirmed"}
                if server.mode == "pending":
                    state.update(reason="confirmation_pending")
                if server.pending:
                    state.update(reason="confirmation_pending", pending={**server.pending, "confirmable": server.mode != "unconfirmed"})
                self.reply(state)
            case "open_session":
                assert not server.opened
                server.opened = True
                self.reply({"session": "private-session"})
            case "validate_replace":
                server.reviewed = message["backup"]
                self.reply({"can_activate": True})
            case "replace" if server.mode not in ("console", "console-unverified"):
                if server.mode != "lost-replace":
                    self.reply({**revisions, "status_revision": f"state-{server.sequence}", "pending": server.pending})
            case "close_session":
                server.opened = False
                if server.pending:
                    server.pending = None
                    server.revision += 1
                    server.sequence += 1
                self.reply({"closed": True})
            case "replace" | "confirm" | "rollback":
                if op != "rollback":
                    server.saved = (server.reviewed if server.reviewed["version"] == 2 else
                                    {"version": 2, "policy": server.reviewed["rules"], "containers": []})
                server.pending = None
                server.revision += 1
                server.sequence += 1
                if server.mode == "console-unverified":
                    server.mode = "export-failed"
                if server.mode != "lost-confirm":
                    self.reply({"rules_revision": str(server.revision), "status_revision": f"state-{server.sequence}"})
            case _:
                raise ValueError(op)

    def reply(self, result):
        self.wfile.write(json.dumps({"ok": True, "result": result}).encode()+b"\n")


if service == "mock":
    path = Path("/run/palladium/firewall.sock")
    server = socketserver.UnixStreamServer(str(path), Service)
    server.saved = {"version": 2, "policy": {"apps": []}, "containers": []}
    server.calls = []
    server.mode = "remote"
    server.generation = "grant"
    server.inventory = "inventory"
    server.workloads = [
        {"runtime": runtime, "owner_uid": uid, "display_name": "same",
         "target": {"kind": "container", "id": "id-" + name},
         "incarnation": "live-" + name, "coverage": "unsupported",
         "reason": "first_packet_unverified"}
        for name, runtime, uid in [("two", "podman", 1001), ("one", "docker", 0)]
    ]
    server.sequence = server.revision = 1
    server.pending = None
    server.opened = False
    threading.Thread(target=server.serve_forever, daemon=True).start()

initial = json.loads(subprocess.check_output([helper, "backup", "-"]))
candidate = json.loads(json.dumps(initial))
policy = {"apps": [{"app": "org.example.Trial", "mode": "block"}]}
candidate["firewall"] = policy
archive.write_text(json.dumps(candidate))
before = (network.stat().st_mtime_ns, trusted.stat().st_mtime_ns)
env = dict(os.environ, ZTNET_LOCK=str(work / "missing/lock"))
if service == "live":
    env["ZTNET_COMMAND"] = "/bin/false"


def run(answers, expected, success=False):
    master, slave = pty.openpty()
    process = subprocess.Popen(wrapper, stdin=slave, stdout=slave, stderr=slave, env=env)
    os.close(slave)
    output = b""
    deadline = time.monotonic() + 30
    try:
        while select.select([master], [], [], max(0, deadline - time.monotonic()))[0]:
            try:
                line = os.read(master, 8192)
            except OSError as error:
                if error.errno == errno.EIO:
                    break
                raise
            if not line:
                break
            output += line
            if answers and answers[0][0].encode() in output:
                _, answer = answers.pop(0)
                if callable(answer):
                    answer = answer()
                os.write(master, (answer + "\n").encode())
        assert not answers and expected.encode() in output, output
        assert (process.wait(timeout=2) == 0) == success, output
        assert b"private-session" not in output
        if service == "mock" and server.mode == "unconfirmed":
            assert b"Keep these firewall rules" not in output
    finally:
        os.close(master)
        if process.poll() is None:
            process.kill()
            process.wait()
    assert before == (network.stat().st_mtime_ns, trusted.stat().st_mtime_ns)


def exported():
    return json.loads(subprocess.check_output([helper, "backup", "-"]))["firewall"]


first = ("Replace saved firewall rules", "yes")
keep = ("Keep these firewall rules", "keep")
run([(first[0], "no")], "nothing was changed")
run([first, (keep[0], "no")], "rolled back")
assert exported() == initial["firewall"]
run([first, keep], "Firewall rules restored", True)
assert exported() == policy
print("ok:", service, "terminal restore cancels, rolls back and confirms without touching network settings")
if service == "live":
    print("ok: verified saved policy with host firewall off. No application traffic was exercised.")

if service == "mock":
    assert not server.opened and server.calls.count("close_session") == 2
    archive.write_text(json.dumps(initial))
    for args in [[str(archive)], ["--yes", str(archive)], ["--yes", "-"]]:
        result = subprocess.run([helper, "restore", *args], input=archive.read_bytes(), capture_output=True)
        assert result.returncode and b"terminal" in result.stderr, result
    assert server.calls.count("open_session") == 2
    server.mode = "pending"
    run([first], "firewall change is pending")
    server.mode = "unconfirmed"
    run([first], "rolled back")
    assert server.calls.count("rollback") == 2 and not server.opened
    print("ok: a non-confirmable trial rolls back without prompting to keep it")
    server.mode = "console"
    run([first], "Firewall rules restored", True)
    assert exported() == initial["firewall"] and server.calls.count("confirm") == 1
    archive.write_text(json.dumps(candidate))
    server.mode = "lost-replace"
    server.calls.clear()
    run([first], "previous policy is currently saved")
    assert server.calls.count("replace") == 1 and not server.opened
    server.mode = "lost-confirm"
    run([first, keep], "proposed policy is currently saved")
    assert server.calls.count("confirm") == 1 and not server.opened
    server.mode = "remote"
    candidate["version"] = 2
    candidate["firewall"] = {"version": 2, "policy": policy, "containers": [
        {"id": "id-"+name, "rule": {"mode": "allow", "sites": []}} for name in ["one", "two"]]}
    archive.write_text(json.dumps(candidate))
    server.calls.clear()

    def trusted_change():
        (work / "state/trusted-off").touch()
        return "yes"

    run([(first[0], trusted_change)], "network settings changed")
    (work / "state/trusted-off").unlink()

    def restart():
        # A same-name workload is not a replacement for the saved target.
        server.workloads[0]["target"]["id"] = "recreated-two"
        server.workloads[0]["incarnation"] = "recreated-live-two"
        server.inventory = "after-restart"
        return "yes"

    def restore_binding():
        server.workloads[0]["target"]["id"] = "id-two"
        server.workloads[0]["incarnation"] = "live-two"
        server.inventory = "both-verified"

    server.calls.clear()
    run([(first[0], restart)], "Review the backup again")
    assert not set(server.calls).intersection({"open_session", "replace"})
    restore_binding()

    def stale():
        server.inventory = "changed-before-commit"
        return "keep"

    run([first, (keep[0], stale)], "rolled back")
    assert "confirm" not in server.calls

    def revoke():
        server.generation = "revoked"
        server.pending = None
        server.opened = False
        return "keep"

    server.calls.clear()
    run([first, (keep[0], revoke)], "Could not verify session closure")
    assert not set(server.calls).intersection({"confirm", "rollback", "close_session"})
    run([first, keep], "Firewall rules restored", True)
    assert exported() == candidate["firewall"] and not server.opened
    # A subsequent application edit keeps both opaque container targets.
    candidate["firewall"]["policy"] = {"apps": [
        {"app": "org.example.Trial", "mode": "limit",
         "sites": ["10.0.0.0/8", "fd00::/8", "192.0.2.0/24", "2001:db8::/32"]}
    ]}
    archive.write_text(json.dumps(candidate))
    run([first, keep], "Firewall rules restored", True)
    assert exported() == candidate["firewall"] and not server.opened
    restart()
    server.calls.clear()
    run([], "no live, verified binding")
    assert not set(server.calls).intersection({"validate_replace", "open_session", "replace"})
    assert exported() == candidate["firewall"]
    restore_binding()
    candidate["firewall"]["policy"] = {"apps": []}
    archive.write_text(json.dumps(candidate))
    server.mode = "console-unverified"
    run([first], "Palladium reported an immediate save")
    assert server.saved == candidate["firewall"] and not server.opened
    server.shutdown()
    server.server_close()
    path.unlink()
    print("ok: Docker and Podman bindings survive an application edit and reject a recreated target")
    print("ok: immediate console save, ambiguous replies, rechecked bindings and noninteractive refusal")
