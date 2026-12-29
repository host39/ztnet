#!/usr/bin/env python3
"""Stand-in for ProtonVPN and the internet in scripts/test-exit-proton.sh.

Serves the three Proton API calls proton-pack makes, adds the certified key as the peer of wg0,
and answers every other request with the address it came from, over HTTP and over DNS, so the
test sees which way a request left.

    test-exit-proton.py <address> <wg0 public key> <server certificate> <server key>
"""

import base64
import http.server
import json
import socket
import ssl
import subprocess
import sys
import threading

ADDRESS, PUBLIC_KEY, CERTIFICATE, PRIVATE_KEY = sys.argv[1:]
P = 2**255 - 19


def wireguard_key(pem):
    """The WireGuard key of a PEM Ed25519 public key, as Proton derives it: u = (1+y)/(1-y)."""
    der = base64.b64decode("".join(pem.split("\n")[1:-2]))
    y = int.from_bytes(der[-32:], "little") & (2**255 - 1)
    u = (1 + y) * pow(1 - y, -1, P) % P
    return base64.b64encode(u.to_bytes(32, "little")).decode()


class Handler(http.server.BaseHTTPRequestHandler):
    def answer(self, body):
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        if self.path == "/vpn/v2":
            self.answer(json.dumps({"Code": 1000, "VPN": {"MaxTier": 2}}).encode())
        elif self.path.startswith("/vpn/v1/logicals"):
            server = {"EntryIP": ADDRESS, "X25519PublicKey": PUBLIC_KEY, "Status": 1}
            logical = {"Name": "CH#1", "ExitCountry": "CH", "Tier": 2, "Status": 1, "Servers": [server]}
            self.answer(json.dumps({"Code": 1000, "LogicalServers": [logical]}).encode())
        else:
            self.answer(self.client_address[0].encode())

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        key = wireguard_key(body["ClientPublicKey"])
        subprocess.run(["wg", "set", "wg0", "peer", key, "allowed-ips", "10.2.0.2/32"], check=True)
        self.answer(json.dumps({"Code": 1000, "ExpirationTime": 4102444800}).encode())

    def log_message(self, *args):
        pass


def dns(address, control=False):
    """The control resolver names the fixture; the tunnel resolver echoes the source."""
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as server:
        server.bind((address, 53))
        while True:
            query, source = server.recvfrom(4096)
            end = query.index(b"\0", 12) + 5
            question = query[12:end]
            expected = b"\x06proton\x07fixture\x04test\0\0\x01\0\x01"
            if control and question.lower() != expected:
                header = query[:2] + b"\x81\x83\0\1\0\0\0\0\0\0"
                server.sendto(header + question, source)
                continue
            header = query[:2] + b"\x81\x80\0\1\0\1\0\0\0\0"
            if not control:
                labels = []
                index = 0
                while question[index]:
                    size = question[index]
                    labels.append(question[index + 1:index + 1 + size])
                    index += size + 1
                name = b".".join(labels).decode("ascii", "replace")
                print(f"DNS {name} {source[0]}", flush=True)
            answer = ADDRESS if control else source[0]
            record = b"\xc0\x0c\0\1\0\1\0\0\0\0\0\4" + socket.inet_aton(answer)
            server.sendto(header + question + record, source)


for bind_address, control_dns in ((ADDRESS, True), ("9.9.9.9", False), ("10.2.0.1", False)):
    threading.Thread(target=dns, args=(bind_address, control_dns), daemon=True).start()

http_server = http.server.ThreadingHTTPServer(("0.0.0.0", 80), Handler)
threading.Thread(target=http_server.serve_forever, daemon=True).start()
with http.server.ThreadingHTTPServer((ADDRESS, 443), Handler) as https:
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    tls.load_cert_chain(CERTIFICATE, PRIVATE_KEY)
    https.socket = tls.wrap_socket(https.socket, server_side=True)
    https.serve_forever()
