# List recipes
default:
    @just --list

# Open the native demo; arguments as in `just demo --help`
demo *ARGS:
    cargo run --release -p atom-demo -- {{ARGS}}

# Play the marble race, with up to 6 gamepads; arguments as in `just game --help`
game *ARGS:
    cargo run --release -p atom-game -- {{ARGS}}

# Build the WebGL2 demo into web/pkg
build-web:
    cargo build --release -p atom-demo --lib --target wasm32-unknown-unknown
    wasm-bindgen --target web --no-typescript --out-dir web/pkg target/wasm32-unknown-unknown/release/atom_demo.wasm

# Build the worker for Kota's world-app page into dist/kota
build-kota:
    # Without this machine's paths in it.
    RUSTFLAGS="--remap-path-prefix=$HOME=" CARGO_TARGET_DIR=target/kota cargo build --release --locked -p atom-kota --lib --target wasm32-unknown-unknown
    wasm-bindgen --target web --no-typescript --remove-name-section --remove-producers-section --out-dir kota/pkg target/kota/wasm32-unknown-unknown/release/atom_kota.wasm
    bun kota/build.ts

# Serve the WebGL2 demo on http://127.0.0.1:8080 (PORT to change)
web: build-web
    cd web && bun run serve

# Draw a map of the huge terrain: FILE [X Z SPAN]
map *ARGS:
    cargo run --release -p atom-demo --example map -- {{ARGS}}

# Draw grown forms: FILE presets, FILE tree FROM TO [COUNT] to search seeds, or FILE tree SEED,SEED
forms *ARGS:
    cargo run --release -p atom-demo --example forms -- {{ARGS}}

# Copy Holodeck's simulation at a revision, from HOLODECK (default ~/work/holodeck)
vendor-sim REV:
    #!/usr/bin/env bash
    set -euo pipefail
    from="${HOLODECK:-$HOME/work/holodeck}"
    rev=$(git -C "$from" rev-parse --verify "{{REV}}^{commit}")
    new=$(mktemp -d)
    trap 'rm -r "$new"' EXIT
    # Both must be there before anything is replaced.
    for file in lib scene; do git -C "$from" show "$rev:sim/src/$file.rs" > "$new/$file.rs"; done
    cp "$new"/*.rs vendor/holodeck-sim/src/
    sed -i -E "s/at \`[0-9a-f]{40}\`/at \`$rev\`/" vendor/holodeck-sim/PROVENANCE.md
    echo "Now at $rev. Compare its Cargo.toml by hand, and run just test."

# Run the testbed natively and in the browser; writes output/testbed/index.html
test *ARGS: build-web
    cargo build --release -p atom-demo
    cd web && bun install --frozen-lockfile && bun run test {{ARGS}}

# Its checks alone: no display or browser
test-quick:
    cargo test --workspace

# Native benchmark (add --json FILE to save)
bench *ARGS:
    cargo run --release -p atom-demo -- --bench {{ARGS}}

# Native and WebGL2 benchmarks side by side, in output/benchmark.md
bench-all: (test "--bench")

# Format, lint and test
check: test
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo clippy -p atom-demo -p atom-kota --target wasm32-unknown-unknown -- -D warnings
