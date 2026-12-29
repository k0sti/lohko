"""Writes the rounds as examples to learn from and to compare with: `just studio-export FOLDER`.
Each example is a folder with about.toml, and what it is about beside it. See README.md."""

import gzip, json, shutil, subprocess, sys, tempfile, time, tomllib
from pathlib import Path

import numpy as np

import draw, rounds
from spread import spread

FORMAT = 1
LEAVES = ("leaf", "leaves", "foliage", "needles", "hedge")


def toml(what, path=()):
    """Enough of TOML for an example: tables, lists of tables, texts, numbers and lists."""
    text = lambda v: json.dumps(v, ensure_ascii=False).replace("\x7f", "\\u007f")
    plain, below = [], []
    for key, value in what.items():
        if value is None:
            continue
        name = ".".join([*path, key])
        if isinstance(value, dict):
            below.append(f"\n[{name}]\n{toml(value, (*path, key))}")
        elif isinstance(value, list) and value and all(isinstance(v, dict) for v in value):
            below += [f"\n[[{name}]]\n{toml(v, (*path, key))}" for v in value]
        else:
            plain.append(f"{key} = {text(value)}\n")
    return "".join(plain + below)


def runs_of(view, thing):
    """What `lohko-app --cells` writes of a model."""
    with tempfile.TemporaryDirectory(prefix="lohko-studio-") as around:
        at, out = Path(around) / "app", Path(around) / "cells.json"
        rounds.write_app(at, view, [thing])
        done = subprocess.run([rounds.ENGINE / "target/release/lohko-app", at, "--cells", out, "--model", thing["name"]],
                              capture_output=True, text=True, timeout=90)
        if done.returncode:
            raise ValueError(done.stderr.strip()[:1000])
        return json.loads(out.read_text())


def rows_of(runs):
    """One row for each cell: x, y, z and the number of its material."""
    runs = np.array(runs, dtype=np.int32).reshape(-1, 5)
    long = runs[:, 3]
    rows = np.repeat(runs[:, [0, 1, 2, 4]], long, axis=0)
    rows[:, 2] += np.arange(len(rows)) - np.repeat(np.cumsum(long) - long, long)
    return rows


def read(path):
    """The rows of a cells.csv.gz."""
    with gzip.open(path, "rt") as file:
        if file.readline().strip() != "x,y,z,material":
            raise ValueError(f"{path.name}: x,y,z,material was expected in the first line")
        rows = np.loadtxt(file, delimiter=",", dtype=np.int64, ndmin=2)
    if not len(rows) or rows.shape[1] != 4 or abs(rows).max() > 1 << 20:
        raise ValueError(f"{path.name}: rows of four whole numbers were expected")
    return rows


def enclosed(rows):
    """How many empty cells nothing from outside can reach."""
    low = rows[:, :3].min(0) - 1
    full = np.zeros(rows[:, :3].max(0) - low + 2, dtype=bool)
    full[tuple((rows[:, :3] - low).T)] = True
    start = np.zeros_like(full)
    start[0] = True
    return int((~full & ~spread(start, ~full)).sum())


def kind(material):
    if material["clear"] > 0:
        return "see-through"
    return "leaves" if any(word in material["name"] for word in LEAVES) else "solid"


def said(words, who):
    """Who is `person` or `agent`, never a name."""
    return {"text": words, "maker": who or "not known"}


def verdict(value, who=None):
    return {"verdict": value or "none", "maker": (who or "not known") if value else None}


def group(round):
    return round.get("group") or round["id"]


def head(round, what, source, maker, words, item, judged=True):
    """`item` is what was judged, and has who asked for it."""
    picked = verdict(item["verdict"], item.get("judged_by")) if judged else verdict(None)
    return {"format": FORMAT, "what": what, "group": group(round), "round": round["id"], "source": source, "made": round["made"], "engine": round["engine"],
            "taught": "undecided", "words": said(words, item.get("by")), "picked": picked, "maker": maker}


def of_painting(round, painted, at):
    """A painted picture with the view under it."""
    where = rounds.folder(round["id"])
    shutil.copy(where / painted["file"], at / "picture.png")
    shutil.copy(where / "view.png", at / "view.png")
    if painted.get("mask"):
        shutil.copy(where / painted["mask"], at / "mask.png")
    about = head(round, "painting", "painted over a view of Lohko", painted["maker"], painted["words"], painted)
    return {**about, "picture": {k: painted.get(k) for k in ("prompt", "from", "seed", "steps")}}


def of_alone(round, model, alone, at):
    """One thing by itself, for makers of polygon models."""
    where = rounds.folder(round["id"])
    shutil.copy(where / alone["file"], at / "picture.png")
    shutil.copy(where / alone["cut"], at / "cutout.png")
    about = head(round, "alone", "painted from a cut-out of a painting", alone["maker"], model["words"], {"by": model.get("by"), **alone})
    return {**about, "thing": model["name"], "metres": {"high": model["stand"]["metres"][1], "wide": model["stand"]["metres"][0], "from": "the painting and the depth of the land there"},
            "picture": {k: alone[k] for k in ("prompt", "seed", "steps", "background")}}


