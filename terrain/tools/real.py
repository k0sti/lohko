"""Makes land of a real place for Lohko from map data: heights, what covers the ground, trees and buildings.

The engine reads the file as `data/NAME.land`, and `terrain/src/real.rs` says what is in it.
Places here are metres on the map (ETRS-TM35FIN, EPSG:3067): east and north. In the land x is to
the east and z to the south.
"""

import math
import struct

import numpy as np
from PIL import Image, ImageDraw
from rasterio.features import rasterize
from rasterio.transform import from_origin
from scipy import ndimage
from shapely import affinity
from shapely.geometry import LineString, MultiPolygon, Point, Polygon
from shapely.geometry.polygon import orient
from shapely.ops import polylabel, unary_union

# What covers the ground, as in `CLASSES` of the engine.
FOREST, FIELD, MEADOW, LAWN, PARK, ROCK, BOG, SAND, GRAVEL, EARTH, ASPHALT, PAVING, COBBLES = range(13)
PAINT, BALLAST, SEA, LAKE, PLANKS, FLOOR, GARDEN, RAIL, TRACK, PITCH, BRICKS, WOODED_ROCK = range(13, 25)
# Trees, as in `TREES`.
OAK, BIRCH, SPRUCE, PINE, MAPLE, SHRUB, APPLE = range(7)
# Walls and roofs.
PLAIN, WINDOWS, GLASSY, SHOPS, DECK = range(5)
FLAT, HIP, GABLE, DOME, CONE, SHED = range(6)
# What voxels are made of, as in `MADE_OF`. Glass of the colour CLEAR is seen through.
MASONRY, ROOFING, WOOD, GLASS, STONE, DIRT, GRASS, IRON, FLAGS, FINE_SAND = range(10)
CLEAR = "#a4cee2"

COLORS = {
    FOREST: "#5f8a4c", FIELD: "#e4d79a", MEADOW: "#b9cf83", LAWN: "#a3cf84", PARK: "#92c577", ROCK: "#bdb6ab",
    BOG: "#a9ab66", SAND: "#ecdcae", GRAVEL: "#cfc6b6", EARTH: "#b59772", ASPHALT: "#8d9097", PAVING: "#dcd7cd",
    COBBLES: "#bab0a4", PAINT: "#ffffff", BALLAST: "#a08f84", SEA: "#8fbfdc", LAKE: "#7fb4d6", PLANKS: "#c49f6e",
    FLOOR: "#d9d4ca", GARDEN: "#a9c97c", RAIL: "#5c5654", TRACK: "#c9705a", PITCH: "#74b878", BRICKS: "#c08a76",
    WOODED_ROCK: "#849a6b",
}


def number(color):
    """0xRRGGBB of "#rrggbb"."""
    return int(color.lstrip("#"), 16)


