"""Quick tests, without a graphics card or an account: python -m unittest test"""

import csv, fcntl, gzip, json, subprocess, tempfile, tomllib, unittest
from pathlib import Path
from unittest.mock import patch

import numpy as np
from PIL import Image, ImageDraw

import draw, export, games, make, painter, rounds, shapes, writer

VIEW = {"seed": 6, "hour": 9.5, "fov": 50, "eye": {"place": [0, 40, 0], "around": 30, "tilt": -20}}


class Studio(unittest.TestCase):
    def test_rays_are_those_of_the_app(self):
        """The page measures depths in Koto, and the server finds places by them in Python."""
        script = (rounds.HERE / "place/scripts/eye.koto").read_text()
        self.assertIn(f"wide, high = {rounds.WIDE}, {rounds.HIGH}\n", script)
        view = {**VIEW, "eye": {**VIEW["eye"], "place": [0, 60, 0]}}
        files = rounds.texts(view, [])
        files["scripts/eye.koto"] = script + "\nexport on_joined = |me, msg|\n  me.set 'way', along(me, 0.2, 0.7)\n"
        files["scripts/app.koto"] += "\nexport on_join = |me, msg| me.find('eye').send 'joined'\n"
        with tempfile.TemporaryDirectory() as around:
            for path, text in files.items():
                (Path(around) / "app" / path).parent.mkdir(parents=True, exist_ok=True)
                (Path(around) / "app" / path).write_text(text)
            out = subprocess.run([rounds.ENGINE / "target/release/lohko-app", Path(around) / "app", "--join", "1", "--steps", "3"], capture_output=True, text=True, timeout=60)
        self.assertEqual(out.stderr, "")
        eye = next(n for n in json.loads(out.stdout)["down"] if n["name"] == "eye")
        for a, b in zip(eye["properties"]["way"], rounds.along(view, 0.2, 0.7)):
            self.assertAlmostEqual(a, b, places=5)

    def test_a_box_becomes_a_place(self):
        flat = {**VIEW, "eye": {"place": [0, 2, 0], "around": 0, "tilt": 0}, "depths": [10.0] * (rounds.WIDE * rounds.HIGH)}
        stand = rounds.stand(flat, [0.45, 0.3, 0.55, 0.6])
        self.assertAlmostEqual(stand["place"][0], 0, places=2)
        self.assertLess(stand["place"][2], -9.9)
        self.assertEqual(abs(stand["turn"]), 180, "its front, -z of the node, looks back at the eye")
        self.assertAlmostEqual(stand["metres"][1], 0.3 * 2 * 10 * 0.4663, places=1)
        self.assertEqual(stand["scale"], 1)
        large = rounds.stand({**flat, "depths": [200.0] * (rounds.WIDE * rounds.HIGH)}, [0.4, 0, 0.6, 0.6])
        self.assertLessEqual(max(large["voxels"]), rounds.MOST)
        self.assertGreater(large["scale"], 1)
        with self.assertRaises(ValueError):
            rounds.stand({**flat, "depths": [0] * (rounds.WIDE * rounds.HIGH)}, [0.4, 0, 0.6, 0.6])

    def test_the_engine_checks_models(self):
        thing = {"name": "hut", "place": [0, 40, -5], "turn": 0, "scale": 2, "materials": "odd = { colour = \"#112233\" }\n"}
        good = {**thing, "koto": "export make = |m| m.box (0, 0, 0), (8, 8, 8), 'odd'\n"}
        self.assertEqual(rounds.check(VIEW, [good]), "")
        self.assertIn("nowhere", rounds.check(VIEW, [{**good, "koto": "export make = |m| m.box (0, 0, 0), (8, 8, 8), 'nowhere'\n"}]))

    def test_answers_are_taken_apart(self):
        koto, toml, said = writer.parts("A hut.\n```koto\na\n```\nand\n```toml\nb\n```")
        self.assertEqual((koto, toml, said), ("a\n", "b\n", "A hut."))
        self.assertIn("m.lump", writer.guide())

    def test_ids_stay_in_the_folder(self):
        for id in ("..", "../x", "20261228-180546-25955", ""):
            with self.assertRaises(KeyError):
                rounds.folder(id)

    def round(self, at, koto, materials="", verdict="picked"):
        """A round with one model, as the server keeps it."""
        id = "20260101-000000-0000"
        (at / id / "models").mkdir(parents=True)
        for file in ("view.png", "painted-1.png", "thing-hut.png", "seen-hut-v1.png"):
            Image.new("RGB", (32, 18)).save(at / id / file)
        (at / id / "models/hut-v1.koto").write_text(koto)
        if materials:
            (at / id / "models/hut-v1.toml").write_text(materials)
        maker = {"model": "someone", "licence": "theirs", "where": "there"}
        stand = {"place": [0, 40, -5], "turn": 0, "scale": 2, "metres": [0.5, 0.5], "voxels": [8, 8]}
        version = {"file": "hut-v1", "words": "a \"hut\"", "said": "", "maker": maker, "faults": [], "seconds": 1, "seen": "seen-hut-v1.png"}
        round = {"id": id, "group": "20250101-000000-0000", "made": "2026-01-01T00:00:00+0000", "engine": None, "view": VIEW, "things": [],
                 "pictures": [{"file": "painted-1.png", "words": "a hut", "prompt": "a hut.", "from": ["view.png"], "mask": None, "seed": 1, "steps": 4, "maker": maker, "seconds": 1, "verdict": "rejected", "judged_by": "agent"}],
                 "models": [{"name": "hut", "words": "a \"hut\"", "picture": "painted-1.png", "box": [0, 0, 1, 1], "cut": "thing-hut.png", "stand": stand, "versions": [version], "verdict": verdict}]}
        (at / id / "round.json").write_text(json.dumps(round))
        return round

    def test_a_round_becomes_examples(self):
        koto = "export make = |m|\n  m.box (0, 0, 0), (6, 6, 6), 'stone'\n  m.cut ||\n    m.box (0, 2, 0), (2, 2, 2), 'stone'\n  m.box (0, 6, 0), (2, 1, 2), 'pine-needles'\n"
        with tempfile.TemporaryDirectory() as around, patch.object(rounds, "ROUNDS", Path(around) / "rounds"):
            round = self.round(rounds.ROUNDS, koto, "pine-needles = { colour = \"#112233\" }\n")
            out = Path(around) / "out"
            for _ in range(2):
                self.assertEqual(export.export(out, tell=lambda _: None), 2)
            self.assertEqual(sorted(p.name for p in out.iterdir()), [f"{round['id']}-hut-v1", f"{round['id']}-painting-1"])
            painted, about = (tomllib.loads((out / f"{round['id']}-{n}/about.toml").read_text()) for n in ("painting-1", "hut-v1"))
            with gzip.open(out / f"{round['id']}-hut-v1/cells.csv.gz", "rt") as file:
                rows = list(csv.DictReader(file))
        self.assertEqual({painted["group"], about["group"]}, {round["group"]})
        self.assertEqual((painted["picked"], painted["words"]["maker"]), ({"verdict": "rejected", "maker": "agent"}, "not known"))
        self.assertEqual((about["words"]["text"], about["maker"]["model"]), ('a "hut"', "someone"))
        cells = about["cells"]
        self.assertEqual((cells["metres"], cells["count"], cells["enclosed_empty"]), (2 / 32, 6 ** 3 - 8 + 4, 8))
        self.assertEqual((cells["low"], cells["high"]), ([-3, 0, -3], [3, 7, 3]))
        self.assertEqual({m["name"]: m["kind"] for m in about["materials"]}, {"stone": "solid", "pine-needles": "leaves"})
        top = [r for r in rows if r["y"] == "6"]
        self.assertEqual((len(rows), len(top), {about["materials"][int(r["material"])]["name"] for r in top}), (cells["count"], 4, {"pine-needles"}))

    def test_a_model_goes_into_a_game_or_leaves_it_as_it_was(self):
        koto = "export make = |m|\n  m.box (0, 0, 0), (6, 6, 6), 'stone'\n  m.box (0, 6, 0), (2, 1, 2), 'gold'\n"
        gold = tomllib.loads((rounds.HERE / "place/data/materials.toml").read_text())["gold"]
        with tempfile.TemporaryDirectory() as around, patch.object(rounds, "ROUNDS", Path(around) / "rounds"), patch.object(games, "GAMES", Path(around) / "games"):
            round = self.round(rounds.ROUNDS, koto)
            game = games.GAMES / "yard"
            for path, text in rounds.texts(VIEW, []).items():
                (game / path).parent.mkdir(parents=True, exist_ok=True)
                (game / path).write_text(text)
            (game / "data/materials.toml").write_text(games.line("gold", gold) + "stone = { colour = \"#ff0000\" }\n")
            (game / "data/kinds.toml").write_text("[sofa]\ntitle = \"Sofa\"\n")
            (game / "data/library.toml").write_text("groups = [\n  { title = \"Seats\", kinds = [\"sofa\"] },\n]\n")
            state = lambda: {p.relative_to(game): p.read_text() for p in game.rglob("*") if p.is_file()}
            self.assertEqual(games.names(), ["yard"])
            first, second = (games.put(round, round["models"][0], "yard") for _ in range(2))
            self.assertEqual((first["name"], second["name"]), ("hut", "hut-2"))
            self.assertIn("'hut-stone'", (game / "models/hut.koto").read_text())
            self.assertEqual(list(tomllib.loads((game / "data/materials/hut.toml").read_text())), ["hut-stone"], "gold is the same there")
            self.assertEqual(tomllib.loads((game / "data/library.toml").read_text())["groups"][-1], {"title": "Studio", "kinds": ["hut", "hut-2"]})
            self.assertEqual(tomllib.loads((game / "data/kinds.toml").read_text())["hut"]["size"], [0.25, 7 / 32, 0.25])
            # A new version takes the place of the old one, unless someone has changed that.
            model = {**round["models"][0], "games": [first]}
            (rounds.ROUNDS / round["id"] / "models/hut-v1.koto").write_text("export make = |m| m.box (0, 0, 0), (8, 8, 8), 'gold'\n")
            again = games.put(round, model, "yard")
            self.assertEqual((again["name"], tomllib.loads((game / "data/kinds.toml").read_text())["hut"]["size"][1]), ("hut", 8 / 32))
            self.assertEqual(tomllib.loads((game / "data/materials/hut.toml").read_text()), {})
            (game / "models/hut.koto").write_text((game / "models/hut.koto").read_text() + "# mine\n")
            self.assertEqual(games.put(round, {**model, "games": [again]}, "yard")["name"], "hut-3")
            # The same by way of an example, with cells instead of a script.
            (rounds.ROUNDS / round["id"] / "models/hut-v1.koto").write_text(koto)
            export.export(Path(around) / "out", tell=lambda _: None)
            taken = games.take(Path(around) / "out" / f"{round['id']}-hut-v1", "yard")
            self.assertEqual(taken["name"], "hut-4")
            rows = lambda n: sorted(json.loads(subprocess.run([rounds.ENGINE / "target/release/lohko-app", game, "--cells", "/dev/stdout", "--model", n], capture_output=True, text=True).stdout)["runs"])
            self.assertEqual([r[:4] for r in rows("hut-4")], [r[:4] for r in rows("hut-2")])
            with self.assertRaisesRegex(ValueError, "no cells"):
                games.take(Path(around) / "out" / f"{round['id']}-painting-1", "yard")
            before = state()
            with patch.object(games, "opens", side_effect=["", "something is odd"]), self.assertRaisesRegex(ValueError, "odd"):
                games.put(round, round["models"][0], "yard")
            self.assertEqual(state(), before)

    def test_cells_become_as_few_boxes_as_they_can(self):
        rows = np.array([[x, y, z, int(y > 2)] for x in range(-90, 90) for y in range(4) for z in range(5)])
        self.assertEqual(len(shapes.boxes(rows)), 2 * 3)
        text, count = shapes.koto(rows, ["stone", "gold"])
        self.assertEqual((count, text.count("fill m, ")), (6, 2))
        for bad, why in ((np.array([[0, 0, 0, 0], [0, 300, 0, 0]]), "larger cells"), (np.argwhere(np.indices((40, 40, 40)).sum(0) % 2 == 0), "calmer")):
            with self.assertRaisesRegex(ValueError, why):
                shapes.koto(np.c_[bad[:, :3], bad[:, 0] * 0], ["stone"])

    def test_cells_are_drawn_from_the_front_corner(self):
        rows = np.array([[x, y, z, int(z == 3)] for x in range(4) for y in range(4) for z in range(4)])
        drawn = np.asarray(draw.draw(rows, ["#0000ff", "#ff0000"]))
        high, wide = (np.flatnonzero((drawn[..., 3] > 128).any(axis)) for axis in (1, 0))
        self.assertAlmostEqual(max(np.ptp(high), np.ptp(wide)) / draw.SIZE, draw.FILL, places=2)
        red = drawn[..., 0] > 100
        self.assertLess(np.flatnonzero(red.any(0)).mean(), 512, "the front is on the left")
        self.assertEqual((drawn[512, 512, 3], drawn[0, 0, 3]), (255, 0))

    def test_a_small_thing_is_made_larger(self):
        small = Image.new("RGBA", (100, 100))
        small.paste((9, 9, 9, 255), (40, 30, 60, 70))
        self.assertEqual(painter.fit(small).getchannel("A").point(lambda n: 255 * (n > 128)).getbbox(), (30, 10, 70, 90))
        small.paste((9, 9, 9, 255), (0, 30, 60, 70))
        with self.assertRaises(RuntimeError):
            painter.fit(small)

    def test_a_shadow_goes_and_dark_parts_stay(self):
        image = Image.new("RGB", (200, 200), "#0d3cf0")
        pen = ImageDraw.Draw(image)
        pen.ellipse((40, 150, 190, 185), fill="#04134d")
        pen.rectangle((60, 40, 140, 170), fill="#a08060")
        pen.rectangle((60, 150, 140, 165), fill="#14192d")
        clear = np.asarray(painter.key(image))[..., 3]
        self.assertEqual(clear[168, 175], 0)
        self.assertEqual(clear[158, 100], 255)

    def test_the_background_leaves_no_light_and_no_line(self):
        a = np.zeros((256, 256, 3), np.uint8)
        a[:] = (10, 40, 250)
        a[60:200, 60:200] = (150, 150, 150)
        a[130:200, 60:130] = (80, 107, 134)   # grey stone in blue light
        a[60:100, 60:200] = (60, 160, 50)
        a[215:218, 70:180] = (30, 30, 30)     # what is left of the rim of a shadow
        out = np.asarray(painter.key(Image.fromarray(a))).astype(int)
        self.assertEqual(out[216, 100, 3], 0)
        self.assertEqual(out[150, 80, 3], 255)
        self.assertLess(np.ptp(out[150, 80, :3]), 12)
        self.assertEqual(out[80, 100, :3].tolist(), [60, 160, 50])
        self.assertIn("wood", painter.matter("A wooden cart"))
        self.assertEqual(painter.matter("A red woodpecker"), "")
        self.assertEqual(painter.backdrop_for("A blue boat"), "magenta")
        self.assertEqual(painter.backdrop_for("A bluebell"), "bright blue")

    def test_a_picture_becomes_a_model_file(self):
        """All but the two programs of Pixal3D, which need its weights."""
        def run(args, minutes):
            if args[0].name == "generate.py":
                for picture in args[6:]:
                    if picture.stem != "bad":
                        picture.with_suffix(".npz").write_bytes(b"")
                return 0, "", "it broke"
            out = args[3]
            out.mkdir(parents=True)
            with gzip.open(out / "cells.csv.gz", "wt") as file:
                file.write("x,y,z,material\n0,0,0,0\n0,1,0,1\n")
            (out / "about.toml").write_text('''[cells]
file = "cells.csv.gz"
metres = 0.0625
front = "+z"
[[materials]]
number = 0
name = "shade-0"
srgb = "#102030"
[[materials]]
number = 1
name = "shade-1"
srgb = "#405060"
''')
            return 0, "", ""
        with tempfile.TemporaryDirectory() as at, patch.object(make, "run", run), patch.object(make, "HOME", Path(at)), patch.object(painter, "CARD", Path(at) / "card"):
            at = Path(at)
            (at / "venv/bin").mkdir(parents=True)
            (at / "venv/bin/python").touch()
            Image.new("RGBA", (9, 9)).save(at / "p.png")
            ask = lambda name: {"name": name, "picture": at / "p.png", "high": 2, "words": 'A "good" post'}
            out = make.models([ask("post"), ask("bad")], at / "out")
            self.assertIn("it broke", str(out["bad"]))
            self.assertIn("'post-shade-1'", (out["post"] / "model.koto").read_text())
            self.assertEqual(sorted(tomllib.loads((out["post"] / "materials.toml").read_text())), ["post-shade-0", "post-shade-1"])
            self.assertEqual(json.loads((out["post"] / "node.json").read_text()), {"model.name": "post", "node.scale": 2.0})
            # The card is free again.
            with open(at / "card") as file:
                fcntl.flock(file, fcntl.LOCK_EX | fcntl.LOCK_NB)
            with self.assertRaises(ValueError):
                make.models([ask("../out")], at / "out")

    def test_a_plain_background_becomes_clear(self):
        picture = Image.new("RGB", (128, 128), (238, 8, 246))
        ImageDraw.Draw(picture).rectangle([20, 70, 60, 90], fill=(140, 5, 145))
        ImageDraw.Draw(picture).rectangle([40, 40, 80, 80], fill="#8d949c")
        clear = np.asarray(painter.key(picture))
        self.assertEqual((clear[5, 5, 3], clear[80, 25, 3], clear[60, 60].tolist()), (0, 0, [0x8D, 0x94, 0x9C, 255]))
        with self.assertRaises(RuntimeError):
            painter.key(Image.effect_noise((128, 128), 90).convert("RGB"))
        self.assertNotEqual(painter.backdrop(Image.new("RGB", (64, 64), "#30c030")), "bright green")


if __name__ == "__main__":
    unittest.main()
