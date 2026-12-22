#!/usr/bin/env python3
"""The two local services of the `ztnet` package for scripts/test-desktop.sh, with fixed answers.

  test-desktop-services.py <network socket> <firewall socket> <log>

Every request is written to the log as one line.
"""

import json
import os
import socketserver
import sys
import threading

STATE = {
    "network": {
        "state": "Stopped", "sign_in": "", "health": [], "server": "https://headscale.example.lan",
        "name": "tailnet.example", "member": "Member", "device": "laptop",
        "dns_name": "laptop.tailnet.example", "ipv4": "100.64.0.12", "ipv6": "", "offers_exit": False,
        "local_access": True, "dns": True, "exit": "",
        "exits": [{"id": "n2", "name": "exit", "online": True, "address": "100.64.0.1",
                   "country": "", "city": ""}],
    },
    "trusted": {"enabled": True, "exit_only": False, "paused": "", "anyway": "", "networks": []},
    "changes": [],
}
FIREWALL = {
    "status": {"on": True, "enforcing": True},
    "rules": {"apps": [{"app": "org.example.Chat", "mode": "block"}]},
    "activity": [],
}


class Service(socketserver.ThreadingUnixStreamServer):
    daemon_threads = True


class Handler(socketserver.StreamRequestHandler):
    def handle(self):
        for line in self.rfile:
            request = json.loads(line)
            with open(sys.argv[3], "a", encoding="utf-8") as log:
                log.write(json.dumps(request, sort_keys=True) + "\n")
            if request["op"] == "connect":
                STATE["network"]["state"] = "Running" if request["on"] else "Stopped"
            result = STATE if request["op"] == "state" else FIREWALL.get(request["op"])
            self.wfile.write(json.dumps({"ok": True, "result": result}).encode() + b"\n")


for path in sys.argv[1:3]:
    if os.path.exists(path):
        os.unlink(path)
    threading.Thread(target=Service(path, Handler).serve_forever).start()
