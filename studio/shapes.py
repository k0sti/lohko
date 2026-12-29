"""Makes a Koto model of cells, so that what comes from elsewhere is a model like any other."""

import re

import numpy as np

# The engine takes 20,000 shapes in a model, 256 voxels along a side of a part and 2^23 in the box around
# it, and 64 KiB in a file. The file is what is full first.
SHAPES, WIDE, ROOM, BYTES = 20_000, 250, 1 << 23, 64 << 10
# Numbers are written as signs from ( to ~, which needs no care in a raw text of Koto.
FIRST, BASE = ord("("), 87
DRAW = """
fill = |m, material, text|
  n = text.bytes().keep(|b| b >= 40).each(|b| b - 40).to_tuple()
  for i in 0..(size n) / 9
    k = i * 9
    x, y, z = n[k] * 87 + n[k + 1] + LOWX, n[k + 2] * 87 + n[k + 3] + LOWY, n[k + 4] * 87 + n[k + 5] + LOWZ
    w, h, d = n[k + 6], n[k + 7], n[k + 8]
    m.box (x + w / 2, y, z + d / 2), (w, h, d), material
"""


def boxes(rows):
    """As few boxes as are easily found, each of one material: x, y, z, width, height, depth, material."""
    low = rows[:, :3].min(0)
    grid = np.zeros(rows[:, :3].max(0) - low + 1, dtype=np.int32)
    grid[tuple((rows[:, :3] - low).T)] = rows[:, 3] + 1
    out = []
    for x, y, z in np.argwhere(grid).tolist():
        m = grid[x, y, z]
        if not m:
            continue
        # Grown along each side in turn as long as all that comes to it is of the same material.
        end = [x + 1, y + 1, z + 1]
        for axis in (2, 1, 0):
            while end[axis] < grid.shape[axis] and end[axis] - (x, y, z)[axis] < BASE - 1:
                side = [slice(a, b) for a, b in zip((x, y, z), end)]
                side[axis] = end[axis]
                if not (grid[tuple(side)] == m).all():
                    break
                end[axis] += 1
        grid[x:end[0], y:end[1], z:end[2]] = 0
        out.append([x + low[0], y + low[1], z + low[2], end[0] - x, end[1] - y, end[2] - z, m - 1])
    return np.array(out, dtype=np.int64)


def koto(rows, names):
    """The text of a model file, and how many boxes it has. `names` are those of the materials, by
    their numbers."""
    if any(not re.fullmatch(r"[a-z][a-z0-9-]*", n) for n in names):
        raise ValueError("The name of a material has small letters, digits and hyphens")
    size = np.ptp(rows[:, :3], axis=0) + 1
    if size.max() > WIDE or size.prod() > ROOM:
        raise ValueError(f"It is {' x '.join(map(str, size))} cells. A model can have {WIDE} along a side, and {ROOM} in the box around it. Use larger cells")
    all, low = boxes(rows), rows[:, :3].min(0)
    text = "# Made from cells. Each box has nine signs: two each for x, y and z, and width, height and depth."
    text += "".join(DRAW).replace("LOWX", str(low[0])).replace("LOWY", str(low[1])).replace("LOWZ", str(low[2])) + "\nexport make = |m|\n"
    place = all[:, :3] - low
    signs = np.stack([place[:, 0] // BASE, place[:, 0] % BASE, place[:, 1] // BASE, place[:, 1] % BASE, place[:, 2] // BASE, place[:, 2] % BASE, *all[:, 3:6].T], axis=1) + FIRST
    for i, name in enumerate(names):
        own = signs[all[:, 6] == i].astype(np.uint8).tobytes().decode()
        if own:
            text += f"  fill m, '{name}', r'{own}'\n"
    if len(all) > SHAPES or len(text) > BYTES:
        raise ValueError(f"It needs {len(all)} boxes in {len(text) >> 10} KiB, and a model can have {BYTES >> 10} KiB. Use larger cells, or fewer and calmer materials")
    return text, len(all)
