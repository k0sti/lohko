"""The two things that the studio can do for others, such as an app or an AI: `picture` makes a picture of one thing from
words, or after another picture, and `models` makes models of cells from pictures. All on this computer.

    python make.py picture OUT.png WORDS [--old FILE] [--seed N] [--style simple] [--tries N]
    python make.py model PICTURE.png METRES FOLDER [--words WORDS]

`just studio-picture` and `just studio-model` call these."""

import argparse, json, os, random, re, shutil, subprocess, tempfile, time, tomllib
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import draw, export, games, painter

HERE = Path(__file__).parent
# Pixal3D with its weights and its own Python, as studio/README.md tells.
HOME = Path(os.environ.get("LOHKO_PIXAL3D", Path.home() / "work/lohko-research-pixal3d"))
MAKER = {"model": "TencentARC/Pixal3D", "licence": "MIT", "where": "this computer"}
# Loading takes 100 s and a shape up to 160.
MINUTES = 5


def picture(words, old=None, seed=None, style="simple", back=None):
    """One thing by itself with a clear background. `old` is a picture to go by. Gives the picture and what made it."""
    seed = random.randrange(2**31) if seed is None else seed
    _, clear, prompt, back, seconds = painter.alone(words, old, seed, back, style)
    return clear, {"words": words, "maker": painter.MAKER, "prompt": prompt, "seed": seed, "steps": painter.STEPS, "background": back, "style": style, "seconds": seconds}


def run(args, minutes, **more):
    env = {k: v for k, v in os.environ.items() if k != "VIRTUAL_ENV"} | more
    line = 'cd "$0" && . ./env.sh && exec venv/bin/python -W ignore "$@"'
    done = subprocess.run(["bash", "-c", line, HOME, *map(str, args)], capture_output=True, text=True, timeout=minutes * 60, env=env)
    return done.returncode, done.stdout, done.stderr


def models(wanted, to, keep=None):
    """Makes many at once, since loading takes longer than a shape. Each of `wanted` has name, picture (a file), high (metres),
    words and maybe `by` and `made` (what `picture` told). Gives the folder of each, or what went wrong.
    `keep` is a folder for the raw shapes, 100 to 200 MB each, to make cells of them again without the card."""
    names = [w["name"] for w in wanted]
    if bad := [n for n in names if not re.fullmatch(r"[a-z0-9][a-z0-9-]*", n)] or len(set(names)) < len(names):
        raise ValueError(f"Names have small letters, digits and hyphens, and each only once: {bad}")
    if not (HOME / "venv/bin/python").exists():
        raise RuntimeError(f"Pixal3D is not in {HOME}: see studio/README.md")
    begun = time.time()
    with tempfile.TemporaryDirectory(prefix="lohko-shapes-") as at:
        at = Path(at)
        for w in wanted:
            shutil.copy(w["picture"], at / f"{w['name']}.png")
        # A painter in this program gives the card back first.
        painter.free()
        with painter.take_card():
            _, said, wrong = run([HERE / "shape/generate.py", "Pixal3D", "NAF", "models", "naf_release.pth", at, *(at / f"{n}.png" for n in names)], 4 + MINUTES * len(names))
        # What each took of the card, with its part of the loading: for a price.
        share = round((time.time() - begun) / len(wanted), 1)
        def finish(w):
            shape = at / f"{w['name']}.npz"
            if not shape.exists():
                return RuntimeError(f"No shape was made: {wrong.strip().splitlines()[-1][:300] if wrong.strip() else said[-300:]}")
            try:
                return to_cells({**w, "seconds": share}, at, Path(to))
            except (ValueError, RuntimeError, OSError, subprocess.TimeoutExpired) as error:
                return error
            finally:
                if keep:
                    Path(keep).mkdir(parents=True, exist_ok=True)
                    shutil.move(shape, keep)
                    shutil.copy(shape.with_suffix(".seen.png"), keep)
                else:
                    shape.unlink()
        # Cells need the processor and up to 6 GB for each, not the card.
        with ThreadPoolExecutor(3) as some:
            out = dict(zip(names, some.map(finish, wanted)))
    return out


