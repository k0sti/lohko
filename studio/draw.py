"""Draws cells as they are, with a clear background: the picture that a maker of polygon models gets of a
thing whose true shape is known. Without perspective, from the front corner and from a little above."""

import numpy as np
from PIL import Image

SIZE, FILL, TILT, AROUND = 1024, 0.8, 20, 35
# The light that a side gets: from above, on the front and on the right.
LIGHT = {(0, 1, 0): 1.0, (0, 0, 1): 0.86, (1, 0, 0): 0.68}


def draw(rows, colours):
    """`rows` are x, y, z and the number of a material, and `colours` those of the materials, as #rrggbb."""
    a, t = np.radians(AROUND), np.radians(TILT)
    right = np.array([np.cos(a), 0, -np.sin(a)])
    back = np.array([np.sin(a) * np.cos(t), np.sin(t), np.cos(a) * np.cos(t)])
    up = np.cross(back, right)
    at = rows[:, :3]
    low, high = at.min(0), at.max(0) + 1
    corners = np.concatenate([at + step for step in np.ndindex(2, 2, 2)])
    flat = corners @ np.stack([right, up], axis=1)
    middle, side = (flat.min(0) + flat.max(0)) / 2, SIZE * 2
    scale = side * FILL / (flat.max(0) - flat.min(0)).max()
    full = np.zeros(high - low + 1, dtype=bool)
    full[tuple((at - low).T)] = True
    paint = np.array([[int(c[i:i + 2], 16) for i in (1, 3, 5)] for c in colours], dtype=np.float32)
    count = int(np.ceil(scale * 1.5)) + 1
    u, v = (n.ravel() for n in np.meshgrid(*[(np.arange(count) + 0.5) / count] * 2))
    depth, picture = np.full(side * side, -np.inf, dtype=np.float32), np.zeros((side * side, 4), dtype=np.float32)
    for way, light in LIGHT.items():
        axis = way.index(1)
        seen = rows[~full[tuple((at - low + way).T)]]
        others = [i for i in range(3) if i != axis]
        spot = np.zeros((len(u), 3))
        spot[:, axis], spot[:, others[0]], spot[:, others[1]] = 1, u, v
        for part in np.array_split(seen, len(seen) * len(u) // 4_000_000 + 1):
            points = (part[:, None, :3] + spot[None]).reshape(-1, 3)
            x = ((points @ right - middle[0]) * scale + side / 2).astype(np.int32)
            y = (side / 2 - (points @ up - middle[1]) * scale).astype(np.int32)
            near, place = (points @ back).astype(np.float32), y * side + x
            colour = np.repeat(np.c_[paint[part[:, 3]] * light, np.full(len(part), 255)], len(u), axis=0)
            order = np.argsort(near, kind="stable")
            place, near, colour = place[order], near[order], colour[order]
            # Of several at one place the last one counts, which is the nearest.
            place, last = np.unique(place[::-1], return_index=True)
            near, colour = near[::-1][last], colour[::-1][last]
            better = near > depth[place]
            depth[place[better]], picture[place[better]] = near[better], colour[better]
    whole = picture.reshape(side, side, 4)
    # Colours are mixed by how much of a pixel they fill.
    small = lambda n: n.reshape(SIZE, 2, SIZE, 2, -1).mean((1, 3))
    clear = small(whole[..., 3:])
    colour = small(whole[..., :3] * whole[..., 3:] / 255) / np.maximum(clear / 255, 1e-6)
    return Image.fromarray(np.concatenate([np.clip(colour, 0, 255), clear], axis=2).round().astype(np.uint8), "RGBA")
