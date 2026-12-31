import http.client
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
from pathlib import Path
import tempfile
import threading
import unittest

import viewer


class Rooms(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        who = self.headers.get("Cookie")
        self.send_response(200 if self.path == "/auth/me" and who != "expired" else 401)
        self.end_headers()
        self.wfile.write(json.dumps({"key": who}).encode())


class TestViewer(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.note = self.root / "Links.md"
        self.note.write_text("# Links\n| Name | For |\n|---|---|\n| x | Old |\n\nKeep this.\n")
        self.log = self.root / "access.log"
        self.log.write_text("bad line\n")
        rooms = HTTPServer(("127.0.0.1", 0), Rooms)
        cfg = dict(roomsPort=rooms.server_port, owners=["owner"], port=0,
                   party=str(self.root), log=str(self.log))
        self.app = viewer.server(cfg, self.root)
        for service in [rooms, self.app]:
            threading.Thread(target=service.serve_forever, args=(.01,), daemon=True).start()
            self.addCleanup(service.server_close)
            self.addCleanup(service.shutdown)

    def call(self, body=None, cookie="owner", origin=viewer.ORIGIN, status=200, path="/party?data"):
        conn = http.client.HTTPConnection(*self.app.server_address, timeout=3)
        headers = {"Content-Type": "application/json", "Origin": origin}
        if cookie:
            headers["Cookie"] = cookie
        conn.request("POST" if body else "GET", path, json.dumps(body) if body else None, headers)
        res = conn.getresponse()
        raw = res.read()
        conn.close()
        self.assertEqual(res.status, status)
        self.assertIn("no-store", res.getheader("Cache-Control"))
        if status != 200:
            self.assertNotIn(b"Old", raw)
            return
        return json.loads(raw)

    def test_owner(self):
        for who in [None, "expired", "guest"]:
            self.call(cookie=who, status=403)
            self.call(cookie=who, path="/party", status=403)
            self.call({"action": "new"}, cookie=who, status=403)
        self.call({"action": "new"}, origin="https://elsewhere.invalid", status=403)
        self.call(path="/party/fb", status=404)
        self.app.config["owners"] = "any"
        self.call(status=403)

    def test_changes(self):
        edit = dict(action="new", name="fb", label="Friends", version=self.call()["version"])
        out = self.call(edit)
        self.assertEqual(out["created"], "fb")
        self.call(edit, status=409)
        edit.update(version=out["version"])
        self.call(edit, status=400)
        for bad in ["a", "A", "../bad", "a"*25]:
            self.call(dict(edit, name=bad), status=400)
        self.call(dict(edit, action="rename", label="bad\n| xx |"), status=400)
        out = self.call(dict(edit, action="rename", label="Family"))
        self.assertIn("| fb | Family |\n\nKeep this.", self.note.read_text())
        for action, expected in [("hide", ["fb"]), ("restore", [])]:
            out = self.call(dict(edit, version=out["version"], action=action))
            self.assertEqual(self.call()["hidden"], expected)
        out = self.call(dict(edit, name="", version=out["version"]))
        self.assertRegex(out["created"], "^[a-f0-9]{8}$")
        self.note.write_text(self.note.read_text().replace("Old", "Edited"))
        self.call(dict(edit, name="ok", version=out["version"]), status=409)
        self.assertEqual(self.call()["links"]["x"], "Edited")

    def test_counts(self):
        def event(uri, ua="ExampleBrowser", status=200, day=0, host="happyplanet.lohko.app"):
            request = dict(host=host, remote_ip="192.0.2.1",
                           headers={"User-Agent": [ua]}, uri=uri, method="GET")
            with self.log.open("a") as log:
                print(json.dumps(dict(request=request, status=status, ts=1735689600+day*86400)), file=log)
        event("/party/fb", "TelegramBot")
        event("/party/fb", status=404)
        event("/party/fb")
        event("/party/fb")
        event("/live?from=fb", "Other")
        event("/play")
        event("/play")
        event("/auth/me")
        event("/auth/callback", status=303)
        event("/rooms/the-shared-world/socket", status=101)
        event("/party/hi", status=302)
        event("/live?from=hi")
        event("/party/z")
        event("/world")
        event("/maailma/")
        event("/PARTY/Yo")
        event("/world")
        event("/auth/me")
        event("/party/yo", "curl/8")
        event("/party/port", "Facebook", host="happyplanet.lohko.app:443")
        event("/party/fb", day=1)
        data = self.call()
        self.assertNotIn("192.0.2", str(data))
        self.assertNotIn("ExampleBrowser", str(data))
        first = data["days"]["2025-01-01"]
        self.assertEqual(first["fb"]["total"], [3, 2, 1, 1, 1])
        self.assertEqual(first["fb"]["hours"][2], 3)
        self.assertNotIn("z", first)
        self.assertEqual(first["port"]["total"], [1, 1, 0, 0, 0])
        self.assertEqual(first["yo"]["total"], [1, 1, 0, 0, 0])
        self.assertEqual(first["hi"]["total"], [1, 1, 1, 0, 0])
        self.assertEqual(data["days"]["2025-01-02"]["fb"]["total"], [1, 1, 0, 0, 0])
