"""Check the member identity and exact frames of the desktop version 2 preview."""
import json
import os
from pathlib import Path
import shutil
import socket
import socketserver
import struct
import subprocess
import sys
import tempfile
import threading

if os.environ.get("ZTNET_TEST_BACKUP_PRIVATE") != "1":
    raise SystemExit("Run through scripts/test-backup.sh in its private fixture")

member = 65534
source = json.loads(Path(sys.argv[2]).read_text())
saved = source["firewall"]
settings = {key: value for key, value in source.items() if key != "firewall"}
settings["version"] = 1
target = saved["containers"][0]["id"]
revisions = {"rules_revision": "rules", "status_revision": "status", "inventory_revision": "view"}
operations = ["capabilities", "export", "workloads", "validate_replace"]
grants = ["policy.read", "destinations.read", "policy.manage"]
network = "/run/ztnet-desktop.sock"
firewall = "/run/palladium/firewall.sock"
calls = []


class Handler(socketserver.StreamRequestHandler):
    def handle(self):
        uid = struct.unpack("3i", self.request.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))[1]
        assert uid == member, uid
        request = json.loads(self.rfile.readline(1 << 20))
        op = request["op"]
        calls.append(op)
        if self.server.server_address == network:
            assert set(request) == {"op", "backup"} and op == "preview"
            assert json.loads(request["backup"]) == settings
            result = {"created": source["created"], "changes": ["Network change"], "skipped": []}
        else:
            assert request["version"] == 2 and op in operations
            if op == "capabilities":
                result = {"version": 2, "operations": operations, "policy_versions": [1],
                          "device": "here", "grant_generation": "member",
                          "permissions": grants[:-1] if mode == "denied" else grants,
                          "revisions": revisions}
                if mode == "stale" and calls.count("capabilities") > 1:
                    result["revisions"] = {**revisions, "inventory_revision": "changed"}
            elif op == "export":
                result = {"version": 2, "policy": {"apps": []}, "containers": []}
            elif op == "workloads":
                result = {**revisions, "workloads": [
                    {"runtime": "docker", "owner_uid": member, "display_name": "demo",
                     "target": {"kind": "container", "id": target}, "incarnation": "opaque",
                     "coverage": "unsupported", "reason": "first_packet_unverified"}]}
            else:
                assert request == {"op": "validate_replace", "version": 2, "expected_revision": "rules",
                                   "backup": saved, "container_incarnations": {target: "opaque"}}
                result = {"can_activate": True}
        self.wfile.write(json.dumps({"ok": True, "result": result}).encode() + b"\n")


def check(case, archive=source):
    global mode
    mode = case
    calls.clear()
    response = subprocess.run([program, "desktop-preview"], input=json.dumps(archive).encode(),
                              user=member, group=member, extra_groups=[], capture_output=True,
                              timeout=10, check=True)
    view = json.loads(response.stdout)
    assert b"opaque" not in response.stdout
    if mode == "ready":
        assert set(view) == {"kind", "preview", "mixed"}
        assert view["kind"] == "preview_only" and view["mixed"] is True
        assert target in str(view["preview"]["changes"]) and "Network change" in view["preview"]["changes"]
        assert calls == ["preview", "capabilities", "export", "workloads", "validate_replace", "capabilities"]
    else:
        assert view["kind"] == "unavailable" and "preview" not in view, view


with tempfile.TemporaryDirectory() as directory:
    os.chmod(directory, 0o755)
    program = shutil.copyfile(sys.argv[1], directory + "/device")
    os.chmod(program, 0o755)
    with socketserver.UnixStreamServer(network, Handler) as root:
        os.chmod(network, 0o666)
        threading.Thread(target=root.serve_forever, daemon=True).start()
        check("malformed", {**source, "firewall": {"version": 2}})
        assert not calls
        check("legacy", settings)
        assert not calls
        check("oversized", {**source, "created": "x" * (1 << 20)})
        assert not calls
        check("escaped", {**source, "created": '"' * 300000})
        assert not calls
        check("absent")
        assert "validate_replace" not in calls
        with socketserver.UnixStreamServer(firewall, Handler) as policy:
            os.chmod(firewall, 0o666)
            threading.Thread(target=policy.serve_forever, daemon=True).start()
            check("denied")
            assert "validate_replace" not in calls
            check("stale")
            check("ready")
            policy.shutdown()
        os.unlink(firewall)
        root.shutdown()
    os.unlink(network)
print("ok: desktop preview keeps policy on the member socket and sends only network settings to root")
