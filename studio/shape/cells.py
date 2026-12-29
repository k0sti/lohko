"""A shape from Pixal3D to a small cell model, in the studio's format.

    python cells.py EXAMPLE SHAPE.npz OUT

EXAMPLE is the studio's directory with about.toml; its true cells, where it has them, are used
only to measure. OUT gets cells.csv.gz, about.toml and an entry in measured.json.
"""
import gzip
import json
import os
import sys
import tomllib
from pathlib import Path

import numpy as np
from PIL import Image
from scipy import ndimage
from scipy.cluster.vq import kmeans2
from scipy.spatial import cKDTree
from scipy.spatial.transform import Rotation

ACROSS = 200     # most cells along a side
ROOM = 2.2e6     # most cells in the box around a thing, for the memory of this step
BOXES = 7000     # most boxes in the game's file: a little more than the heaviest thing in porukka
PARTS = 4        # points of the shape are laid on a grid this much finer than the cells
KEEP = 0.5       # a cell is solid when this share of it is
THIN = 1.0       # how much surface a cell of a thin part has: 1 is one flat side
MATERIALS = 10
FOV = float(os.environ.get("FOV", .2))
FAR = .5 / np.tan(FOV / 2)  # from the camera to the middle of the shape, with FOV as in generate.py


def lab(srgb):
    """sRGB 0..1 to OKLab, where distances are about as large as they look."""
    c = np.where(srgb <= .04045, srgb / 12.92, ((srgb + .055) / 1.055) ** 2.4)
    m = c @ np.array([[.4122214708, .2119034982, .0883024619], [.5363325363, .6806995451, .2817188376], [.0514459929, .1073969566, .6299787005]])
    return np.cbrt(m) @ np.array([[.2104542553, 1.9779984951, .0259040371], [.793617785, -2.428592205, .7827717662], [-.0040720468, .4505937099, -.808675766]])


def level(vertices, faces, around, above):
    """The turn that makes most of the surface face straight up or along x or z, near the guess."""
    a, b, c = (vertices[faces[:, i]] for i in range(3))
    n = np.cross(b - a, c - a).astype(np.float64)
    area = np.linalg.norm(n, axis=1)
    pick = np.random.default_rng(0).choice(len(n), 30000, p=area / area.sum())
    n = n[pick] / area[pick, None]
    def turn(p):
        return Rotation.from_euler("y", p[0], degrees=True) * Rotation.from_euler("z", p[2], degrees=True) * Rotation.from_euler("x", -p[1], degrees=True)
    def score(p):
        x = np.square(np.square(np.square(turn(p).apply(n))))
        return x.sum(1).mean()
    # Going down in step size from the guess; three angles, so this is quick enough.
    best = max(((score(q), tuple(q)) for s in (1, -1) for d in range(-12, 13, 3) for e in range(-9, 10, 3)
                for q in [np.array([s * around + d, above + e, 0.])]))
    for step in (2, 1, .5, .25):
        for _ in range(12):
            new = max((score(q), tuple(q)) for d in np.ndindex(3, 3, 3) for q in [np.array(best[1]) + (np.array(d) - 1) * step])
            if new[1] == best[1]:
                break
            best = new
    # Square ways come every quarter turn. The one with the front where the picture was asked to have it is right.
    q = best[1]
    q = (q[0] + 90 * round((around - q[0]) / 90), q[1], q[2])
    return turn(q), (best[0], q)


def flat(points, k):
    """Points as they would be had the picture been taken from very far away, as our drawings are."""
    return points / (1 - k * points[:, 2:3])


def perspective(vertices, faces, around, above):
    """How much of `flat` makes the sides of the thing most nearly square: 0 for none, 0.2 for the camera Pixal3D is told of."""
    some = faces[np.random.default_rng(1).choice(len(faces), min(len(faces), 300000), replace=False)]
    v = vertices.astype(np.float64)
    ks = np.arange(0, .31, .05)
    got = [level(flat(v, k), some, around, above)[1][0] for k in ks]
    # Round things say nothing about this; then what the camera should give is taken.
    return float(ks[int(np.argmax(got))]) if max(got) - min(got) > .002 else .15


