"""Owner-only invitation viewer. Bind only to loopback behind Caddy."""
import fcntl
import hashlib
import http.client
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import secrets
import tempfile
from urllib.parse import urlsplit

from counts import count

NAME = re.compile(r"[a-z0-9-]{2,24}")
ROW = re.compile(r"\s*\|\s*([a-z0-9-]{1,24})\s*\|([^|\n]*)\|\s*")
ORIGIN = "https://happyplanet.lohko.app"


def replace(path, text):
    with tempfile.NamedTemporaryFile("w", dir=path.parent, delete=False, encoding="utf8") as tmp:
        tmp.write(text)
        tmp.flush()
        os.fsync(tmp.fileno())
    os.replace(tmp.name, path)


class Registry:
    def __init__(self, party, state):
        self.note = party / "Links.md"
        self.hidden = state / "hidden.json"
        self.lock = state / "viewer.lock"

    def read(self, edit=None):
        with self.lock.open("a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            if self.note.is_symlink() or self.note.stat().st_size > 1_000_000:
                raise OSError()
            source = self.note.read_text(encoding="utf8")
            lines = source.splitlines(keepends=True)
            head = next((i for i, line in enumerate(lines) if line.replace(" ", "").strip() == "|Name|For|"), None)
            if head is None or head+1 >= len(lines) or not re.fullmatch(r"\| *:?-+:? *\| *:?-+:? *\|", lines[head+1].strip()):
                raise OSError()
            end = head+2
            links, indexes = {}, {}
            while end < len(lines) and lines[end].lstrip().startswith("|"):
                match = ROW.fullmatch(lines[end])
                if not match or match[1] in links:
                    raise OSError()
                links[match[1]] = match[2].strip()
                indexes[match[1]] = end
                end += 1
            hidden = set(json.loads(self.hidden.read_text())) if self.hidden.exists() else set()

            def version():
                return hashlib.sha256((source+json.dumps(sorted(hidden))).encode()).hexdigest()

            created = None
            if edit is not None:
                if edit.get("version") != version():
                    raise Conflict()
                action = edit["action"]
                name = edit["name"].strip()
                if action == "new" and not name:
                    while True:
                        name = secrets.token_hex(4)
                        if name not in links:
                            break
                if not NAME.fullmatch(name) and name not in links:
                    raise ValueError()
                if action in ("hide", "restore"):
                    (hidden.add if action == "hide" else hidden.discard)(name)
                    replace(self.hidden, json.dumps(sorted(hidden)))
                elif (action == "new" and name not in links) or (action == "rename" and name in links):
                    label = edit["label"].strip()
                    if not label or len(label)>100 or not label.isprintable() or any(c in label for c in "|[]<>!\\"):
                        raise ValueError()
                    row = f"| {name} | {label} |\n"
                    if action == "new":
                        if not lines[end-1].endswith("\n"):
                            lines[end-1] += "\n"
                        lines.insert(end, row)
                        created = name
                    else:
                        lines[indexes[name]] = row
                    links[name] = label
                    if source != self.note.read_text(encoding="utf8"):
                        raise Conflict()
                    source = "".join(lines)
                    replace(self.note, source)
                else:
                    raise ValueError()
            return dict(version=version(), links=links, hidden=sorted(hidden), created=created)


class Conflict(Exception):
    pass


def owner(port, owners, cookie):
    if not cookie or not isinstance(owners, list) or not owners:
        return False
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=6)
    try:
        conn.request("GET", "/auth/me", headers={"Cookie": cookie})
        response = conn.getresponse()
        return response.status == 200 and json.load(response)["key"] in owners
    finally:
        conn.close()


class Server(ThreadingHTTPServer):
    def handle_error(self, *args):
        pass


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, status, data=b"", mime="application/json", nonce=""):
        self.send_response(status)
        self.send_header("Content-Type", mime+"; charset=utf-8")
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "private, no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("Referrer-Policy", "no-referrer")
        self.send_header("Content-Security-Policy", f"default-src 'none'; script-src 'nonce-{nonce}'; style-src 'nonce-{nonce}'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'")
        self.end_headers()
        self.wfile.write(data)

    def serve(self):
        target = urlsplit(self.path)
        if target.path != "/party":
            return self.reply(404)
        cfg = self.server.config
        try:
            if not owner(cfg["roomsPort"], cfg["owners"], self.headers.get("Cookie")):
                return self.reply(403, b'Owner access required. <a href="/">Sign in at Happy Planet</a> and return here.', "text/html")
            if self.command == "POST":
                if self.headers.get("Origin") != ORIGIN or self.headers.get("Content-Type") != "application/json":
                    return self.reply(403)
                size = int(self.headers["Content-Length"])
                if not 0 < size <= 4096:
                    return self.reply(413)
                result = self.server.registry.read(json.loads(self.rfile.read(size)))
            elif target.query == "data":
                result = self.server.registry.read()
                result["days"] = count(Path(cfg["log"]))
            else:
                nonce = secrets.token_hex(16)
                page = Path(__file__).with_name("index.html").read_bytes()
                return self.reply(200, page.replace(b"NONCE", nonce.encode()), "text/html", nonce)
            return self.reply(200, json.dumps(result).encode())
        except Conflict:
            return self.reply(409)
        except (ValueError, KeyError, TypeError, AttributeError):
            return self.reply(400)
        except (OSError, http.client.HTTPException):
            return self.reply(503)

    do_GET = do_POST = serve


def server(cfg, state):
    service = Server(("127.0.0.1", cfg["port"]), Handler)
    service.config = cfg
    service.registry = Registry(Path(cfg["party"]), state)
    return service


if __name__ == "__main__":
    import sys
    server(json.loads(Path(sys.argv[1]).read_text()), Path.cwd()).serve_forever()
