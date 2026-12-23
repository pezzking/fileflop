"""Local transfer benchmark. Run from the repository root after building the server.
Uses a disposable account, two server restarts, and a 36 MiB random file.
"""

import os
import subprocess
import tempfile
import socket
import time
import json
import urllib.parse as u
import http.client
import secrets
import hashlib
import io
import zipfile
from pathlib import Path

with tempfile.TemporaryDirectory() as td:
    d = Path(td)
    root = d / "files"
    root.mkdir()
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    env = {k: v for k, v in os.environ.items() if not k.startswith("FILEFLOP_")}
    env.update(
        FILEFLOP_ADDR=f"127.0.0.1:{port}",
        FILEFLOP_DATA=str(d / "data"),
        FILEFLOP_SECTION_1_NAME="Bench",
        FILEFLOP_SECTION_1_FOLDER=str(root),
        FILEFLOP_SECTION_1_WRITABLE="1",
    )
    cookie = ""

    def req(path, body=None, headers=None, status=200, limit=None):
        global cookie
        c = http.client.HTTPConnection("127.0.0.1", port, timeout=60)
        try:
            c.request(
                "POST" if body is not None else "GET",
                path,
                body,
                {
                    "Cookie": cookie,
                    "X-Fileflop": "1",
                    "Content-Type": "application/json",
                    **(headers or {}),
                },
            )
            r = c.getresponse()
            if r.getheader("Set-Cookie"):
                cookie = r.getheader("Set-Cookie").split(";")[0]
            raw = r.read(limit)
            assert r.status == status, (r.status, raw[:128])
            if path.startswith("/api/file?"):
                return raw, dict(r.getheaders())
            return json.loads(raw) if raw else {}
        finally:
            c.close()

    login = dict(name="admin", password=secrets.token_urlsafe(24), samples=False)

    def boot(first=False):
        global cookie, proc
        cookie = ""
        proc = subprocess.Popen(["target/debug/fileflop"], env=env)
        for _ in range(100):
            try:
                req("/api/state")
                break
            except ConnectionRefusedError:
                time.sleep(0.1)
        req("/api/first" if first else "/api/sign-in", json.dumps(login))

    def restart():
        proc.terminate()
        proc.wait()
        boot()

    try:
        boot(True)
        rid = next(r["id"] for r in req("/api/state")["roots"] if r["name"] == "Bench")
        payload = os.urandom(36 * 1024**2)
        sha = hashlib.sha256(payload).hexdigest()
        start = "/api/upload/start?" + u.urlencode(
            dict(
                root=rid,
                dir="/",
                sub="Set",
                name="example.bin",
                size=len(payload),
                changed=100,
                sha256=sha,
                notes="no",
            )
        )
        uid = req(start, b"")["id"]

        def piece(a, b):
            assert req(f"/api/upload/piece?id={uid}&at={a}", payload[a:b])["have"] == b

        # Close the sending side after half a piece and wait for the rejection.
        c = http.client.HTTPConnection("127.0.0.1", port, timeout=60)
        c.request(
            "POST",
            f"/api/upload/piece?id={uid}&at=0",
            payload[:4000000],
            {"Cookie": cookie, "X-Fileflop": "1", "Content-Length": "8000000"},
        )
        c.sock.shutdown(socket.SHUT_WR)
        assert c.getresponse().status == 400
        c.close()
        restart()
        assert req(start, b"") == dict(id=uid, have=4000000)
        begin = time.monotonic()
        for a in range(4000000, len(payload), 8000000):
            piece(a, min(a + 8000000, len(payload)))
        finish = "/api/upload/finish?id=" + uid
        first = req(finish, b"")
        print(
            "Resumed upload including verification: %.1f MiB/s"
            % ((len(payload) - 4000000) / 2**20 / (time.monotonic() - begin))
        )
        restart()
        assert req(finish, b"")["select"] == first["select"]
        assert len(list((root / "Set").iterdir())) == 1
        print("restart after partial and completed upload OK")
        for path in ["/Set/example.bin", "/Set"]:
            url = "/api/file?" + u.urlencode(
                dict(root=rid, path=path, mode="download", resume=1)
            )
            begin = time.monotonic()
            raw, h = req(url, limit=1048576)
            etag = next(v for k, v in h.items() if k.lower() == "etag")
            tail, _ = req(
                url, headers={"Range": "bytes=1048576-", "If-Range": etag}, status=206
            )
            raw += tail
            elapsed = time.monotonic() - begin
            data = (
                raw
                if path.endswith(".bin")
                else zipfile.ZipFile(io.BytesIO(raw)).read("Set/example.bin")
            )
            assert hashlib.sha256(data).hexdigest() == sha
            print(
                path,
                "range and SHA-256 verified, %.1f MiB/s" % (len(raw) / 2**20 / elapsed),
            )
        print(req("/api/performance")["downloads"])
    finally:
        proc.terminate()
        proc.wait()
