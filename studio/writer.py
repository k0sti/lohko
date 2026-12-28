"""Has Claude write a Koto model of something in a painted picture, by the `claude` command of this
computer and with the account that it is signed in with. It gets the two pictures and the guide, and
has no tools: it only answers."""

import base64, io, json, os, re, subprocess, tempfile, tomllib

import rounds

TRIES = 3
SHAPES = """
More shapes than the page tells of:
- `m.limb from, to, radius, other, material`: a round bar that is thicker at one end.
- `m.blend 3, || ...`: round shapes in it that are nearer than 3 voxels flow into each other.
- `m.fine 2, || ...`: what is in it is made of voxels half as long. For small details only.
- `m.chance 'word'`: a number from 0 to 1 that is always the same for that word.
"""
RULES = """
You make models for Lohko, an engine whose things are made of voxels. You get a painted picture, with
a box around one thing in it, and that thing cut out and enlarged. Write a model that looks like it,
in Lohko's own way: clear large forms, few and well chosen details, true proportions and colours.

- Answer with one ```koto block that has `export make = |m|`, and nothing that isn't needed. Before it,
  say in at most three short sentences what the thing is and how its sides are that nobody sees.
- Koto 0.16: indentation of two spaces, `||` begins a function without arguments, a function sees only
  names defined above it, ranges are `0..8`, no semicolons, `x % 2`, `(angle).sin()` in radians.
  Tuples in calls stand in brackets: `m.box (0, 0, 0), (4, 6, 4), 'stone'`. There is no `import`.
- It stands on y = 0 around x = 0 and z = 0, and its front, which the picture shows, looks to +z.
- Keep to the size that you are told, in voxels. No part may be wider or taller than 250 voxels.
- Nothing is thinner than one voxel. Walls that one sees through a door are at least two.
- Name materials as text. Those that are there are listed below. If none fits, add up to eight of your own
  in a second block, ```toml, as `mossy-roof = { colour = "#6f7d3a", pattern = "plate", spread = 0.1 }`.
  Patterns are plate, grain, rock, brick, weave and plain. `glows = true` shines, `clear = 0.6` is glass.
  Names of your own must not be in the list.
- Don't use m.material, m.accent, m.figure or `clips`. Slow movements such as m.spin are welcome
  where the thing moves in the world, like a mill or a flame.
- Make all sides, also those that the picture doesn't show. No ground under it, and nothing of what is around.
- Loops are good for what repeats. Keep it under 150 lines and 1,500 shapes.
"""
EXAMPLES = ["../app/tests/apps/looks/models/well.koto", "../app/tests/apps/looks/models/cat.koto",
            "../app/tests/apps/looks/models/bench.koto", "../app/tests/apps/looks/models/barrel.koto"]


def guide():
    page = tomllib.loads((rounds.ENGINE / "web/site/app/data/pages/models.toml").read_text())["text"]
    page = page[page.index("## Shapes"):page.index("## What you can rely on")]
    materials = (rounds.HERE / "place/data/materials.toml").read_text()
    examples = "\n".join(f"```koto\n{(rounds.HERE / e).read_text()}```" for e in EXAMPLES)
    examples = re.sub(r"m\.material|m\.accent", "'planks'", examples)
    return f"{RULES}\n{page}\n{SHAPES}\n## Materials\n\n```toml\n{materials}```\n\n## Models that work\n\n{examples}\n"


def picture(image):
    data = io.BytesIO()
    image.convert("RGB").save(data, "PNG")
    return {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": base64.b64encode(data.getvalue()).decode()}}


def ask(content):
    """One question, and the answer with what gave it."""
    line = json.dumps({"type": "user", "message": {"role": "user", "content": content}}) + "\n"
    # Of a session that this may run in, it should know nothing.
    env = {k: v for k, v in os.environ.items() if not k.startswith("CLAUDE") and k != "LD_LIBRARY_PATH"}
    with tempfile.TemporaryDirectory(prefix="lohko-studio-") as at:
        system = f"{at}/guide.md"
        with open(system, "w") as f:
            f.write(guide())
        out = subprocess.run(
            ["claude", "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--tools", "",
             "--strict-mcp-config", "--setting-sources", "", "--no-session-persistence", "--system-prompt-file", system],
            input=line, capture_output=True, text=True, timeout=600, cwd=at, env=env)
    results = [json.loads(l) for l in out.stdout.splitlines() if l.startswith("{")]
    result = next((r for r in results if r.get("type") == "result"), None)
    if not result or result.get("is_error"):
        raise RuntimeError(f"Claude gave no answer: {(result or {}).get('result') or out.stderr[-500:] or out.returncode}")
    return result["result"], {"model": ", ".join(result.get("modelUsage", {})), "where": "Anthropic, by the claude command", "licence": "Anthropic's terms"}


def parts(answer):
    def block(kind):
        found = re.findall(rf"```{kind}[^\n]*\n(.*?)```", answer, re.S)
        return found[-1].strip() + "\n" if found else ""
    return block("koto"), block("toml"), answer.split("```")[0].strip()


def write(view, others, thing, content):
    """Asks until the engine can make it, at most three times. `thing` has its name and place, and gets
    its koto and materials. Gives what was said, who said it, and the faults on the way."""
    faults = []
    for _ in range(TRIES):
        answer, maker = ask(content)
        koto, materials, said = parts(answer)
        if not koto:
            fault = "There was no ```koto block in the answer."
        else:
            thing = {**thing, "koto": koto, "materials": materials}
            fault = rounds.check(view, [*others, thing])
        if not fault:
            return thing, said, maker, faults
        faults.append(fault)
        content = [*content, {"type": "text", "text": f"You answered:\n\n{answer}\n\nThe engine says:\n\n{fault}\n\nAnswer again with the whole model, corrected."}]
    raise RuntimeError(f"No model that works after {TRIES} tries. The engine said: {faults[-1]}")
