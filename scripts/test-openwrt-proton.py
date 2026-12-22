#!/usr/bin/env python3
"""Stand-in for the proton-pack broker, ProtonVPN and the internet in scripts/test-openwrt.sh.

The broker hands out one server and wants the client token. The internet answers every request,
over HTTP and over DNS, with the address it came from, so the test sees which way it left.

    test-openwrt-proton.py <address> <client token> <server public key>
"""

import base64
import http.server
import json
import os
import socket
import sys
import threading

ADDRESS, TOKEN, PUBLIC_KEY = sys.argv[1:]


class IPv6Server(http.server.ThreadingHTTPServer):
    address_family = socket.AF_INET6

    def server_bind(self):
        self.socket.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_V6ONLY, 1)
        super().server_bind()


class Internet(http.server.BaseHTTPRequestHandler):
    def answer(self, status, body):
        self.send_response(status)
        if status == 401:
            self.send_header("WWW-Authenticate", 'Basic realm="proton-pack"')
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        self.answer(200, self.client_address[0].encode())

    def log_message(self, *args):
        pass


class Broker(Internet):
    def do_GET(self):
        password = base64.b64decode(self.headers.get("Authorization", "").removeprefix("Basic "))
        if password.decode().partition(":")[2] != TOKEN:
            self.answer(401, b"{}")
        elif self.path.partition("?")[0] == "/v1/peer":
            peer = {"serverName": "CH#1", "country": "CH", "endpoint": f"{ADDRESS}:51820"}
            self.answer(200, json.dumps({"data": {**peer, "serverPublicKey": PUBLIC_KEY}}).encode())
        else:
            self.answer(404, b"{}")


def dns():
    """Answers any question with one A record: the address the question came from."""
    server = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    server.bind(("10.2.0.1", 53))
    while True:
        query, source = server.recvfrom(4096)
        end = query.index(b"\0", 12) + 5
        header = query[:2] + b"\x81\x80\0\1\0\1\0\0\0\0"
        record = b"\xc0\x0c\0\1\0\1\0\0\0\0\0\4" + socket.inet_aton(source[0])
        server.sendto(header + query[12:end] + record, source)


threading.Thread(target=dns, daemon=True).start()
threading.Thread(target=http.server.ThreadingHTTPServer(("", 80), Internet).serve_forever, daemon=True).start()
if os.path.exists("/proc/net/if_inet6"):
    threading.Thread(target=IPv6Server(("::", 80), Internet).serve_forever, daemon=True).start()
http.server.ThreadingHTTPServer((ADDRESS, 3000), Broker).serve_forever()