def straight(vertices, faces, turn):
    """`turn`, bent a little so that what is nearly flat gets flat. Pixal3D takes a picture to have perspective,
    and a drawing without any comes out some degrees askew, by other angles on each side."""
    a, b, c = (vertices[faces[:, i]] for i in range(3))
    n = turn.apply(np.cross(b - a, c - a).astype(np.float64))
    area = np.linalg.norm(n, axis=1)
    n /= np.maximum(area, 1e-30)[:, None]
    bend = np.eye(3)
    for axis in range(3):
        near = np.abs(n[:, axis]) > np.cos(np.radians(8))
        if area[near].sum() > .05 * area.sum():
            m = ((n[near] * np.sign(n[near, axis])[:, None]) * area[near, None]).sum(0)
            bend[axis] = m / m[axis]
    return bend @ turn.as_matrix()


def few_colours(colours, weight, most):
    """At most `most` colours; those that look alike become one, also where one is in more light."""
    x = lab(colours / 255.)
    # Less light makes a colour darker and weaker by the same share, so hue and strength count for more than light.
    x = np.column_stack([.35 * x[:, 0], .8 * x[:, 1:] / (x[:, :1] + .1)])
    rng = np.random.default_rng(0)
    pick = x[rng.choice(len(x), min(len(x), 20000), p=weight / weight.sum())]
    # More than are wanted at first, or small parts of a colour of their own go into another.
    centre, _ = kmeans2(pick, 3 * most, minit="++", seed=1, iter=30)
    while len(centre) > 2:
        d = np.linalg.norm(centre[:, None] - centre[None], axis=2) + np.eye(len(centre)) * 9
        i, j = np.unravel_index(d.argmin(), d.shape)
        if d[i, j] > .045 and len(centre) <= most:
            break
        many = np.bincount(np.linalg.norm(pick[:, None] - centre[None], axis=2).argmin(1), minlength=len(centre)) + 1
        centre[i] = (centre[i] * many[i] + centre[j] * many[j]) / (many[i] + many[j])
        centre = np.delete(centre, j, 0)
    return np.linalg.norm(x[:, None] - centre[None], axis=2).argmin(1)


def same_in_light(kind, painted, own):
    """Shades of the picture that are one material in more and in less light become one: Pixal3D gives the colours that
    things have without light, though not where they end."""
    kind = kind.copy()
    while True:
        kinds, many = np.unique(kind, return_counts=True)
        if len(kinds) < 2:
            return kind
        a, b = (np.array([np.median(lab(c[kind == k] / 255.), axis=0) for k in kinds]) for c in (painted, own))
        away = np.linalg.norm(b[:, None] - b[None], axis=2)
        # Of other hues in the picture they are two after all, and also grey beside a colour, unless the grey is darker:
        # a colour in deep shade is nearly black.
        strong = np.linalg.norm(a[:, 1:], axis=1)
        turn = (a[:, None, 1:] * a[None, :, 1:]).sum(2) / np.maximum(strong[:, None] * strong, 1e-9)
        coloured = strong > .025
        grey = ~coloured[:, None] & coloured & (a[:, None, 0] > a[None, :, 0] - .12)
        away[(coloured[:, None] & coloured & (turn < .9)) | grey | grey.T | np.eye(len(kinds), dtype=bool)] = 9
        i, j = np.unravel_index(away.argmin(), away.shape)
        if away[i, j] > .05:
            return kind
        i, j = (i, j) if many[i] >= many[j] else (j, i)
        kind[kind == kinds[j]] = kinds[i]


def in_picture(points, seen, far):
    """The colour of the picture at each point of the shape that it shows, and which points these are."""
    a = np.asarray(seen.convert("RGB")).astype(float)
    high, wide = a.shape[:2]
    # Beside its edges a thing in a small picture is mixed with what is behind it.
    ground = ndimage.binary_erosion(a.sum(2) > 12, iterations=3)
    way = points[:, :2] * (far / (far - points[:, 2]))[:, None]
    u, v = ((way[:, 0] + .5) * wide).astype(int), ((.5 - way[:, 1]) * high).astype(int)
    ok = np.flatnonzero((u >= 0) & (u < wide) & (v >= 0) & (v < high))
    at = v[ok] * wide + u[ok]
    front = np.full(wide * high, -9.)
    np.maximum.at(front, at, points[ok, 2])
    # There are fewer points than pixels: without those beside, what is behind shows between them.
    front = ndimage.maximum_filter(front.reshape(high, wide), 5).ravel()
    shown = ok[(points[ok, 2] > front[at] - .015) & ground.ravel()[at]]
    return shown, a[v[shown], u[shown]]


