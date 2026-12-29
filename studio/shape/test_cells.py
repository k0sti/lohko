"""True cells, turned as in a picture and laid on Pixal3D's fine grid, must come back as they were.

    python test_cells.py EXAMPLE_WITH_CELLS...
"""
import sys
import tempfile
import tomllib
from pathlib import Path

import numpy as np
from scipy.spatial.transform import Rotation

import cells as C


def pretend(folder, around, above, out):
    """What Pixal3D would give for this thing if it made no mistake."""
    about = tomllib.loads((folder / "about.toml").read_text())
    c, m = C.read(folder)
    shade = np.array([[int(k["srgb"][i:i + 2], 16) for i in (1, 3, 5)] for k in about["materials"]])
    have = set(map(tuple, c.tolist()))
    points, colours, vertices, faces = [], [], [], []
    grid = (np.stack(np.meshgrid(np.arange(24), np.arange(24), indexing="ij"), -1).reshape(-1, 2) + .5) / 24
    for axis in range(3):
        for side in (0, 1):
            step = np.eye(3, dtype=int)[axis] * (2 * side - 1)
            open_ = np.array([tuple(x) not in have for x in (c + step).tolist()])
            u, v = [i for i in range(3) if i != axis]
            face = np.zeros((len(grid), 3)); face[:, axis] = side; face[:, u] = grid[:, 0]; face[:, v] = grid[:, 1]
            points.append((c[open_][:, None] + face).reshape(-1, 3))
            colours.append(np.repeat(shade[m[open_]], len(grid), 0))
            corner = np.zeros((3, 3)); corner[:, axis] = side; corner[1, u] = corner[2, v] = 1
            faces.append(np.arange(open_.sum() * 3).reshape(-1, 3) + sum(map(len, vertices)))
            vertices.append((c[open_][:, None] + corner).reshape(-1, 3))
    points, colours, vertices, faces = map(np.concatenate, (points, colours, vertices, faces))
    # A thing turned by `around`, then seen from `above`: its top leans toward the viewer.
    t = Rotation.from_euler("x", above, degrees=True) * Rotation.from_euler("y", around, degrees=True)
    points, vertices = t.apply(points), t.apply(vertices)
    lo, hi = points.min(0), points.max(0)
    size = (hi - lo).max() * 1.1
    points, vertices = ((x - (lo + hi) / 2) / size for x in (points, vertices))
    at, first = np.unique(np.floor((points + .5) * 1024).astype(int), axis=0, return_index=True)
    np.savez(out, vertices=vertices, faces=faces, cells=at, colour=colours[first].astype(np.uint8), size=1024)
    return about


ball = np.sum((np.indices((40, 40, 40)) - 19.5) ** 2, 0) < 18 ** 2
under = C.flat_below(ball)
lowest = np.flatnonzero(under.any((0, 2)))[0]
assert under[:, lowest].sum() > 3 * ball[:, 2].sum() and under.sum() > .9 * ball.sum()
legs = np.zeros((40, 40, 40), bool); legs[5:35, 20:24, 5:35] = legs[5:8, 1:20, 5:8] = legs[32:35, 2:20, 32:35] = True
stands = C.flat_below(legs)
lowest = np.flatnonzero(stands.any((0, 2)))[0]
assert stands[6, lowest, 6] and stands[33, lowest, 33] and stands[:, lowest].sum() == 18 and abs(int(stands.sum()) - int(legs.sum())) < 40
print("undersides are flat")

for folder in map(Path, sys.argv[1:] if __name__ == "__main__" else []):
    for around, above in ((35, 20), (-41, 26)):
        with tempfile.TemporaryDirectory() as d:
            about = pretend(folder, around, above, d + "/x.npz")
            r = C.make(d + "/x.npz", about["size"]["metres"][1], 35, 20, longest=200)
            true, _ = C.read(folder)
            true = np.unique(np.floor_divide(true, round(r["metres"] / about["cells"]["metres"])), axis=0)
            print(about["thing"], (around, above), "found", [round(float(a), 2) for a in r["angles"]],
                  "metres", r["metres"], "in common", round(float(C.compare(r["cells"], true)[0]), 3), "materials", len(r["shades"]), "of", len(about["materials"]))