class Place:
    """`west` and `north` are its corner on the map, `corner` where that is in the world, `fine` how many cells of
    cover a metre has along a side."""

    def __init__(self, west, north, wide, deep, corner, fine=1, spacing=2):
        assert wide % (16 * spacing) == 0 and deep % (16 * spacing) == 0
        self.west, self.north, self.wide, self.deep = west, north, wide, deep
        self.corner, self.fine, self.spacing = corner, fine, spacing
        self.cover = np.full((deep * fine, wide * fine), FOREST, np.uint8)
        self.height = np.zeros((deep // spacing, wide // spacing), np.float32)
        self.around = (FOREST, 0.0, 0.0)
        self.lake = 0.0
        self.trees, self.buildings, self.bodies, self.seen = [], [], [], []

    def heights_from(self, path):
        """Of a grid that was saved with its west and north edges and its heights, in cells as large as these."""
        grid = np.load(path)
        x, y = (self.west - float(grid["west"])) / self.spacing, (float(grid["north"]) - self.north) / self.spacing
        assert x == int(x) >= 0 and y == int(y) >= 0
        rows, columns = self.height.shape
        self.height = grid["h"][int(y):int(y) + rows, int(x):int(x) + columns].astype(np.float32).copy()
        assert self.height.shape == (rows, columns)

    # What covers the ground

    def where(self, shapes, spread=0.0, all_touched=False):
        """Which cells of cover are in these shapes."""
        shapes = [s.buffer(spread) if spread else s for s in shapes]
        shapes = [s for s in shapes if not s.is_empty]
        if not shapes:
            return np.zeros(self.cover.shape, bool)
        grid = from_origin(self.west, self.north, 1 / self.fine, 1 / self.fine)
        return rasterize([(s, 1) for s in shapes], self.cover.shape, transform=grid, dtype=np.uint8,
                         all_touched=all_touched) > 0

    def paint(self, shapes, what, only=None):
        cells = self.where(shapes)
        if only is not None:
            cells &= np.isin(self.cover, only)
        self.cover[cells] = what

    def lines(self, lines, width, what, only=None):
        self.paint([line.buffer(width / 2, cap_style="flat" if width > 8 else "round") for line in lines], what, only)

    def coarse(self, cells):
        """Cells of cover as cells of height: where most of them are."""
        by = self.fine * self.spacing
        rows, columns = self.height.shape
        return cells.reshape(rows, by, columns, by).mean(axis=(1, 3)) >= 0.5

    def dig(self, what, level, shore, slope, most):
        """The bed of the water of a class: `shore` metres deep at its edge, deeper by `slope` for each metre."""
        wet = self.coarse(self.cover == what)
        far = ndimage.distance_transform_edt(np.pad(wet, 1, mode="edge"))[1:-1, 1:-1] * self.spacing
        self.height[wet] = level - np.minimum(shore + slope * (far[wet] - self.spacing), most)
        return wet

    def ground(self, east, north):
        """The height at a place."""
        x, y = (east - self.west) / self.spacing - 0.5, (self.north - north) / self.spacing - 0.5
        rows, columns = self.height.shape
        x, y = min(max(x, 0), columns - 1.001), min(max(y, 0), rows - 1.001)
        i, j, u, v = int(x), int(y), x % 1, y % 1
        h = self.height
        return float((h[j, i] * (1 - u) + h[j, i + 1] * u) * (1 - v) + (h[j + 1, i] * (1 - u) + h[j + 1, i + 1] * u) * v)

    def cover_at(self, east, north):
        x, y = int((east - self.west) * self.fine), int((self.north - north) * self.fine)
        rows, columns = self.cover.shape
        return int(self.cover[y, x]) if 0 <= x < columns and 0 <= y < rows else None

    def has(self, east, north, inside=0.0):
        return (self.west + inside <= east < self.west + self.wide - inside
                and self.north - self.deep + inside < north <= self.north - inside)

    def world(self, east, north):
        """Where a place is in the world: x and z in metres."""
        return self.corner[0] + east - self.west, self.corner[1] + self.north - north

    # Things on it

    def tree(self, east, north, kind, tall, wide):
        if self.has(east, north, 1.0):
            self.trees.append((east, north, kind, tall, wide))

    def building(self, shape, low, eaves, look=WINDOWS, roof=FLAT, rise=0.0, wall="#d8c8a8", top="#55585c",
                 glass="#52687a", storey=3.4, way=None):
        """`low` and `eaves` are over the sea, and `rise` is how much higher the roof is than its eaves. `way` is the
        direction across a ridge or up a sloping roof, in radians from the east, if it isn't that of the shape."""
        for part in shape.geoms if isinstance(shape, MultiPolygon) else [shape]:
            part = part.simplify(0.05)
            if part.area < 0.4 or not self.has(*part.representative_point().coords[0], 1.0) or eaves - low < 0.2:
                continue
            self.buildings.append(self._building(part, low, eaves, look, roof, rise, wall, top, glass, storey, way))

    def body(self, voxels, kinds, east, north, low, wide=1):
        """Something of voxels that are `wide` eighths of a metre. `voxels` go to the south, to the east and up: 0 is air, and
        n the kind n - 1 of `kinds`, which are pairs of a material and a colour. `east` and `north` are its north-west
        corner, and `low` is its bottom over the sea."""
        self.seen.append((voxels, kinds, east, north, wide))
        deep, across, high = voxels.shape
        flat = voxels.reshape(-1).astype(np.uint8)
        starts = np.concatenate([[0], np.flatnonzero(flat[1:] != flat[:-1]) + 1, [len(flat)]])
        runs = bytearray()
        for kind, long in zip(flat[starts[:-1]].tolist(), np.diff(starts).tolist()):
            runs.append(kind)
            left = long - 1
            while left >= 128:
                runs.append(left & 127 | 128)
                left >>= 7
            runs.append(left)
        size = len(runs)
        runs += bytes(-size % 4)
        at = [int(round(v * 8)) for v in (east - self.west, low, self.north - north)]
        self.bodies.append([0, *at, across, high, deep, wide, len(kinds), size,
                            *(material << 24 | number(color) for material, color in kinds),
                            *np.frombuffer(bytes(runs), "<i4").tolist()])

    def carved(self, shape, low, high, kinds, what):
        """A body of voxels over `shape`, from `low` to `high` over the sea. `what` gets the middles of the voxels, as their
        places to the east, to the north and over the sea, and gives a kind for each as `body` wants them."""
        west, south, east, north = shape.bounds
        west, north, low = (math.floor(v * 8) / 8 for v in (west, north + 0.125, low))
        e = west + (np.arange(math.ceil((east - west) * 8)) + 0.5) / 8
        n = north - (np.arange(math.ceil((north - south) * 8)) + 0.5) / 8
        up = low + (np.arange(math.ceil((high - low) * 8)) + 0.5) / 8
        voxels = np.broadcast_to(what(e[None, :, None], n[:, None, None], up[None, None, :]), (len(n), len(e), len(up)))
        self.body(voxels, kinds, west, north, low)

    def _building(self, shape, low, eaves, look, roof, rise, wall, top, glass, storey, way):
        eighths = lambda v: int(round(v * 8))
        local = lambda p: (p[0] - self.west, self.north - p[1])
        run, x, z, off = 0, 0, 0, 0
        if rise < 0.2:
            roof, rise = FLAT, 0
        if roof == HIP:
            middle = polylabel(shape, 0.5)
            run = max(eighths(shape.exterior.distance(middle)), 1)
        elif roof in (DOME, CONE):
            middle = shape.centroid
            x, z = map(eighths, local(middle.coords[0]))
            far = [middle.distance(Point(p)) for p in shape.exterior.coords]
            run = max(eighths(max(far)), 1)
        elif roof in (GABLE, SHED):
            if way is None:
                box = list(shape.minimum_rotated_rectangle.exterior.coords)
                sides = [(box[n], box[n + 1]) for n in (0, 1)]
                (a, b) = min(sides, key=lambda s: math.dist(*s))
                way = math.atan2(b[1] - a[1], b[0] - a[0])
            across = (math.cos(way), -math.sin(way))
            along = [p[0] * across[0] + p[1] * across[1] for p in map(local, shape.exterior.coords)]
            x, z = (int(round(v * 4096)) for v in across)
            if roof == GABLE:
                off = eighths((min(along) + max(along)) / 2)
                run = max(eighths((max(along) - min(along)) / 2), 1)
            else:
                off, run = eighths(min(along)), max(eighths(max(along) - min(along)), 1)
        rings = [orient(shape).exterior, *orient(shape).interiors]
        words = [len(rings), eighths(low), eighths(eaves), eighths(rise), look, roof, number(wall), number(top),
                 number(glass), eighths(storey), run, x, z, off]
        for ring in rings:
            points = [tuple(map(eighths, local(p))) for p in ring.coords[:-1]]
            words += [len(points), *(v for p in points for v in p)]
        return words

    # Files

    def write(self, path):
        """Land that the engine reads. Its example `pack` makes it smaller."""
        heights = np.clip(np.round(self.height * 16), -32768, 32767).astype("<i2").tobytes()
        runs = roll(self.cover)
        words = [w for b in self.buildings + self.bodies for w in b]
        rows, columns = self.height.shape
        x, z = self.corner
        around, level, relief = self.around
        head = [x, z, columns, rows, self.spacing, self.fine, round(self.lake * 16), around, round(level * 16),
                round(relief * 16), len(self.trees), len(words), len(heights), len(runs)]
        trees = [w for e, n, kind, tall, wide in self.trees
                 for w in (int((e - self.west) * 8), int((self.north - n) * 8), kind, round(tall * 16), round(wide * 16))]
        with open(path, "wb") as file:
            file.write(b"lohko-real/1" + struct.pack(f"<{len(head)}i", *head) + heights + runs)
            file.write(np.array(trees + words, "<i4").tobytes())
        print(f"{path}: {columns * self.spacing} x {rows * self.spacing} m, {len(self.trees)} trees, "
              f"{len(self.buildings)} parts of buildings, {len(self.bodies)} bodies")

    def picture(self, box=None, scale=1.0):
        """The land from above, north up. `box` is west, south, east and north on the map; `scale` pixels for a metre."""
        west, south, east, north = box or (self.west, self.north - self.deep, self.west + self.wide, self.north)
        size = (round((east - west) * scale), round((north - south) * scale))
        table = np.array([[int(COLORS[n][k:k + 2], 16) for k in (1, 3, 5)] for n in sorted(COLORS)], np.uint8)
        # Twice as fine, and then smaller, for smooth edges.
        xs = ((west + (np.arange(2 * size[0]) + 0.5) / (2 * scale) - self.west) * self.fine).astype(int)
        ys = ((self.north - north + (np.arange(2 * size[1]) + 0.5) / (2 * scale)) * self.fine).astype(int)
        cover = self.cover[np.clip(ys, 0, self.cover.shape[0] - 1)[:, None], np.clip(xs, 0, self.cover.shape[1] - 1)]
        rgb = table[cover].astype(np.float32)
        slope_y, slope_x = np.gradient(ndimage.gaussian_filter(self.height, 1.0), self.spacing)
        light = np.clip(1 + 0.55 * (slope_x + slope_y), 0.72, 1.18)
        hy = np.clip(ys // (self.fine * self.spacing), 0, light.shape[0] - 1)
        hx = np.clip(xs // (self.fine * self.spacing), 0, light.shape[1] - 1)
        shade = light[hy[:, None], hx]
        shade[np.isin(cover, (SEA, LAKE))] = 1
        image = Image.fromarray(np.clip(rgb * shade[..., None], 0, 255).astype(np.uint8))
        draw = ImageDraw.Draw(image)
        pixel = lambda x, z: ((x + self.west - west) * 2 * scale, (z + north - self.north) * 2 * scale)
        for e, n, kind, tall, wide in self.trees:
            x, y = pixel(e - self.west, self.north - n)
            r = wide * scale * 0.85
            color = {MAPLE: "#d99a45", SPRUCE: "#466f45", PINE: "#5d8050"}.get(kind, "#6fa055")
            draw.ellipse((x - r, y - r, x + r, y + r), fill=color)
        for words in sorted(self.buildings, key=lambda w: w[2] + w[3]):
            count = words[14]
            points = [pixel(words[k] / 8, words[k + 1] / 8) for k in range(15, 15 + 2 * count, 2)]
            fill = "#c49f6e" if words[4] == DECK else "#e9c7ad" if words[4] != PLAIN else "#d3b8a6"
            draw.polygon(points, fill=fill, outline="#8d6b58")
        for voxels, kinds, left, upper, wide in self.seen:
            # The highest voxel of each column, with some shade by its height.
            high = voxels.shape[2] - 1 - np.argmax(voxels[:, :, ::-1] > 0, axis=2)
            top = np.take_along_axis(voxels, high[:, :, None], 2)[:, :, 0].astype(int)
            colors = np.array([[0, 0, 0], *([int(c[k:k + 2], 16) for k in (1, 3, 5)] for _, c in kinds)], float)
            shade = 0.8 + 0.3 * high / max(voxels.shape[2] - 1, 1)
            rgba = np.dstack([np.clip(colors[top] * shade[..., None], 0, 255), (top > 0) * 255.0]).astype(np.uint8)
            tile = Image.fromarray(rgba, "RGBA")
            wanted = [max(round(n * wide / 8 * 2 * scale), 1) for n in tile.size]
            tile = tile.resize(wanted, Image.BOX if wanted[0] < tile.size[0] else Image.NEAREST)
            image.paste(tile, tuple(round(v) for v in pixel(left - self.west, self.north - upper)), tile)
        return image.resize(size, Image.LANCZOS)


def roll(cover):
    """Runs of cells that are alike, or as in the row before."""
    flat = cover.reshape(-1)
    wide = cover.shape[1]
    count = len(flat)

    def ends(same):
        """For each cell, where the run of cells for which `same` holds ends."""
        stops = np.flatnonzero(~same)
        stops = np.append(stops, count)
        return stops[np.searchsorted(stops, np.arange(count))]

    above = np.zeros(count, bool)
    above[wide:] = flat[wide:] == flat[:-wide]
    above_ends = ends(above)
    changes = np.append(np.flatnonzero(flat[1:] != flat[:-1]) + 1, count)
    out = bytearray()
    n = 0
    while n < count:
        own = int(changes[np.searchsorted(changes, n, side="right")]) if n < changes[-1] else count
        other = int(above_ends[n])
        end = max(own, other)
        out.append(255 if other >= own else int(flat[n]))
        left = end - n - 1
        while left >= 128:
            out.append(left & 127 | 128)
            left >>= 7
        out.append(left)
        n = end
    return bytes(out)