def of_cells(all, metre, at):
    """Writes the cells of a model and a drawing of them, and gives what to say of them."""
    rows = rows_of(all["runs"])
    if not len(rows):
        raise ValueError("it has no cells")
    with gzip.GzipFile(at / "cells.csv.gz", "wb", mtime=0) as file:
        file.write(b"x,y,z,material\n")
        np.savetxt(file, rows, fmt="%d", delimiter=",")
    draw.draw(rows, [m["colour"] for m in all["materials"]]).save(at / "drawn.png")
    low, high = rows[:, :3].min(0), rows[:, :3].max(0) + 1
    return {"size": {"metres": [round_(n * metre) for n in high - low], "finest_true": metre},
            "drawn": {"file": "drawn.png", "from": "the cells", "around": draw.AROUND, "above": draw.TILT, "perspective": False},
            "cells": {"file": "cells.csv.gz", "count": len(rows), "metres": metre, "corner": [0.0, 0.0, 0.0], "low": low.tolist(), "high": high.tolist(),
                      "axes": "x, y up, z; right-handed", "front": "+z", "ground": 0.0, "insides": "filled as the model has them", "enclosed_empty": enclosed(rows)},
            "materials": [{"number": i, "name": m["name"], "srgb": m["colour"], "kind": kind(m), "clear": round_(m["clear"]), "glows": m["glows"]} for i, m in enumerate(all["materials"])]}


def of_model(round, model, number, version, state, at):
    where = rounds.folder(round["id"])
    thing = rounds.thing(round, {**model, "versions": [version]})
    all = runs_of(round["view"], thing)
    (at / "model.koto").write_text(thing["koto"])
    if thing["materials"]:
        (at / "materials.toml").write_text(thing["materials"])
    for name, file in (("painting.png", model["picture"]), ("thing.png", model.get("cut")), ("seen.png", version["seen"])):
        if file and (where / file).exists():
            shutil.copy(where / file, at / name)
    about = head(round, "model", "Koto model, written from a painting", version["maker"], model["words"], model, state == "last")
    asked = None if number == 1 else said(version["words"], "the studio" if version["words"] == rounds.MORE else version.get("by"))
    return {**about, "thing": model["name"], "version": number, "state": state, "asked": asked, **of_cells(all, model["stand"]["scale"] / all["metre"], at)}


round_ = lambda n: round(float(n), 5)


def examples(round):
    """The names of all examples in a round, each with what writes it."""
    for i, painted in enumerate(round["pictures"], 1):
        yield f"{round['id']}-painting-{i}", lambda at, p=painted: of_painting(round, p, at)
    for model in round["models"]:
        for i, alone in enumerate(model.get("alone", []), 1):
            yield f"{round['id']}-{model['name']}-alone-{i}", lambda at, m=model, a=alone: of_alone(round, m, a, at)
        all = [(v, "undone") for v in model.get("undone", [])] + [(v, "last" if v is model["versions"][-1] else "replaced") for v in model["versions"]]
        for version, state in all:
            number = int(version["file"].rsplit("-v", 1)[1])
            yield f"{round['id']}-{model['name']}-v{number}", lambda at, m=model, n=number, v=version, s=state: of_model(round, m, n, v, s, at)


def put(to, name, write):
    """Writes one example, whole or not at all. What was there under its name is of the same thing."""
    to.mkdir(parents=True, exist_ok=True)
    new, old = to / f".{name}.new", to / name
    shutil.rmtree(new, ignore_errors=True)
    new.mkdir()
    try:
        about = write(new)
        text = toml(about)
        tomllib.loads(text)
        (new / "about.toml").write_text(text)
    except BaseException:
        shutil.rmtree(new)
        raise
    if old.exists():
        shutil.rmtree(old)
    new.rename(old)
    return about


def export(to, ids=None, tell=print):
    """Writes all, and gives how many there are. One that can't be made is told of and left out."""
    to = Path(to)
    count = 0
    for id in ids or sorted(r["id"] for r in rounds.everything()):
        for name, write in examples(rounds.load(id)):
            try:
                about = put(to, name, write)
            except (ValueError, OSError, subprocess.TimeoutExpired) as error:
                tell(f"{name} is left out: {error}")
                continue
            tell(f"{name}  {about['picked']['verdict']}")
            count += 1
    return count


if __name__ == "__main__":
    if len(sys.argv) < 2 or sys.argv[1].startswith("-"):
        sys.exit("python export.py FOLDER [ROUND ...]")
    begun = time.time()
    print(f"{export(sys.argv[1], sys.argv[2:])} examples in {time.time() - begun:.0f} s")