def in_good_light(colours):
    """The colour of a material where it is well lit, but not where it shines."""
    light = lab(colours / 255.)[:, 0]
    low, high = np.percentile(light, [55, 90])
    return np.median(colours[(light >= low) & (light <= high)], axis=0)


def as_painted(shade, colours):
    """What a material looks like in light. Pixal3D's own colours are darker and stronger than the picture's."""
    if len(colours) < 200:
        return shade
    light = lab(colours / 255.)[:, 0]
    low, high = np.percentile(light, [60, 90])
    new = np.median(colours[(light >= low) & (light <= high)], 0)
    # Where the two are quite different things, such as a thing before another, its own stays.
    a, b = lab(np.stack([shade, new]) / 255.)
    return new if np.linalg.norm(a[1:] - b[1:]) < .1 and abs(a[0] - b[0]) < .25 else shade


def like_shown(own, painted, shown):
    """What cells that the picture doesn't show look like: as those it shows for which Pixal3D has the same colour."""
    if shown.sum() < 50:
        return own
    a = lab(own / 255.)
    some = np.random.default_rng(3).choice(np.flatnonzero(shown), min(int(shown.sum()), 20000), replace=False)
    _, near = cKDTree(a[some]).query(a[~shown], k=25)
    new = painted.copy()
    # Always one of the picture's: what Pixal3D makes up behind can have any colour, such as teal on a green bush.
    new[~shown] = np.median(painted[some][near], axis=1)
    return new


def smooth(material, surface, rounds=3):
    """A cell with few of its own kind around it takes the kind that is most common there."""
    kinds = material.max() + 1
    for _ in range(rounds):
        near = np.stack([ndimage.uniform_filter(((material == k) & surface).astype(np.float32), 3) * 27 for k in range(kinds)])
        own = np.take_along_axis(near, np.maximum(material, 0)[None], 0)[0]
        change = surface & (own < 3.5) & (near.max(0) > own)
        if not change.any():
            break
        material = np.where(change, near.argmax(0), material)
    return material


def inside(shell, gap=2):
    """The shell and all in it. Shapes have small holes, and through one the outside gets everywhere."""
    away = ndimage.distance_transform_edt(~shell)
    part, _ = ndimage.label(away > gap)
    air = ndimage.distance_transform_edt(part != part[0, 0, 0]) <= gap
    # Through larger holes: a place is inside if rays from it cross the shell an odd number of times, in at least 5 of 6 ways.
    odd = np.zeros(shell.shape, np.int8)
    for axis in range(3):
        s, o = np.moveaxis(shell, axis, 0), np.moveaxis(odd, axis, 0)
        before = np.cumsum(s & ~np.concatenate([np.zeros_like(s[:1]), s[:-1]]), 0, dtype=np.int32)
        o += (before % 2 + (before[-1:] - before) % 2).astype(np.int8)
    return ~air | shell | (ndimage.uniform_filter((odd >= 5).astype(np.float32), 3) > .5)


