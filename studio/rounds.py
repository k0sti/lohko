"""Rounds on disk: what was seen, said, painted, picked, thrown away and modelled, each with what
made it. A round is a folder in rounds/ with round.json and its pictures and models."""

import json, math, os, re, secrets, shutil, subprocess, threading, time
from pathlib import Path

HERE = Path(__file__).parent
ENGINE = HERE.parent
ROUNDS = Path(os.environ.get("LOHKO_ROUNDS", HERE / "rounds"))
# The grid of depths, as in place/scripts/eye.koto.
WIDE, HIGH = 32, 18
ASPECT = 16 / 9
VOXELS = 32  # in a metre
# What is asked for without words of a person.
MORE = "Make it more like the picture"
MOST = 220  # voxels, of the 256 that a part of a model can have
lock = threading.RLock()


def commit():
    out = subprocess.run(["git", "rev-parse", "HEAD"], cwd=ENGINE, capture_output=True, text=True)
    return out.stdout.strip() or None


def folder(id):
    if not re.fullmatch(r"[0-9]{8}-[0-9]{6}-[0-9a-f]{4}", id):
        raise KeyError(id)
    return ROUNDS / id


def load(id):
    with lock:
        return json.loads((folder(id) / "round.json").read_text())


def save(round):
    with lock:
        path = folder(round["id"]) / "round.json"
        new = path.with_suffix(".new")
        new.write_text(json.dumps(round, indent=1, ensure_ascii=False))
        new.replace(path)


def change(id, how):
    """Reads a round, lets `how` change it, and writes it. Gives what `how` gives."""
    with lock:
        round = load(id)
        out = how(round)
        save(round)
        return out


def begin(view, picture, things, group=None):
    id = time.strftime("%Y%m%d-%H%M%S-") + secrets.token_hex(2)
    folder(id).mkdir(parents=True)
    (folder(id) / "models").mkdir()
    picture.save(folder(id) / "view.png")
    # What was made from the same things stays together when it is taught or tested.
    save({"id": id, "group": group or id, "made": time.strftime("%Y-%m-%dT%H:%M:%S%z"), "engine": commit(),
          "view": view, "things": things, "pictures": [], "models": []})
    return id


def everything():
    if not ROUNDS.exists():
        return []
    found = []
    for path in sorted(ROUNDS.glob("*/round.json"), reverse=True):
        round = json.loads(path.read_text())
        words = next((p["words"] for p in round["pictures"]), "")
        found.append({"id": round["id"], "words": words, "models": sum(m["verdict"] != "rejected" for m in round["models"])})
    return found


def number(value, low, high):
    value = float(value)
    if not math.isfinite(value):
        raise ValueError("not a number")
    return min(max(value, low), high)


def viewed(given):
    """A view as a page gives it, with nothing else in it."""
    eye = given.get("eye")
    view = {"seed": int(number(given["seed"], 1, 999)), "hour": number(given["hour"], 0, 24)}
    if given.get("at"):
        view["at"] = [int(number(n, -2_000_000, 2_000_000)) for n in given["at"][:2]]
    if eye:
        view["eye"] = {"place": [number(n, -1e6, 1e6) for n in eye["place"][:3]],
                       "around": number(eye["around"], -1e6, 1e6), "tilt": number(eye["tilt"], -90, 90)}
    if given.get("depths"):
        depths = [number(n, 0, 1e5) for n in given["depths"]]
        if len(depths) != WIDE * HIGH:
            raise ValueError(f"{len(depths)} depths")
        view["fov"], view["depths"] = number(given["fov"], 1, 170), depths
    return view


def along(view, u, v):
    """The way that a place of the picture is seen, as in eye.koto."""
    half = math.tan(math.radians(view["fov"]) / 2)
    x, y = (u * 2 - 1) * half * ASPECT, (1 - v * 2) * half
    long = math.sqrt(x * x + y * y + 1)
    t, a = math.radians(view["eye"]["tilt"]), math.radians(view["eye"]["around"])
    up, back = y * math.cos(t) + math.sin(t), y * math.sin(t) - math.cos(t)
    return [n / long for n in (x * math.cos(a) + back * math.sin(a), up, back * math.cos(a) - x * math.sin(a))]


