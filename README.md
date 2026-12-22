# ATOM — Advanced Terrain Optimized Model

A recursive octree world model. The `atom` crate at the root has no
dependencies and holds cells, addresses and payloads (empty, voxel, polygon
model). Scenes, meshing and rendering live in `demo/`. The design is in the
Kota space ATOM, `Design/ATOM.md`.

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

## LOD and the huge terrain

`demo/src/terrain.rs` generates any cell at any LOD from a seed. Waves too
short for a LOD are left out of it. `demo/src/world.rs` streams the world as
one ATOM tree:

- An octree node is a chunk, drawn with the cells five levels below it
  (32 per side). Chunks near the camera split into eight, down to ¼-metre cells,
  two levels below one metre.
- Where a chunk stops, cells that the surface passes through would split forever.
  Each gets a polygon model of the surface instead: two sloped triangles, cut to
  the cell. Equal shapes share one model. A finer chunk asks the height function
  again, so the slopes gain detail as you come closer.
- Trees are recursive tetrahedra. Where their recursion stops, a model shows up
  to two more levels. In chunks with cells up to four times a tree's size, trees
  are added to the mesh as models with less recursion; farther away they vanish.
- A chunk stays visible until all eight finer ones are ready, so the drawn
  chunks always cover the world exactly once. Loading gets 6 ms per frame,
  nearest first.
- Merging a chunk prunes its finer cells and frees their meshes.
- Chunk sides stay closed a few cells below the surface, and chunk tops have lids
  where the surface goes on above them. This hides the steps between LODs.
- Chunks are drawn relative to a point near the camera, as f32 is too coarse for
  the world. Logarithmic depth covers 10,000 km.

## Tests

    just check         # unit and mesh tests, formatting, lints
    just e2e           # same scenes in native GL and WebGL2, compared by pixel

The mesh tests check that surfaces are closed and enclose exactly the drawn
cells, also where levels of detail meet. The world tests check that streaming
never leaves holes or overlapping chunks, ends in the same view in any loading order, and
frees what it leaves. `e2e` also looks straight down on the huge terrain and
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

- The tree is not shared or compressed: every cell is stored.
- Chunks load on the main thread, so fast flight at low altitude shows coarse
  ground until loading catches up. LODs switch without a blend.
- The huge terrain is a heightmap: no caves or overhangs, and no edits.
- Trees stand on heights that are multiples of 16 metres, to fit the octree. On
  slopes this gives them steep stone bases or pits.
- In the small scenes, a moved camera rebuilds the whole mesh.
- Faces of different sizes meet in T-junctions, which can show as single-pixel
  specks.
- The wasm-bindgen version in `demo/Cargo.toml` must equal the installed CLI.
