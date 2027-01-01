"""Stand-in for Palladium's local rules APIs in the backup fixture."""
import json
from pathlib import Path
import socket
import socketserver
import struct
import sys


class Handler(socketserver.StreamRequestHandler):
    def handle(self):
        request = json.loads(self.rfile.readline(1 << 20))
        candidate = rules.with_name("export.json")
        match request["op"]:
            case "capabilities" if candidate.exists() and request["version"] == 2:
                grants = rules.with_name("grants.json")
                permissions = (json.loads(grants.read_text()) if grants.exists()
                               else ["policy.read", "destinations.read", "policy.manage"])
                result = {"version": 2, "operations": ["capabilities", "export", "status", "validate_replace"],
                          "policy_versions": [1],
                          "permissions": permissions, "revisions": {"rules_revision": "rules-1"}}
            case "capabilities":
                self.wfile.write(json.dumps({"ok": False, "error":
                    "unreadable request: unknown variant `capabilities`, expected "
                    "`status`, `rules`, `replace`, `switch`, `put`, `remove`, `confirm` "
                    "at line 1 column 34"}).encode() + b"\n")
                return
            case "export" if candidate.exists() and request["version"] == 2:
                result = json.loads(candidate.read_text())
            case "validate_replace" if candidate.exists() and request["version"] == 2:
                if set(request) != {"version", "op", "backup", "expected_revision"}:
                    raise ValueError(f"unexpected preview fields: {sorted(request)}")
                proposed = json.loads(rules.with_name("preview-expected.json").read_text())
                if request["backup"] != {"version": 1, "rules": proposed}:
                    raise ValueError("unexpected proposed rules")
                if request["expected_revision"] != "rules-1":
                    raise ValueError("preview did not use the advertised revision")
                response = rules.with_name("preview-response.json")
                if response.exists():
                    self.reply(json.loads(response.read_text()))
                    return
                result = {"can_activate": True}
            case "status" if request.get("version") == 2:
                grants = rules.with_name("grants.json")
                if not grants.exists() or "status.read" not in json.loads(grants.read_text()):
                    raise ValueError("versioned status requested without a grant")
                _, uid, _ = struct.unpack("3i", self.request.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))
                rules.with_name("status-uid").write_text(str(uid))
                response = rules.with_name("status-denied.json")
                if response.exists():
                    self.reply(json.loads(response.read_text()))
                    return
                result = {"on": True, "enforcing": False, "status_revision": "state-1",
                          "private_fixture_field": "must not appear"}
            case "status":
                response = rules.with_name("status-legacy.json")
                if response.exists():
                    self.reply(json.loads(response.read_text()))
                    return
                result = {"on": False, "enforcing": False, "apps": 0, "cgroups": 0}
            case "rules":
                result = json.loads(rules.read_text())
            case "replace":
                rules.write_text(json.dumps(request["rules"]))
                result = {}
            case _:
                self.wfile.write(b'{"ok":false,"error":"unexpected Palladium request"}\n')
                return
        self.reply({"ok": True, "result": result})

    def reply(self, answer):
        self.wfile.write(json.dumps(answer).encode() + b"\n")


rules = Path(sys.argv[2])
rules.write_text('{"apps":[]}')
with socketserver.UnixStreamServer(sys.argv[1], Handler) as service:
    service.serve_forever()
