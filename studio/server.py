"""The studio: a page on this computer only, that paints ideas over views of Lohko and makes models
of what was picked. `just studio` starts it."""

import base64, io, json, mimetypes, os, random, sys, threading, time, traceback
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from queue import Empty, Queue
from urllib.parse import parse_qs, unquote, urlsplit

from PIL import Image, ImageDraw

import games, painter, rounds, writer

PORT = int(os.environ.get("PORT", 8090))
# Who writes the words and picks: an agent that tries the page says so.
WHO = os.environ.get("LOHKO_WHO", "person")
if WHO not in ("person", "agent"):
    sys.exit("LOHKO_WHO is person or agent")
WEB = rounds.ENGINE / "web"
MOST = 40 << 20
# Files of the player that the page needs.
PLAYER = {"app.html", "app.js", "loading.js", "meter.js", "tabs.js", "trip.js", "chat.js", "loading.css", "speaker.js", "server.js",
          "pkg/lohko_app.js", "pkg/lohko_app_bg.wasm"}
mimetypes.add_type("text/javascript", ".js")

# What is being done, for the page: by number, with what it is, and why it failed.
jobs, count = {}, 0
queues = {"paint": Queue(), "write": Queue()}


def job(kind, round, what, do):
    global count
    with rounds.lock:
        count += 1
        jobs[count] = {"number": count, "round": round, "kind": kind, "what": what, "state": "waits", "begun": time.time()}
        queues[kind].put((count, do))
        return {"job": count}


def work(kind):
    while True:
        try:
            number, do = queues[kind].get(timeout=600)
        except Empty:
            # The painter holds 16 GB of memory.
            if kind == "paint":
                painter.free()
            continue
        jobs[number].update(state="works", begun=time.time())
        try:
            do(jobs[number])
            jobs[number]["state"] = "done"
        except Exception as error:
            traceback.print_exc()
            jobs[number].update(state="failed", why=str(error)[:1500])


def image(url):
    return Image.open(io.BytesIO(base64.b64decode(url.split(",", 1)[1])))


def picture_of(round, file):
    if file != "view.png" and file not in [p["file"] for p in round["pictures"]]:
        raise ValueError(f"There is no picture {file}")
    return Image.open(rounds.folder(round["id"]) / file).convert("RGB")


def verdict(value):
    if value not in (None, "picked", "rejected"):
        raise ValueError("A verdict is picked, rejected or nothing")
    return value


def box_of(given):
    left, top, right, low = [rounds.number(n, 0, 1) for n in given]
    if right - left < 0.01 or low - top < 0.01:
        raise ValueError("The box is too small")
    return [left, top, right, low]


def cut(picture, box, more=0.15):
    """What is in a box and a little around it, large enough to see."""
    w, h = picture.size
    dx, dy = (box[2] - box[0]) * more, (box[3] - box[1]) * more
    out = picture.crop((max(0, int((box[0] - dx) * w)), max(0, int((box[1] - dy) * h)), min(w, int((box[2] + dx) * w)), min(h, int((box[3] + dy) * h))))
    times = min(4, 900 / max(out.size))
    return out.resize((max(1, round(out.width * times)), max(1, round(out.height * times))), Image.LANCZOS)


# What the page can ask for.

def begin(given):
    came, group = [], None
    if given.get("things"):
        old = rounds.load(given["things"])
        came, group = rounds.things(old), old.get("group") or old["id"]
    return {"id": rounds.begin(rounds.viewed(given["view"]), image(given["picture"]).convert("RGB").resize(painter.SIZE, Image.LANCZOS), came, group)}


