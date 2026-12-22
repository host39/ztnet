#!/usr/bin/env python3
"""A stand-in for tailscaled's local API (scripts/test-backup.sh).

Serves prefs and status from a JSON file and applies a PATCH of prefs the way tailscaled does:
every `<Name>Set` that is true copies `<Name>`. While the file `<state>.refuse` exists it refuses
the PATCH.
"""

import json
import os
import socketserver
import sys
from http.server import BaseHTTPRequestHandler
from pathlib import Path

listen, state = sys.argv[1], Path(sys.argv[2])


class Handler(BaseHTTPRequestHandler):
    def answer(self, status, body):
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(body.encode())

    def do_GET(self):
        part = self.path.removeprefix("/localapi/v0/")
        self.answer(200, json.dumps(json.loads(state.read_text())[part]))

    def do_PATCH(self):
        change = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if Path(f"{state}.refuse").exists():
            self.answer(403, "refused for the test")
            return
        document = json.loads(state.read_text())
        for name, wanted in change.items():
            if name.endswith("Set") and wanted is True:
                document["prefs"][name[:-3]] = change[name[:-3]]
        state.write_text(json.dumps(document))
        self.answer(200, json.dumps(document["prefs"]))

    def address_string(self):
        return "local"

    def log_message(self, *_):
        pass


class Server(socketserver.UnixStreamServer):
    pass


if os.path.exists(listen):
    os.remove(listen)
Server(listen, Handler).serve_forever()
