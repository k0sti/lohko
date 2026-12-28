"""Quick tests, without a graphics card or an account: python -m unittest test"""

import json, subprocess, unittest

import rounds, writer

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
        import tempfile
        from pathlib import Path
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


if __name__ == "__main__":
    unittest.main()
