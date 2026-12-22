# ATOM — Advanced Terrain Optimized Model

A recursive octree world model. The `atom` crate at the root has no
dependencies and holds cells, addresses and payloads (empty, voxel, polygon
model). Scenes, meshing and rendering live in `demo/`. The design is in the
Kota space ATOM, `Design/ATOM.md`.

## Turned and shared cells

- `Transform` is one of the 48 turns and flips of a cube. Models and finer cells
  are stored once and placed with a transform; `Cell::turned` copies nothing
  below the cell. `CellRef` reads a tree through the turns on the way.
- A model's material is not part of its shape, so one shape serves them all.
- `Pool` finds equal parts. It stores one canonical form of each model and each
  group of eight cells, up to a chosen symmetry: none, the eight that keep up
  as up, or all 48.
- Changing a cell first copies what it shares, so other cells never change.
- `Function` is a stub for cells made by a function. It is stored, shared and
  turned, but nothing evaluates it: the cell shows its payload.

The small scenes share turned cells and models. The huge terrain shares turned
models, but cells only in the same orientation, as looking for turned ones would
slow loading. Its cells take about half the memory or less than without sharing.

## Demo

    just demo          # native window, OpenGL 3.3
    just web           # WebGL2 on http://127.0.0.1:8080

Both shells run the same Rust code. Cells split when nearer than *detail*
times their size. Scenes:

- `huge`: generated terrain, 2^22 metres (4,194 km) per side with cells down to
  ¼ metre, streamed around the camera.
  WASD flies, Space and C go up and down, Shift is faster.
- `terrain`: a small voxel terrain, built whole.
- `sierpinski`: a tetrahedron model standing in for its own recursive interior.
- `world`: both of those.

Drag to turn, wheel to zoom; `just demo --help` lists keys and options.

## Debug panel

Both shells have a panel for the huge scene (F1 hides the native one). It sets
how many times a 1 m voxel is halved (0 to 3), the size and shape of the land,
the density and size of trees, bushes and grass, and how trees grow. The world
is made anew when a slider is released. Subdivisions show only near the ground;
the panel can take you there. Coarser voxels also bring coarser plants nearby.

    just demo --set subdivisions=3 --set trees=2    # `--help` lists all

All parameters come from the table in `demo/src/params.rs`. The defaults give the
same world as before there were parameters.

## LOD and the huge terrain

`demo/src/landscape.rs` gives the height and climate at any point from a seed,
and `demo/src/terrain.rs` makes cells of them at any LOD. Waves too short for a
LOD are left out of it. `demo/src/world.rs` streams the world as
one ATOM tree:

- An octree node is a chunk, drawn with the cells five levels below it
  (32 per side). Chunks near the camera split into eight, down to ¼-metre cells
  unless the *subdivisions* parameter says otherwise.
- Where a chunk stops, cells that the surface passes through would split forever.
  Each gets a polygon model of the surface instead: two sloped triangles, cut to
  the cell. Equal shapes share one model. A finer chunk asks the height function
  again, so the slopes gain detail as you come closer.
- The GPU builds most of the surface from patches of 12 bytes
  (`demo/src/patch.rs`): a predefined square of two triangles, whose four corners
  are moved to one of 257 heights each. Walls along chunk sides are patches too.
  Only squares cut by a chunk's top or bottom are ordinary mesh. A view takes
  about 50 MB of meshes and patches, a seventh of what meshes alone took.
- A chunk stays visible until all eight finer ones are ready, so the drawn
  chunks always cover the world exactly once. Loading gets 6 ms per frame,
  nearest first.
- Merging a chunk prunes its finer cells and frees their meshes.
- Chunk sides stay closed a few cells below the surface, and chunk tops have lids
  where the surface goes on above them. This hides the steps between LODs.
- Chunks are drawn relative to a point near the camera, as f32 is too coarse for
  the world. Logarithmic depth covers 10,000 km.

## Biomes and plants

Continents, temperature and moisture vary over hundreds of kilometres. Together
with height they give ice, tundra, taiga, mixed forest, steppe, savanna, jungle,
swamp and desert, with colours that blend across borders. Some also have their
own landforms: dunes, terraced red rock, swamp pools, and volcanoes with lava
lakes. Rivers cut valleys to the sea.

`demo/src/plants.rs` grows 16 kinds of trees, bushes, grass, flowers and rocks
from random numbers, in three variants and four levels of detail each. They are
drawn as instances and are not cells of the tree, so they can stand anywhere on
the drawn surface. Coarser chunks show fewer, larger plants from among those of
finer ones. Trees show to about 6 km; beyond that, forests only colour the ground.

    just map output/map.png                        # the whole world
    just map output/map.png 2100000 2100000 500000 # X Z SPAN, in metres

## Tests

    just check         # unit and mesh tests, formatting, lints
    just e2e           # same scenes in native GL and WebGL2, compared by pixel

The core tests check that turned and shared cells look exactly like plain ones.
The mesh tests check that surfaces are closed and enclose exactly the drawn
cells, also where levels of detail meet. The world tests check that streaming
never leaves holes or overlapping chunks, ends in the same view in any loading order, and
frees what it leaves. They also check that plants stand on the ground
and that patches show the same surface as the cells. `e2e` also looks straight down on the huge terrain and
fails if any pixel is uncovered. It needs a display and Chromium
(`CHROMIUM=path`; `SOFTWARE_GL=1` for machines without a GPU).

## Benchmark

    just bench         # native
    just bench-all     # native and WebGL2 side by side, output/benchmark.md

Times are medians of nine samples. The CPU cases also compare checksums of
their results between native and wasm. Frame cases draw 1280×720 offscreen and
read one pixel back to wait for the GPU.

Run it on an idle machine and not right after compiling: loading the huge
terrain has measured 80% slower then.

## Limits

- Surface patches are for heightmaps within a chunk; other models use meshes.
- Chunks load on the main thread, so fast flight at low altitude shows coarse
  ground until loading catches up. LODs switch without a blend.
- The huge terrain is a heightmap: no caves or overhangs, and no edits.
- Rivers run at sea level only; valleys in higher land are dry. There are no
  lakes above the sea.
- In the small scenes, a moved camera rebuilds the whole mesh.
- Faces of different sizes meet in T-junctions, which can show as single-pixel
  specks.
- The wasm-bindgen version in `demo/Cargo.toml` must equal the installed CLI.