def stand(view, box):
    """Where a thing in a box of the picture stands, which way it turns to be seen from the front,
    and how large it is. The middle of the lower edge is where it meets the ground in front."""
    left, top, right, low = box
    u, v = (left + right) / 2, low
    row = min(HIGH - 1, int(v * HIGH))
    column = min(WIDE - 1, int(u * WIDE))
    # Something may stand in front of the ground there, so the middle of a few counts.
    near = [view["depths"][row * WIDE + c] for c in range(max(0, column - 1), min(WIDE, column + 2))]
    near = sorted(d for d in near if d)
    if not near:
        raise ValueError("There is no ground at the lower edge of the box, or it is farther than 600 m.")
    way = along(view, u, v)
    middle = along(view, 0.5, 0.5)
    far = near[len(near) // 2]
    ahead = far * sum(a * b for a, b in zip(way, middle))
    metres = 2 * ahead * math.tan(math.radians(view["fov"]) / 2)
    wide, high = (right - left) * metres * ASPECT, (low - top) * metres
    # Its middle is behind its front, and nobody sees how deep it is.
    flat = math.hypot(way[0], way[2]) or 1
    behind = min(wide, high) * 0.4
    place = [view["eye"]["place"][i] + way[i] * far + (way[i] / flat * behind if i != 1 else 0) for i in range(3)]
    # The front of a model is +z in its file, and -z of its node.
    turn = math.degrees(math.atan2(way[0], way[2]))
    scale = 1
    while max(wide, high) * VOXELS / scale > MOST:
        scale *= 2
    size = [max(4, round(n * VOXELS / scale)) for n in (wide, high)]
    return {"place": [round(n, 3) for n in place], "turn": round(turn, 2), "scale": scale,
            "metres": [round(wide, 2), round(high, 2)], "voxels": size}


def texts(view, things):
    """The files of the app, as the engine wants them. `things` have name, koto, materials, place,
    turn and scale."""
    place = HERE / "place"
    out = {str(p.relative_to(place)): p.read_text() for p in sorted(place.rglob("*")) if p.suffix in (".toml", ".koto")}
    root = out["nodes/app.toml"].replace("seed = 6", f"seed = {view['seed']}")
    if view.get("at"):
        root = root.replace("[terrain]\n", f"[terrain]\nat = {json.dumps(view['at'])}\n")
    out["nodes/app.toml"] = root
    seen = {"hour": view["hour"]}
    lines = [f"hour = {float(view['hour'])}"]
    if view.get("eye"):
        eye = view["eye"]
        lines.append(f"eye = {{ place = {json.dumps(eye['place'])}, around = {eye['around']}, tilt = {eye['tilt']} }}")
    lines.append("things = [")
    for thing in things:
        lines.append(f"  {{ model = \"{thing['name']}\", place = {json.dumps(thing['place'])}, turn = {float(thing['turn'])}, scale = {float(thing['scale'])} }},")
        out[f"models/{thing['name']}.koto"] = thing["koto"]
        if thing.get("materials"):
            out[f"data/materials/{thing['name']}.toml"] = thing["materials"]
    out["data/view.toml"] = "\n".join([*lines, "]", ""])
    return out


def things(round):
    """All that stands in the world of a round: what came along, and its own models."""
    own = [m for m in round["models"] if m["verdict"] != "rejected" and m["versions"]]
    return round["things"] + [thing(round, m) for m in own]


def thing(round, model):
    version = model["versions"][-1]
    where = folder(round["id"]) / "models"
    materials = where / f"{version['file']}.toml"
    return {"name": model["name"], **{k: model["stand"][k] for k in ("place", "turn", "scale")},
            "koto": (where / f"{version['file']}.koto").read_text(),
            "materials": materials.read_text() if materials.exists() else ""}


def write_app(at, view, all):
    for path, text in texts(view, all).items():
        (at / path).parent.mkdir(parents=True, exist_ok=True)
        (at / path).write_text(text)


def check(view, all):
    """What the engine says of these models, or nothing if they can be made."""
    import tempfile
    program = ENGINE / "target/release/lohko-app"
    with tempfile.TemporaryDirectory(prefix="lohko-studio-") as around:
        # The engine looks for kits in all folders beside that of the app, so it has none.
        at = Path(around) / "app"
        write_app(at, view, all)
        try:
            out = subprocess.run([program, at, "--join", "1", "--steps", "3"], capture_output=True, text=True, timeout=90)
        except subprocess.TimeoutExpired:
            return "It took more than 90 seconds to make. Use fewer or simpler shapes."
    said = out.stderr.strip()
    return said[:3000] if out.returncode or said else ""
