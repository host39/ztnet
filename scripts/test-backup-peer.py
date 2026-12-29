"""Verify the direct desktop connection uses the connecting user's group."""
import json
import os
from pathlib import Path
import pwd
import socket
import subprocess
import sys

helper, place, expected = sys.argv[1:]
account = pwd.getpwnam("nobody")
path = Path(place)

with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as listener:
    listener.bind(str(path))
    listener.listen(1)
    listener.settimeout(15)
    path.chmod(0o666)
    pid = os.fork()
    if pid == 0:
        listener.close()
        os.setgroups([4279] if expected in ("allow", "revoked") else [])
        os.setgid(account.pw_gid)
        os.setuid(account.pw_uid)
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as client:
            client.settimeout(15)
            client.connect(str(path))
            client.sendall(b'{"op":"backup"}\n')
            reader = client.makefile("rb")
            answer = json.loads(reader.readline())
            assert answer["ok"], answer
            backup = json.loads(answer["result"])
            assert ("firewall" in backup) == (expected == "allow"), backup.keys()
            if expected != "allow":
                backup["firewall"] = {"apps": [{"app": "test.unrelated", "mode": "block"}]}
                request = json.dumps({"op": "restore", "backup": json.dumps(backup)})
                client.sendall(request.encode() + b"\n")
                reply = json.loads(reader.readline())
                assert reply["ok"], reply
        os._exit(0)
    with listener.accept()[0] as peer:
        process = subprocess.Popen([helper, "desktop"], stdin=peer, stdout=peer)
    _, status = os.waitpid(pid, 0)
    assert os.WIFEXITED(status) and os.WEXITSTATUS(status) == 0, status
    assert process.wait(timeout=15) == 0
path.unlink()
