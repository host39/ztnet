"""The stand-in internet and the stand-in apps of scripts/test-firewall.sh.

  serve                  a TCP service on port 8080 that answers "ok", and a DNS server on
                         10.9.0.1:53 that knows site.test and other.test
  connect <ip> <port>    exits 0 when the service answers within two seconds
  fetch <name> <port>    resolves the name through 10.9.0.1, then connects; exits 2 when the
                         name does not resolve
  resolve <name>         exits 0 when the name resolves
  forge <name> <ip> <to>  sends <to> a DNS answer it never asked for, from <ip>, that the name
                         is at <ip>
"""

import socket
import socketserver
import struct
import sys
import threading

RESOLVER = "10.9.0.1"
NAMES = {"site.test": "203.0.113.2", "other.test": "203.0.113.1"}


class Service(socketserver.ThreadingTCPServer):
    allow_reuse_address = True


class Answer(socketserver.BaseRequestHandler):
    def handle(self):
        self.request.sendall(b"ok\n")


def name_of(question):
    labels, at = [], 12
    while question[at]:
        length = question[at]
        labels.append(question[at + 1 : at + 1 + length].decode().lower())
        at += 1 + length
    return ".".join(labels), at + 5


def dns_server():
    server = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    server.bind((RESOLVER, 53))
    while True:
        question, client = server.recvfrom(512)
        name, end = name_of(question)
        server.sendto(answer_to(question[:end], NAMES.get(name)), client)


def answer_to(question, address):
    header = question[:2] + (b"\x81\x80" if address else b"\x81\x83")
    counts = struct.pack(">HHHH", 1, 1 if address else 0, 0, 0)
    answer = header + counts + question[12:]
    if address:
        answer += b"\xc0\x0c\x00\x01\x00\x01" + struct.pack(">IH", 120, 4) + socket.inet_aton(address)
    return answer


def question_for(name):
    query = struct.pack(">HHHHHH", 0x1234, 0x0100, 1, 0, 0, 0)
    for label in name.split("."):
        query += bytes([len(label)]) + label.encode()
    return query + b"\x00\x00\x01\x00\x01"


def forge(name, address, target):
    server = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    server.bind((address, 53))
    server.sendto(answer_to(question_for(name), address), (target, 40000))


def resolve(name):
    client = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    client.settimeout(2)
    client.sendto(question_for(name), (RESOLVER, 53))
    answer = client.recv(512)
    if answer[3] & 0x0F or struct.unpack(">H", answer[6:8])[0] == 0:
        return None
    return socket.inet_ntoa(answer[-4:])


def connect(address, port):
    try:
        with socket.create_connection((address, port), timeout=2) as connection:
            return connection.recv(3) == b"ok\n"
    except OSError:
        return False


def main(arguments):
    command = arguments[0]
    if command == "serve":
        threading.Thread(target=dns_server, daemon=True).start()
        Service(("0.0.0.0", 8080), Answer).serve_forever()
    if command == "connect":
        return 0 if connect(arguments[1], int(arguments[2])) else 1
    if command == "forge":
        forge(*arguments[1:])
        return 0
    try:
        address = resolve(arguments[1])
    except OSError:
        address = None
    if command == "resolve":
        return 0 if address else 2
    if address is None:
        return 2
    return 0 if connect(address, int(arguments[2])) else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
