# List recipes
default:
    @just --list

# Open the native demo; arguments as in `just demo --help`
demo *ARGS:
    cargo run --release -p atom-demo -- {{ARGS}}

# Build the WebGL2 demo into web/pkg
build-web:
    cargo build --release -p atom-demo --lib --target wasm32-unknown-unknown
    wasm-bindgen --target web --no-typescript --out-dir web/pkg target/wasm32-unknown-unknown/release/atom_demo.wasm

# Serve the WebGL2 demo on http://127.0.0.1:8080 (PORT to change)
web: build-web
    cd web && bun run serve

# Draw a map of the huge terrain: FILE [X Z SPAN]
map *ARGS:
    cargo run --release -p atom-demo --example map -- {{ARGS}}

# Unit and mesh tests
test:
    cargo test --workspace

# Compare native and WebGL2 images
e2e *ARGS: build-web
    cargo build --release -p atom-demo
    cd web && bun install --frozen-lockfile && bun run e2e {{ARGS}}

# Native benchmark (add --json FILE to save)
bench *ARGS:
    cargo run --release -p atom-demo -- --bench {{ARGS}}

# Native and WebGL2 benchmarks side by side, in output/benchmark.md
bench-all: (e2e "--bench")

# Format, lint and test
check: test
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo clippy -p atom-demo --target wasm32-unknown-unknown -- -D warnings
