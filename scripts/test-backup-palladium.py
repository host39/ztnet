"""Stand-in for Palladium's version-one rules API in the backup fixture."""
import json
from pathlib import Path
import socketserver
import sys


class Handler(socketserver.StreamRequestHandler):
    def handle(self):
        request = json.loads(self.rfile.readline(1 << 20))
        match request["op"]:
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
