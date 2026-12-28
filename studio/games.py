"""Puts a model of a round into a game: its file, the materials it needs, and a place in the game's
library if it has one. It only adds, and takes all back if the game doesn't open with it."""

import hashlib, json, os, re, subprocess, textwrap, tomllib
from pathlib import Path

import rounds

GAMES = Path(os.environ.get("LOHKO_GAMES", rounds.ENGINE.parent / "lohko-games"))
NOTE = "# Made in the Lohko studio, round {round}, from a painting.\n"


def names():
    """The games that are there. Kits have no app.toml."""
    return sorted(p.parent.name for p in GAMES.glob("*/app.toml"))


def used(koto, materials):
    """The materials that a model names."""
    texts = {a or b for a, b in re.findall(r"'([^'\n]*)'|\"([^\"\n]*)\"", koto)}
    return {name: what for name, what in materials.items() if name in texts}


def line(name, what):
    value = lambda v: json.dumps(v, ensure_ascii=False)
    return f"{name} = {{ {', '.join(f'{k} = {value(v)}' for k, v in what.items())} }}\n"


def materials_of(game, but=None):
    found = {}
    for path in [game / "data/materials.toml", *sorted((game / "data/materials").glob("*.toml"))]:
        if path.exists() and path != game / f"data/materials/{but}.toml":
            found |= tomllib.loads(path.read_text())
    return found


def opens(game):
    """What the engine says of a game, or nothing."""
    out = subprocess.run([rounds.ENGINE / "target/release/lohko-app", game, "--steps", "2"], capture_output=True, text=True, timeout=90)
    return out.stderr.strip()[:1500] or "It doesn't open" if out.returncode else ""


def shelf(game, name, title, size):
    """The files of a library as lohko-decor has it, with one more thing in the group Studio."""
    kinds, library = game / "data/kinds.toml", game / "data/library.toml"
    if not (kinds.exists() and library.exists()):
        return {}
    text = library.read_text()
    kind = f"[{name}]\ntitle = {json.dumps(title, ensure_ascii=False)}\nsize = {json.dumps(size)}\nsolid = true\n"
    if name in tomllib.loads(kinds.read_text()):
        # An older version is there. Only its size changes, since more may have been said of it.
        own = re.compile(rf"^(\[{re.escape(name)}\]\n(?:(?!\[).*\n)*?size = )[^\n]*", re.M)
        return {kinds: own.sub(lambda m: m[1] + json.dumps(size), kinds.read_text(), count=1)}
    row = re.search(r'^( *\{ title = "Studio", kinds = \[[^\]\n]*)(\] \},)$', text, re.M)
    if row:
        text = f"{text[:row.end(1)]}, {json.dumps(name)}{text[row.start(2):]}"
    else:
        # The last group, as the library opens with the first.
        text, count = re.subn(r"^(groups = \[\n(?: .*\n)*)\]", lambda m: f'{m[1]}  {{ title = "Studio", kinds = [{json.dumps(name)}] }},\n]', text, count=1, flags=re.M)
        if not count:
            return {}
    return {kinds: kinds.read_text().rstrip("\n") + "\n\n" + kind, library: text}


digest = lambda text: hashlib.sha256(text.encode()).hexdigest()


def before(model, game):
    """The name under which an older version is in a game, if nobody has changed its file there."""
    for one in reversed(model.get("games", [])):
        path = game / f"models/{one['name']}.koto"
        if one["game"] == game.name and path.exists() and digest(path.read_text()) == one["digest"]:
            return one["name"]


def put(round, model, name):
    """Gives what to tell the person."""
    if name not in names():
        raise ValueError(f"There is no game {name} in {GAMES}")
    game, thing, scale = GAMES / name, rounds.thing(round, model), model["stand"]["scale"]
    if fault := opens(game):
        raise ValueError(f"{name} doesn't open even without the model: {fault}")
    old = before(model, game)
    # Materials of the older version go with it.
    there, own = materials_of(game, old), model["name"]
    taken = lambda n: any((game / p).exists() for p in (f"models/{n}.koto", f"data/materials/{n}.toml"))
    kinds = tomllib.loads((game / "data/kinds.toml").read_text()) if (game / "data/kinds.toml").exists() else {}
    own = old or next(n for n in [own, *(f"{own}-{i}" for i in range(2, 999))] if not taken(n) and n not in kinds)
    koto, lines = thing["koto"], ""
    studio = tomllib.loads((rounds.HERE / "place/data/materials.toml").read_text()) | tomllib.loads(thing["materials"])
    for material, what in used(koto, studio).items():
        if there.get(material) == what:
            continue
        # The game has another one of that name.
        new = material if material not in there else f"{own}-{material}"
        if new != material:
            koto = re.sub(rf"(['\"]){re.escape(material)}\1", lambda m: f"{m[1]}{new}{m[1]}", koto)
        lines += line(new, what)
    import export
    rows = export.rows_of(export.runs_of(round["view"], thing)["runs"])[:, :3]
    # The library puts things around their middle. It knows no scale.
    half = abs(rows).max(0) + 1
    size = [float(half[0] * 2 / rounds.VOXELS), float((rows[:, 1].max() + 1) / rounds.VOXELS), float(half[2] * 2 / rounds.VOXELS)]
    title = re.sub(r"^(an?|the) ", "", model["words"], flags=re.I)
    title = textwrap.shorten(title[:1].upper() + title[1:], 24, placeholder="")
    note = NOTE.format(round=round["id"])
    files = {game / f"models/{own}.koto": note + koto, **shelf(game, own, title, size)}
    if lines:
        files[game / f"data/materials/{own}.toml"] = note + lines
    elif old:
        files[game / f"data/materials/{own}.toml"] = note
    was = {path: path.read_text() if path.exists() else None for path in files}
    fault = "It was not tried"
    try:
        for path, text in files.items():
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text)
        fault = opens(game)
    finally:
        if fault:
            for path, text in was.items():
                path.unlink(missing_ok=True) if text is None else path.write_text(text)
    if fault:
        raise ValueError(f"{name} doesn't open with it, so it was taken out again: {fault}")
    listed = game / "data/kinds.toml" in files
    how = "It is in the library there, under Studio." if listed else f"Nothing shows it yet: give a node `model.name = \"{own}\"`" + (f" and `node.scale = {scale}`." if scale > 1 else ".")
    if listed and scale > 1:
        how += f" There it is 1/{scale} as large as in the painting."
    return {"game": name, "name": own, "files": [str(p.relative_to(GAMES)) for p in files], "how": how, "digest": digest(note + koto)}