def to_cells(w, at, to):
    name = w["name"]
    asked = at / f"{name}-asked"
    asked.mkdir()
    (asked / "about.toml").write_text(f"thing = {json.dumps(name)}\n[words]\ntext = {json.dumps(w['words'], ensure_ascii=False)}\n[metres]\nhigh = {float(w['high'])}\n")
    code, said, wrong = run([HERE / "shape/cells.py", asked, at / f"{name}.npz", at / "made" / name], 20)
    if code:
        raise RuntimeError(f"No cells were made: {wrong.strip()[-400:]}")
    made = tomllib.loads((at / "made" / name / "about.toml").read_text())
    rows = export.read(at / "made" / name / "cells.csv.gz")

    def write(into):
        shutil.copy(at / "made" / name / "cells.csv.gz", into)
        shutil.copy(at / f"{name}.png", into / "cutout.png")
        colours = {m["number"]: m["srgb"] for m in made["materials"]}
        shades = [colours[i] for i in range(len(colours))]
        draw.draw(rows, shades).save(into / "drawn.png")
        # The same from behind: what the picture doesn't show is made up.
        turned = rows.copy()
        turned[:, 0], turned[:, 2] = -rows[:, 0] - 1, -rows[:, 2] - 1
        draw.draw(turned, shades).save(into / "behind.png")
        about = {"format": export.FORMAT, "what": "model", "group": f"thing-{w.get('group', name)}", "source": "made from a picture",
                 "made": time.strftime("%Y-%m-%dT%H:%M:%S%z"), "taught": "undecided", "thing": name,
                 "words": export.said(w["words"], w.get("by")), "picked": export.verdict(None), "maker": {**MAKER, "seconds": w["seconds"]},
                 "metres": {"high": float(w["high"]), "from": "who asked"}, "cells": made["cells"], "materials": made["materials"]}
        return {**about, "picture": {k: w["made"][k] for k in ("prompt", "seed", "steps", "background", "style")} | {"painter": w["made"]["maker"]["model"]}} if w.get("made") else about
    export.put(to, name, write)
    # The same as a file for an app: models/NAME.koto with data/materials/NAME.toml, on a node with this scale.
    about, _, koto, materials = games.file_of(to / name)
    own = {m: f"{name}-{m}" for m in materials}
    for old, new in own.items():
        koto = koto.replace(f"'{old}'", f"'{new}'")
    (to / name / "model.koto").write_text(koto)
    (to / name / "materials.toml").write_text("".join(games.line(own[m], what) for m, what in materials.items()))
    (to / name / "node.json").write_text(json.dumps({"model.name": name, "node.scale": games.scale_of(about)}) + "\n")
    return to / name


if __name__ == "__main__":
    ask = argparse.ArgumentParser(description="Pictures from words, and models from pictures")
    what = ask.add_subparsers(dest="what", required=True)
    p = what.add_parser("picture")
    p.add_argument("out", type=Path); p.add_argument("words"); p.add_argument("--old", type=Path); p.add_argument("--seed", type=int)
    p.add_argument("--style", default="simple")
    # Several while it is loaded: OUT.png, OUT-2.png and so on, with the seeds after the first.
    p.add_argument("--tries", type=int, default=1)
    m = what.add_parser("model")
    m.add_argument("picture", type=Path); m.add_argument("metres", type=float); m.add_argument("folder", type=Path); m.add_argument("--words")
    given = ask.parse_args()
    if given.what == "picture":
        from PIL import Image, ImageOps
        old = ImageOps.exif_transpose(Image.open(given.old)) if given.old else None
        first = random.randrange(2**31) if given.seed is None else given.seed
        made, wrong = 0, None
        for i in range(given.tries):
            out = given.out.with_stem(f"{given.out.stem}-{i + 1}") if i else given.out
            try:
                image, told = picture(given.words, old, first + i, given.style)
            except RuntimeError as error:
                wrong = error
                print(f"{out}: {error}")
                continue
            image.save(out)
            made += 1
            out.with_suffix(".json").write_text(json.dumps(told, indent=1, ensure_ascii=False) + "\n")
            print(f"{out}, in {told['seconds']} s with seed {told['seed']}")
        if not made:
            raise SystemExit(str(wrong))
    else:
        name = re.sub(r"[^a-z0-9]+", "-", given.picture.stem.lower()).strip("-")
        told = given.picture.with_suffix(".json")
        told = json.loads(told.read_text()) if told.exists() else None
        result = models([{"name": name, "picture": given.picture, "high": given.metres, "words": given.words or (told or {}).get("words", name), "made": told}], given.folder)[name]
        if isinstance(result, Exception):
            raise SystemExit(str(result))
        print(result)
