"""Makes examples of single things from a list, without a round: `just studio-things LIST FOLDER`. A thing
with `app` and `model` is a Koto model, whose cells are known. The others are painted from words."""

import json, random, subprocess, sys, tempfile, time, tomllib
from pathlib import Path

import export, rounds


def known(thing, at, home):
    app = (home / thing["app"]).resolve()
    out = at / "cells.json"
    done = subprocess.run([rounds.ENGINE / "target/release/lohko-app", app, "--cells", out, "--model", thing["model"]], capture_output=True, text=True, timeout=90)
    if done.returncode:
        raise ValueError(done.stderr.strip()[:1000])
    all = json.loads(out.read_text())
    out.unlink()
    source = app / f"models/{thing['model']}.koto"
    (at / "model.koto").write_text(source.read_text())
    commit = subprocess.run(["git", "log", "-1", "--format=%H", "--", source], cwd=app, capture_output=True, text=True).stdout.strip()
    return {"source": f"the model {thing['model']} of the app {app.name}", "commit": commit or None, "maker": thing["maker"], **export.of_cells(all, 1 / all["metre"], at)}


def style(thing):
    return "real" if thing.get("real") else thing.get("style", "simple")


def painted(thing, at):
    import painter
    seed = thing.get("seed", random.randrange(2**31))
    out, clear, prompt, back, _ = painter.alone(thing["words"], None, seed, thing.get("back"), style(thing))
    out.save(at / "picture.png")
    clear.save(at / "cutout.png")
    return {"source": "painted from words", "maker": painter.MAKER, "metres": {"high": thing["high"], "from": "a guess of who wrote the list"},
            "picture": {"prompt": prompt, "seed": seed, "steps": painter.STEPS, "background": back, "style": style(thing)}}


def make(list, to):
    given = tomllib.loads(Path(list).read_text())
    for name, thing in given["things"].items():
        begun = time.time()
        what = "model" if "model" in thing else "alone"

        def write(at):
            about = known(thing, at, Path(list).resolve().parent) if what == "model" else painted(thing, at)
            head = {"format": export.FORMAT, "what": what, "group": f"thing-{thing.get('group', name)}", "source": about.pop("source"), "commit": about.pop("commit", None), "engine": rounds.commit(),
                    "made": time.strftime("%Y-%m-%dT%H:%M:%S%z"), "taught": "undecided", "thing": name}
            return {**head, "words": export.said(thing["words"], given["by"]), "picked": export.verdict(None), **about}
        try:
            export.put(Path(to), f"thing-{name}", write)
            print(f"thing-{name}  {time.time() - begun:.0f} s", flush=True)
        except Exception as error:
            print(f"thing-{name} is left out: {error}", flush=True)


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit("python things.py LIST FOLDER")
    make(*sys.argv[1:])
