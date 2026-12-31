"""One pass over the current Caddy JSON log. No visitor state survives a refresh."""
from datetime import datetime
import hashlib
import json
import re
import secrets
from urllib.parse import parse_qs, urlsplit
from zoneinfo import ZoneInfo

ZONE = ZoneInfo("Europe/Helsinki")
PREVIEW = re.compile("bot|crawler|spider|preview|facebookexternalhit|whatsapp|slack-imgproxy|discord|telegram|skypeuripreview", re.I)


def count(path):
    salt = secrets.token_bytes(32)
    days = {datetime.now(ZONE).date().isoformat(): {}}
    last, seen, redirects = {}, set(), {}
    with path.open(errors="replace") as log:
        for line in log:
            try:
                entry = json.loads(line)
                req = entry["request"]
                if req["host"] != "happyplanet.lohko.app":
                    continue
                status = int(entry["status"])
                if not (200 <= status < 400 or status == 101):
                    continue
                uri = urlsplit(req["uri"])
                agent = req["headers"]["User-Agent"][0]
                if not agent or PREVIEW.search(agent):
                    continue
                when = datetime.fromtimestamp(entry["ts"], ZONE)
                day = when.date().isoformat()
                ip = req.get("client_ip") or req["remote_ip"]
                person = hashlib.blake2b(json.dumps([day, ip, agent]).encode(), key=salt, digest_size=16).digest()
            except (ValueError, KeyError, TypeError, IndexError, OverflowError, OSError):
                continue

            code = uri.path.removeprefix("/party/") if uri.path.startswith("/party/") else ""
            if uri.path == "/live":
                code = parse_qs(uri.query).get("from", [""])[0]
            if req.get("method") == "GET" and re.fullmatch("x|[a-z0-9-]{2,24}", code):
                if uri.path == "/live":
                    start = redirects.pop((person, code), None)
                    if start is not None and 0 <= entry["ts"] - start <= 5:
                        continue
                elif 300 <= status < 400 and status != 304:
                    redirects[person, code] = entry["ts"]
                stats = days.setdefault(day, {}).setdefault(code, dict(total=[0]*5, hours=[0]*24))
                last[person] = code
                stats["total"][0] += 1
                stats["hours"][when.hour] += 1
                step = 1
            elif person in last:
                code = last[person]
                stats = days[day][code]
                if uri.path in ("/play", "/world"):
                    step = 2
                elif uri.path == "/auth/me" and status == 200:
                    step = 3
                elif uri.path == "/rooms/the-shared-world/socket" and status == 101:
                    step = 4
                else:
                    continue
            else:
                continue
            event = (person, code, step)
            if event not in seen:
                seen.add(event)
                stats["total"][step] += 1
    return days