def best_steps(solid):
    """Moves the thing by parts of a cell so that most cells are nearly full or nearly empty: flat sides stay flat."""
    for axis in range(3):
        def sharp(s):
            moved = np.roll(solid, s, axis)
            cut = moved.reshape(*[n for k in solid.shape for n in (k // PARTS, PARTS)]).mean((1, 3, 5))
            return np.abs(cut - .5)[(cut > 0) & (cut < 1)].sum() - .5 * ((cut > 0) & (cut < 1)).sum()
        yield max(range(-(PARTS // 2), PARTS - PARTS // 2), key=sharp)


def no_specks(full):
    """Single cells standing on, or missing from, a flat side go."""
    for _ in range(2):
        for solid in (True, False):
            f = np.pad(full if solid else ~full, 1, constant_values=not solid)
            n = sum(np.roll(f, s, a).astype(np.int8) for a in range(3) for s in (1, -1))
            for a in range(3):
                for s in (1, -1):
                    base = np.roll(f, s, a)  # the cell it stands on
                    flat_ = np.logical_and.reduce([np.roll(base, t, b) for b in range(3) if b != a for t in (1, -1)])
                    f = f & ~(f & (n <= 2) & base & flat_)
            f = f[1:-1, 1:-1, 1:-1]
            full = f if solid else ~f
    return full


def no_lump(full):
    """Without a small lump under the thing, on which it would stand as on a peg. Legs carry a thing: they are as far
    apart as it is wide, or tall."""
    many = full.sum((0, 2))
    low, high = np.flatnonzero(many)[[0, -1]]
    width = lambda f: [np.ptp(np.flatnonzero(f.any(axis))) + 1 for axis in (1, 0)]
    whole = width(full.any(1))
    for y in range(low + max(1, (high + 1 - low) // 8), low, -1):
        below = full[:, low:y].any(1)
        if many[low:y].max() < .12 * many[y] and all(a < .35 * b for a, b in zip(width(below), whole)):
            full = full.copy()
            full[:, low:y] = False
            break
    return full


def flat_below(full):
    """With a flat underside, to stand on: a rounded bottom loses its lowest layers, at most a twelfth of the height,
    and a foot that ends a cell above the ground reaches it."""
    many = full.sum((0, 2))
    low, high = np.flatnonzero(many)[[0, -1]]
    most = max(1, (high + 1 - low) // 12)
    full = full.copy()
    parts = lambda y: ndimage.label(full[:, y], np.ones((3, 3)))
    # Rounded is what gets wider on all sides, layer by layer. A foot stays as it is, and a slope moves to one side.
    floor = low
    while floor < low + most and many[floor] < .9 * many[floor + 1] and parts(floor)[1] == parts(floor + 1)[1]:
        a, b = (np.argwhere(full[:, y]) for y in (floor, floor + 1))
        if (a.min(0) <= b.min(0)).any() or (a.max(0) >= b.max(0)).any():
            break
        floor += 1
    full[:, :floor] = False
    above, n = parts(floor + 1)
    for k in range(1, n + 1):
        if not (full[:, floor] & (above == k)).any():
            full[:, floor] |= above == k
    return full


def make(shape, high, around, above, longest=ACROSS, keep=KEEP, bent=None, seen=None, finest=1 / 32):
    d = np.load(shape)
    d = dict(d)
    # Millions of triangles say no more of the sides than a part of them.
    faces = d["faces"][np.random.default_rng(2).choice(len(d["faces"]), min(len(d["faces"]), 1000000), replace=False)]
    k = perspective(d["vertices"], faces, around, above) if bent is None else bent
    vertices = flat(d["vertices"].astype(np.float64), k)
    turn, (score, angles) = level(vertices, faces, around, above)
    p = flat((d["cells"] + .5) / float(d["size"]) - .5, k) @ straight(vertices, faces, turn).T
    lo, hi = np.percentile(p, [.02, 99.98], axis=0)
    # The size of a cell is 1/32 m, doubled until the thing is small enough for the game.
    metres = finest
    while np.prod((hi - lo) * high / (hi - lo)[1] / metres) > ROOM or (hi - lo).max() * high / (hi - lo)[1] / metres > longest:
        metres *= 2
    scale = high / (hi - lo)[1] / metres
    middle = (hi + lo) / 2
    q = (p - [middle[0], lo[1], middle[2]]) * scale
    half = np.ceil((hi - lo) * scale / 2).astype(int) + 2
    size = np.array([2 * half[0], int(np.ceil(high / metres)) + 3, 2 * half[2]])
    base = np.array([-half[0], -1, -half[2]])
    fine = np.floor((q - base) * PARTS).astype(int)
    ok = ((fine >= 0) & (fine < size * PARTS)).all(1)
    fine, colour = fine[ok], d["colour"][ok].astype(float)
    shell = np.zeros(size * PARTS, bool)
    shell[tuple(fine.T)] = True
    solid = inside(shell)
    steps = list(best_steps(solid))
    solid, shell = (np.roll(x, steps, (0, 1, 2)) for x in (solid, shell))
    fine = (fine + steps) % (size * PARTS)
    a, b, c = size
    # The surface runs through the middle of its own points, so these count as half.
    share = (solid - .5 * shell).reshape(a, PARTS, b, PARTS, c, PARTS).mean((1, 3, 5))
    full = share >= keep
    # Boards and masts thinner than a cell or two fill no cell by half. They count where the surface goes all through
    # a cell, away from thick parts, which have such cells just outside.
    thick = ndimage.binary_dilation(ndimage.binary_opening(full, np.ones((3, 3, 3))), np.ones((3, 3, 3)))
    much = shell.reshape(a, PARTS, b, PARTS, c, PARTS).sum((1, 3, 5))
    full |= (much >= THIN * PARTS ** 2) & (share >= .2) & ~thick
    full = no_specks(full)
    # What touches nothing and is small beside the largest part is dropped.
    part, many = ndimage.label(full, np.ones((3, 3, 3)))
    count = np.bincount(part.ravel())[1:]
    full &= np.isin(part, 1 + np.flatnonzero(count >= max(8, .04 * count.max())))
    full = flat_below(no_lump(full))
    surface = full & ~ndimage.binary_erosion(full)
    # Colour: the mean of the points in a cell, or of the nearest cell that has points.
    at = np.ravel_multi_index(tuple((fine // PARTS).T), size)
    n = np.bincount(at, minlength=full.size)
    mean = np.stack([np.bincount(at, colour[:, i], full.size) for i in range(3)], 1) / np.maximum(n, 1)[:, None]
    near = ndimage.distance_transform_edt(n.reshape(size) == 0, return_distances=False, return_indices=True)
    mean = mean[np.ravel_multi_index(tuple(near), size).ravel()]
    outer = surface.ravel()
    own = mean[outer].copy()
    if seen is not None:
        # The picture says best what it shows: Pixal3D's own colours run over edges.
        there, colours = in_picture((d["cells"] + .5) / float(d["size"]) - .5, seen, FAR)
        place = np.full(len(ok), -1)
        place[ok] = at
        place = place[there]
        colours, place = colours[place >= 0], place[place >= 0]
        n = np.bincount(place, minlength=full.size)
        painted = np.stack([np.bincount(place, colours[:, i], full.size) for i in range(3)], 1) / np.maximum(n, 1)[:, None]
        mean[outer] = like_shown(mean[outer], painted[outer], n[outer] >= 3)
    skin = mean[outer]
    kind = np.full(size, -1)
    kind[surface] = few_colours(skin, np.ones(len(skin)), MATERIALS)
    if seen is not None:
        kind[surface] = same_in_light(kind[surface], skin, own)
    kind = smooth(kind, surface)
    near = ndimage.distance_transform_edt(~surface, return_distances=False, return_indices=True)
    kind = np.where(full, kind[tuple(near)], -1)
    used = np.unique(kind[full])
    shades = np.array([in_good_light(mean.reshape(*size, 3)[surface & (kind == k)]) for k in used]).round().astype(int)
    if seen is not None:
        there = kind.ravel()[place]
        shades = np.array([as_painted(c, colours[there == k]) for k, c in zip(used, shades)]).round().astype(int)
    cells = np.argwhere(full)
    m = np.searchsorted(used, kind[full])
    cells += base
    cells[:, 1] -= cells[:, 1].min()
    return dict(cells=cells, material=m, shades=shades, metres=metres, angles=angles, score=score, bent=k,
                enclosed=float(solid.sum() / shell.sum()))


def read(folder):
    a = np.loadtxt(gzip.open(folder / "cells.csv.gz"), delimiter=",", skiprows=1, dtype=int)
    return a[:, :3], a[:, 3]


def compare(cells, true):
    """Best share of cells in common over the four ways to face and small steps."""
    best = (0, 0)
    true = true - true.min(0)
    lo, hi = -4, max(np.ptp(cells, 0).max(), true.max()) + 5
    t = np.zeros((hi - lo,) * 3, bool)
    t[tuple((true - lo).T)] = True
    for quarter in range(4):
        c = cells.copy()
        for _ in range(quarter):
            c = np.stack([-c[:, 2] - 1, c[:, 1], c[:, 0]], 1)
        c = c - c.min(0)
        for s in np.ndindex(5, 5, 5):
            q = c + np.array(s) - 2 - lo
            q = q[((q >= 0) & (q < hi - lo)).all(1)]
            both = t[tuple(q.T)].sum()
            best = max(best, (both / (len(c) + len(true) - both), quarter))
    return best


def write(out, name, words, r):
    out.mkdir(parents=True, exist_ok=True)
    rows = np.column_stack([r["cells"], r["material"]])
    with gzip.GzipFile(out / "cells.csv.gz", "wb", mtime=0) as f:
        f.write(b"x,y,z,material\n")
        np.savetxt(f, rows, fmt="%d", delimiter=",")
    lo, hi = r["cells"].min(0).tolist(), (r["cells"].max(0) + 1).tolist()
    text = f'''format = 1
what = "model"
thing = "{name}"

[words]
text = {json.dumps(words)}

[maker]
model = "TencentARC/Pixal3D"
licence = "MIT"

[cells]
file = "cells.csv.gz"
count = {len(rows)}
metres = {r["metres"]}
corner = [0.0, 0.0, 0.0]
low = {lo}
high = {hi}
axes = "x, y up, z; right-handed"
front = "+z"
ground = 0.0
insides = "filled"
'''
    for i, c in enumerate(r["shades"]):
        text += f'\n[[materials]]\nnumber = {i}\nname = "shade-{i}"\nsrgb = "#{c[0]:02x}{c[1]:02x}{c[2]:02x}"\n'
    (out / "about.toml").write_text(text)


if __name__ == "__main__":
    example, shape, out = map(Path, sys.argv[1:])
    about = tomllib.loads((example / "about.toml").read_text())
    known = (example / "cells.csv.gz").exists()
    high = about["size"]["metres"][1] if known else about["metres"]["high"]
    drawn = about.get("drawn", {})
    sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
    import shapes
    finest, bent = 1 / 32, None if FOV == .2 else 0.  # a photo has the perspective that Pixal3D is told of
    while True:
        r = make(shape, high, drawn.get("around", 35), drawn.get("above", 20), bent=bent,
                 seen=Image.open(shape.with_suffix(".seen.png")), finest=finest)
        rows = np.column_stack([r["cells"], r["material"]])
        boxes = len(shapes.boxes(rows))
        try:
            shapes.koto(rows, [f"shade-{i}" for i in range(len(r["shades"]))])
            if boxes <= BOXES:
                break
        except ValueError:
            pass
        print(about["thing"], "has", boxes, "boxes with cells of", r["metres"])
        finest, bent = r["metres"] * 2, r["bent"]
    result = dict(cells=len(r["cells"]), boxes=boxes, metres=r["metres"], across=(np.ptp(r["cells"], 0) + 1).tolist(),
                  materials=len(r["shades"]), turned=[round(float(a), 2) for a in r["angles"]], enclosed=round(r["enclosed"], 1), bent=round(r["bent"], 2))
    if known:
        true, _ = read(example)
        step = round(r["metres"] / about["cells"]["metres"])
        if step > 1:
            u, n = np.unique(np.floor_divide(true, step), axis=0, return_counts=True)
            true = u[n >= step ** 3 / 2]
        iou, quarter = compare(r["cells"], true)
        result |= dict(true_cells=len(true), in_common=round(float(iou), 3), quarter=quarter)
        for _ in range(quarter):
            c = r["cells"]
            r["cells"] = np.stack([-c[:, 2] - 1, c[:, 1], c[:, 0]], 1)
    write(out, about["thing"], about["words"]["text"], r)
    log = out.parent / "measured.json"
    everything = json.loads(log.read_text()) if log.exists() else {}
    everything[about["thing"]] = result
    log.write_text(json.dumps(everything, indent=1) + "\n")
    print(about["thing"], result)
