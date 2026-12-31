"""One pass over the current Caddy JSON log. No visitor state survives a refresh."""
from datetime import datetime
import hashlib
import json
import re
import secrets
from urllib.parse import parse_qs, urlsplit
from zoneinfo import ZoneInfo

ZONE = ZoneInfo("Europe/Helsinki")
PREVIEW = re.compile("bot|crawl|spider|preview|facebookexternalhit|whatsapp|slack|discord|telegram|curl|wget|python|go-http|reef|headless", re.I)


def count(path):
    salt = secrets.token_bytes(32)
    days = {datetime.now(ZONE).date().isoformat(): {}}
    last, seen, redirects = {}, set(), {}
    with path.open(errors="replace") as log:
        for line in log:
            try:
                entry = json.loads(line)
                req = entry["request"]
                # Facebook's browser adds the port.
                if req["host"].lower().removesuffix(":443") != "happyplanet.lohko.app":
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

            page = uri.path.lower()
            code = page.removeprefix("/party/") if page.startswith("/party/") else ""
            if page == "/live":
                code = parse_qs(uri.query).get("from", [""])[0].lower()
            if req.get("method") == "GET" and re.fullmatch("x|[a-z0-9-]{2,24}", code):
                if page == "/live":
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
                # The invitation page itself asks for /auth/me and /world, so those tell nothing.
                if req.get("method") == "GET" and page in ("/play", "/maailma/"):
                    step = 2
                elif page == "/auth/callback":
                    step = 3
                elif re.fullmatch("/rooms/[^/]+/socket", page) and status == 101:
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