def paint(given):
    round = rounds.load(given["round"])
    words = str(given["words"]).strip()[:2000]
    if not words:
        raise ValueError("Say first what should be there")
    sources = [str(f) for f in given.get("from") or ["view.png"]][:4]
    pictures = [picture_of(round, f) for f in sources]
    mask, name = None, None
    if given.get("mask"):
        mask, name = image(given["mask"]).convert("L"), f"mask-{int(time.time() * 1000)}.png"
        mask.save(rounds.folder(round["id"]) / name)

    def one(told):
        seed = random.randrange(2**31)
        out, prompt, seconds = painter.paint(words, pictures, seed, mask)

        def add(round):
            file = f"painted-{len(round['pictures']) + 1}.png"
            out.save(rounds.folder(round["id"]) / file)
            round["pictures"].append({"file": file, "by": WHO, "words": words, "prompt": prompt, "from": sources, "mask": name, "seed": seed,
                                      "steps": painter.STEPS, "maker": painter.MAKER, "seconds": seconds, "verdict": None})
        rounds.change(round["id"], add)
    return [job("paint", round["id"], words, one) for _ in range(max(1, min(8, int(given.get("count", 4)))))]


def judge(given):
    def how(round):
        for one in [*round["pictures"], *round["models"], *(a for m in round["models"] for a in m.get("alone", []))]:
            if given["what"] in (one.get("file"), one.get("name")):
                one["verdict"], one["judged_by"] = verdict(given["verdict"]), WHO
    rounds.change(given["round"], how)


def free_name(round, words):
    base = "".join(c if c.isascii() and c.isalnum() else "-" for c in words.lower()).strip("-")
    base = "-".join([w for w in base.split("-") if w and w not in ("a", "an", "the", "of", "with", "and")][:3]) or "thing"
    if base in ("thing", "nothing") or not base[0].isalpha():
        base = f"thing-{base}"
    there = {m["name"] for m in round["models"]} | {t["name"] for t in round["things"]}
    return next(n for n in [base, *[f"{base}-{i}" for i in range(2, 999)]] if n not in there)


def size_words(stand):
    (wide, high), (w, h) = stand["voxels"], stand["metres"]
    return f"In the picture it is about {w} m wide and {h} m high. Make it about {wide} voxels wide and {high} voxels high."


def model(given):
    round = rounds.load(given["round"])
    source, box, words = str(given["picture"]), box_of(given["box"]), str(given["words"]).strip()[:500]
    if not words:
        raise ValueError("Say first what the thing is")
    painted = picture_of(round, source)
    stand = rounds.stand(round["view"], box)

    def add(round):
        name = free_name(round, words)
        cut(painted, box).save(rounds.folder(round["id"]) / f"thing-{name}.png")
        round["models"].append({"name": name, "by": WHO, "words": words, "picture": source, "box": box, "stand": stand,
                                "cut": f"thing-{name}.png", "versions": [], "verdict": None})
        return name
    name = rounds.change(round["id"], add)

    def do(told):
        whole = painted.copy()
        ImageDraw.Draw(whole).rectangle([box[0] * whole.width, box[1] * whole.height, box[2] * whole.width, box[3] * whole.height], outline="#ff00ff", width=3)
        content = [{"type": "text", "text": "The painted picture, with a pink box around the thing:"}, writer.picture(whole),
                   {"type": "text", "text": "The thing, enlarged:"}, writer.picture(cut(painted, box)),
                   {"type": "text", "text": f"It is: {words}\n{size_words(stand)}"}]
        version(round["id"], name, content, words)
    return {"name": name, **job("write", round["id"], f"Model: {words}", do)}


def version(id, name, content, words):
    round = rounds.load(id)
    others = [t for t in rounds.things(round) if t["name"] != name]
    stand = next(m for m in round["models"] if m["name"] == name)["stand"]
    begun = time.time()
    thing, said, maker, faults = writer.write(round["view"], others, {"name": name, **{k: stand[k] for k in ("place", "turn", "scale")}}, content)

    def add(round):
        own = next(m for m in round["models"] if m["name"] == name)
        file = f"{name}-v{len(own['versions']) + len(own.get('undone', [])) + 1}"
        where = rounds.folder(id) / "models"
        (where / f"{file}.koto").write_text(thing["koto"])
        if thing["materials"]:
            (where / f"{file}.toml").write_text(thing["materials"])
        own["versions"].append({"file": file, "by": WHO, "words": words, "said": said, "maker": maker, "faults": faults, "seconds": round_(time.time() - begun), "seen": None})
    rounds.change(id, add)


