# ATOM — Advanced Terrain Optimized Model

A recursive octree world model. The `atom` crate at the root has no
dependencies and holds cells, addresses and payloads (empty, voxel, polygon
model). Scenes, meshing and rendering live in `demo/`. The design is in the
Kota space ATOM, `Design/ATOM.md`.

## Demo

    just demo          # native window, OpenGL 3.3
    just web           # WebGL2 on http://127.0.0.1:8080

Both shells run the same Rust code. Scenes: `terrain` (voxels), `sierpinski`
(a tetrahedron model standing in for its own recursive interior) and `world`
(both). Cells split when nearer than *detail* times their size. Drag to turn,
wheel to zoom; `just demo --help` lists keys and options.

## Tests

    just check         # unit and mesh tests, formatting, lints
    just e2e           # same scenes in native GL and WebGL2, compared by pixel

The mesh tests check that surfaces are closed and enclose exactly the drawn
cells, also where levels of detail meet. `e2e` needs a display and Chromium
(`CHROMIUM=path`; `SOFTWARE_GL=1` for machines without a GPU).

## Benchmark

    just bench         # native
    just bench-all     # native and WebGL2 side by side, output/benchmark.md

Times are medians of nine samples. The CPU cases also compare checksums of
their results between native and wasm. Frame cases draw 1280×720 offscreen and
read one pixel back to wait for the GPU.

## Limits

- The tree is not shared or compressed: every cell is stored.
- A moved camera rebuilds the whole mesh.
- Faces of different sizes meet in T-junctions, which can show as single-pixel
  specks.
- The wasm-bindgen version in `demo/Cargo.toml` must equal the installed CLI.
