"""Stand-in for Palladium's local rules APIs in the backup fixture."""
import json
from pathlib import Path
import socketserver
import sys


class Handler(socketserver.StreamRequestHandler):
    def handle(self):
        request = json.loads(self.rfile.readline(1 << 20))
        candidate = rules.with_name("export.json")
        match request["op"]:
            case "capabilities" if candidate.exists() and request["version"] == 2:
                grants = rules.with_name("grants.json")
                permissions = (json.loads(grants.read_text()) if grants.exists()
                               else ["policy.read", "destinations.read"])
                result = {"version": 2, "operations": ["capabilities", "export"],
                          "permissions": permissions}
            case "capabilities":
                self.wfile.write(json.dumps({"ok": False, "error":
                    "unreadable request: unknown variant `capabilities`, expected "
                    "`status`, `rules`, `replace`, `switch`, `put`, `remove`, `confirm` "
                    "at line 1 column 34"}).encode() + b"\n")
                return
            case "export" if candidate.exists() and request["version"] == 2:
                result = json.loads(candidate.read_text())
            case "status":
                result = {"on": False, "enforcing": False, "apps": 0, "cgroups": 0}
            case "rules":
                result = json.loads(rules.read_text())
            case "replace":
                rules.write_text(json.dumps(request["rules"]))
                result = {}
            case _:
                self.wfile.write(b'{"ok":false,"error":"unexpected Palladium request"}\n')
                return
        self.wfile.write(json.dumps({"ok": True, "result": result}).encode() + b"\n")


rules = Path(sys.argv[2])
rules.write_text('{"apps":[]}')
with socketserver.UnixStreamServer(sys.argv[1], Handler) as service:
    service.serve_forever()