round_ = lambda n: float(f"{n:.1f}")


def own_model(round, name):
    found = next((m for m in round["models"] if m["name"] == name), None)
    if not found or not found["versions"]:
        raise ValueError(f"There is no model {name}")
    return found


def change(given):
    round = rounds.load(given["round"])
    own, words = own_model(round, given["model"]), str(given.get("words") or "").strip()[:1000]
    last = own["versions"][-1]
    if not last["seen"]:
        raise ValueError("The model has not been seen yet")
    painted, seen = picture_of(round, own["picture"]), Image.open(rounds.folder(round["id"]) / last["seen"]).convert("RGB")
    now = rounds.thing(round, own)

    def do(told):
        wish = f"The person wants this changed: {words}" if words else "Compare the two, and make the model more like the painted thing: its form, proportions and colours. Change what differs most."
        content = [{"type": "text", "text": f"The thing in the painted picture. It is: {own['words']}"}, writer.picture(cut(painted, own["box"], 0.3)),
                   {"type": "text", "text": "Your model of it now, seen from the same place in the engine:"}, writer.picture(cut(seen, own["box"], 0.3)),
                   {"type": "text", "text": f"{size_words(own['stand'])}\n\nThe model now:\n\n```koto\n{now['koto']}```\n\n```toml\n{now['materials']}```\n\n{wish}\n\nAnswer with the whole model again."}]
        version(round["id"], own["name"], content, words or rounds.MORE)
    return job("write", round["id"], f"{own['name']}: {words or 'more like the picture'}", do)


def alone(given):
    """Pictures of one thing by itself, for makers of polygon models."""
    round, count = rounds.load(given["round"]), max(1, min(4, int(given.get("count", 2))))
    own = next((m for m in round["models"] if m["name"] == given["model"]), None)
    if not own:
        raise ValueError(f"There is no model {given['model']}")
    thing = cut(picture_of(round, own["picture"]), own["box"], 0.1)

    def one(told):
        seed = random.randrange(2**31)
        out, clear, prompt, back, seconds = painter.alone(own["words"], thing, seed)

        def add(round):
            all = next(m for m in round["models"] if m["name"] == own["name"]).setdefault("alone", [])
            name = f"alone-{own['name']}-{len(all) + 1}"
            out.save(rounds.folder(round["id"]) / f"{name}.png")
            clear.save(rounds.folder(round["id"]) / f"{name}-cut.png")
            all.append({"file": f"{name}.png", "cut": f"{name}-cut.png", "prompt": prompt, "background": back, "seed": seed, "steps": painter.STEPS,
                        "maker": painter.MAKER, "seconds": seconds, "verdict": None})
        rounds.change(round["id"], add)
    return [job("paint", round["id"], f"{own['words']}, alone", one) for _ in range(count)]


def game(given):
    round = rounds.load(given["round"])
    own = own_model(round, given["model"])
    if own["verdict"] != "picked":
        raise ValueError("Say first that the model is good")
    with rounds.lock:
        done = games.put(round, own, str(given["game"]))

        def add(round):
            one = own_model(round, given["model"])
            others = [g for g in one.get("games", []) if (g["game"], g["name"]) != (done["game"], done["name"])]
            one["games"] = [*others, {**done, "version": own["versions"][-1]["file"]}]
        rounds.change(round["id"], add)
    return done


def back(given):
    """Takes the last version of a model away."""
    def how(round):
        own = own_model(round, given["model"])
        if len(own["versions"]) < 2:
            raise ValueError("There is no version before this one")
        own.setdefault("undone", []).append(own["versions"].pop())
    rounds.change(given["round"], how)


def seen(given):
    def how(round):
        for name in given["models"]:
            last = own_model(round, name)["versions"][-1]
            last["seen"] = f"seen-{last['file']}.png"
            image(given["picture"]).convert("RGB").resize(painter.SIZE, Image.LANCZOS).save(rounds.folder(round["id"]) / last["seen"])
    rounds.change(given["round"], how)


