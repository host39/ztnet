"""A stand-in Headquarter hub for scripts/test-linux-package.sh and scripts/test-openwrt.sh:
accepts enrollments over TLS, saves the agent's Enroll message and answers as a hub that awaits
approval. It listens on 127.0.0.1 unless an address is given.

    python3 -I scripts/test-linux-hub.py <port> <certificate> <key> <pin> <output> [address]
"""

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
    port, certificate, key, pin, output = sys.argv[1:6]
    address = sys.argv[6] if len(sys.argv) > 6 else "127.0.0.1"
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(certificate, key)
    server = socket.create_server((address, int(port)))
    answer = json.dumps(
        {
            "device": "00000000-0000-4000-8000-000000000027",
            "state": "pending",
            "settings": {
                "version": 1,
                "interval": 900,
                "wait": 0,
                "policy": {"fields": [], "capabilities": []},
                "pins": [pin],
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
                    with open(output, "wb") as file:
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
