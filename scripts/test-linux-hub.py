"""A stand-in Headquarter hub for scripts/test-linux-package.sh and scripts/test-openwrt.sh:
accepts enrollments over TLS, saves the agent's Enroll message and answers as a hub that awaits
approval. It listens on 127.0.0.1 unless an address is given.

    python3 -I scripts/test-linux-hub.py [--read-only] -- <port> <certificate> <key> <pin> <output> [address]
"""

import argparse
import gzip
import json
import socket
import ssl
import sys


def read_request(tls):
    data = b""
    while b"\r\n\r\n" not in data:
        chunk = tls.recv(65536)
        if not chunk:
            raise OSError("closed before the request head")
        data += chunk
    head, _, body = data.partition(b"\r\n\r\n")
    lines = head.split(b"\r\n")
    headers = {}
    for line in lines[1:]:
        name, _, value = line.partition(b":")
        headers[name.strip().lower()] = value.strip()
    length = int(headers.get(b"content-length", b"0"))
    while len(body) < length:
        chunk = tls.recv(65536)
        if not chunk:
            raise OSError("closed before the request body")
        body += chunk
    if headers.get(b"content-encoding") == b"gzip":
        body = gzip.decompress(body)
    return lines[0].decode(), body


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("port", type=int)
    parser.add_argument("certificate")
    parser.add_argument("key")
    parser.add_argument("pin")
    parser.add_argument("output")
    parser.add_argument("address", nargs="?", default="127.0.0.1")
    parser.add_argument("--read-only", action="store_true")
    args = parser.parse_args()
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(args.certificate, args.key)
    server = socket.create_server((args.address, args.port))
    answer = json.dumps(
        {
            "device": "00000000-0000-4000-8000-000000000027",
            "state": "pending",
            "read_only": args.read_only,
            "settings": {
                "version": 1,
                "interval": 900,
                "wait": 0,
                "policy": {"fields": [], "capabilities": []},
                "pins": [args.pin],
            },
        }
    ).encode()
    while True:
        connection, _ = server.accept()
        try:
            with context.wrap_socket(connection, server_side=True) as tls:
                line, body = read_request(tls)
                if line.startswith("POST /agent/v1/enroll "):
                    print("hub: enrollment request", file=sys.stderr, flush=True)
                    with open(args.output, "wb") as file:
                        file.write(body)
                    status, reply = b"200 OK", answer
                else:
                    status, reply = b"404 Not Found", b'{"error":"stand-in"}'
                tls.sendall(
                    b"HTTP/1.1 %s\r\nContent-Type: application/json\r\n"
                    b"Content-Length: %d\r\nConnection: close\r\n\r\n%s" % (status, len(reply), reply)
                )
        except (OSError, ssl.SSLError) as error:
            print(f"hub: {error}", file=sys.stderr)


main()