def place(given):
    """The app to open: a round with all its models, or some land."""
    if given.get("round"):
        round = rounds.load(given["round"])
        return {"folder": "studio", "texts": rounds.texts(round["view"], rounds.things(round)), "sounds": []}
    return {"folder": "studio", "texts": rounds.texts(rounds.viewed(given["view"]), []), "sounds": []}


def told(query):
    out = {"rounds": rounds.everything(), "games": games.names(), "jobs": [{**j, "seconds": round_(time.time() - j["begun"])} for j in jobs.values() if j["state"] != "done"]}
    if query.get("round"):
        out["round"] = rounds.load(query["round"][0])
    return out


def dismiss(given):
    if jobs.get(given["job"], {}).get("state") == "failed":
        del jobs[given["job"]]


CALLS = {f.__name__: f for f in (begin, paint, judge, model, change, back, seen, place, dismiss, alone, game)}


class Page(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def answer(self, code, data, kind="application/json"):
        if not isinstance(data, bytes):
            data = json.dumps(data).encode()
        self.send_response(code)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("Cross-Origin-Resource-Policy", "same-origin")
        self.send_header("X-Frame-Options", "SAMEORIGIN")
        self.end_headers()
        self.wfile.write(data)

    def ours(self):
        """Other pages in the browser, also by a name that leads here, get nothing."""
        host = self.headers.get("Host", "")
        site = self.headers.get("Sec-Fetch-Site", "none")
        origin = self.headers.get("Origin")
        return host in (f"127.0.0.1:{PORT}", f"localhost:{PORT}") and site in ("same-origin", "none") and origin in (None, f"http://{host}")

    def file(self, path):
        if not path.is_file():
            return self.answer(404, {"why": "Not found"})
        self.answer(200, path.read_bytes(), mimetypes.guess_type(path.name)[0] or "application/octet-stream")

    def do_GET(self):
        if not self.ours():
            return self.answer(403, {"why": "Not for you"})
        url = urlsplit(self.path)
        path = unquote(url.path).lstrip("/")
        try:
            if path == "told":
                return self.answer(200, told(parse_qs(url.query)))
            if path.startswith("rounds/"):
                _, id, *rest = path.split("/")
                inside = rounds.folder(id).resolve()
                file = inside.joinpath(*rest).resolve()
                return self.file(file) if file.is_relative_to(inside) else self.answer(404, {"why": "Not found"})
            if path == "player/app.html":
                html = (WEB / "app.html").read_text().replace('<meta charset="utf-8">', '<meta charset="utf-8"><script src="/before.js"></script>', 1)
                return self.answer(200, html.replace("</html>", '<script type="module" src="/view.js"></script></html>').encode(), "text/html; charset=utf-8")
            if path.startswith("player/") and path[7:] in PLAYER:
                return self.file(WEB / path[7:])
            if path in ("", "page.js", "page.css", "before.js", "view.js"):
                return self.file(rounds.HERE / "page" / (path or "index.html"))
            self.answer(404, {"why": "Not found"})
        except (KeyError, ValueError, FileNotFoundError):
            self.answer(404, {"why": "Not found"})

    def do_POST(self):
        size = int(self.headers.get("Content-Length") or 0)
        if not self.ours() or self.headers.get("Origin") is None or size > MOST:
            self.close_connection = True
            return self.answer(403, {"why": "Not for you"})
        body = self.rfile.read(size)
        call = CALLS.get(self.path.lstrip("/"))
        if not call:
            return self.answer(404, {"why": "Not found"})
        try:
            self.answer(200, call(json.loads(body)) or {})
        except (KeyError, ValueError, TypeError, IndexError, FileNotFoundError) as error:
            self.answer(400, {"why": str(error)})


if __name__ == "__main__":
    for kind in queues:
        threading.Thread(target=work, args=(kind,), daemon=True).start()
    server = ThreadingHTTPServer(("127.0.0.1", PORT), Page)
    print(f"Lohko studio: http://127.0.0.1:{PORT}/  (rounds are kept in {rounds.ROUNDS})", flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        sys.exit()
