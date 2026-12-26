# List recipes
default:
    @just --list

# Open the native demo; arguments as in `just demo --help`
demo *ARGS:
    cargo run --release -p atom-demo -- {{ARGS}}

# Play the marble race, with up to 6 gamepads; arguments as in `just game --help`
game *ARGS:
    cargo run --release -p atom-game -- {{ARGS}}

# Open an app from its folder in a window; arguments as in `just play`
play *ARGS:
    cargo run --release -q -p atom-player -- {{ARGS}}

# Open an app from its folder, without a picture; arguments as in `just open`
open *ARGS:
    cargo run --release -q -p atom-app -- {{ARGS}}

# Build what the page web/app.html needs into web/pkg
build-app PROFILE="release":
    cargo build --profile {{PROFILE}} -p atom-app --lib --target wasm32-unknown-unknown
    wasm-bindgen --target web --no-typescript --out-dir web/pkg target/wasm32-unknown-unknown/{{PROFILE}}/atom_app.wasm
    cd web && bun install --frozen-lockfile && bun build voice.js --outfile pkg/voice.js --minify

# Serve the page that opens apps, on http://127.0.0.1:8080/app.html (PORT to change)
web-app: build-app
    cd web && bun run serve

# Test that the page does the same as the native command. `just test-app quick` builds much faster
test-app PROFILE="release": (build-app PROFILE)
    cargo build --profile {{PROFILE}} -p atom-app
    cd web && bun install --frozen-lockfile && PROFILE={{PROFILE}} bun run test:app

# Collect what a page around an app needs, in dist/space: `space.js` there tells how
build-space: build-app
    rm -rf dist/space
    mkdir -p dist/space/pkg
    cp web/app.html web/app.js web/speaker.js web/space.js dist/space/
    cp web/pkg/atom_app.js web/pkg/atom_app_bg.wasm dist/space/pkg/
    cd dist/space && sha256sum app.html app.js speaker.js space.js pkg/* > SHA256SUMS

# Play the tests of the apps in Kota, and check that the engine has nothing of theirs
test-apps FOLDER="~/kota/personal/atom/Apps":
    ATOM_APPS="$(realpath {{FOLDER}})" cargo test --profile quick -p atom-app --test all apps::

# Build the marble race for a browser into dist/race
build-race:
    cargo build --release -p atom-game --bin atom-game --target wasm32-unknown-unknown
    rm -rf dist/race
    wasm-bindgen --target web --no-typescript --out-name race --out-dir dist/race/pkg target/wasm32-unknown-unknown/release/atom-game.wasm
    cp game/web/index.html game/web/page.js web/speaker.js dist/race/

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

# Copy Holodeck's cars at a revision, as `vendor-sim` does
vendor-car REV:
    #!/usr/bin/env bash
    set -euo pipefail
    from="${HOLODECK:-$HOME/work/holodeck}"
    rev=$(git -C "$from" rev-parse --verify "{{REV}}^{commit}")
    new=$(mktemp -d)
    trap 'rm -r "$new"' EXIT
    for file in drivetrain input m params path tire vehicle; do
        git -C "$from" show "$rev:vehicle/src/$file.rs" > "$new/$file.rs"
    done
    cp "$new"/*.rs vendor/holodeck-vehicle/src/
    sed -i -E "s/at \`[0-9a-f]{40}\`/at \`$rev\`/" vendor/holodeck-vehicle/PROVENANCE.md
    echo "Now at $rev. Run just test."

# Run the testbed natively and in the browser; writes output/testbed/index.html
test *ARGS: build-web
    cargo build --release -p atom-demo
    cd web && bun install --frozen-lockfile && bun run test {{ARGS}}

# What to run after a change: lints, and all tests but the slow ones. No display or browser
quick: lint
    cargo test --profile quick --workspace --lib --bins --tests

# The slow tests, whose names begin with `slow_`
slow:
    cargo test --profile quick --workspace --lib --bins --tests -- --ignored slow_

# Format and lints
lint:
    cargo fmt --all --check
    cargo clippy --profile quick --workspace --all-targets -- -D warnings

# Native benchmark (add --json FILE to save)
bench *ARGS:
    cargo run --release -p atom-demo -- --bench {{ARGS}}

# Native and WebGL2 benchmarks side by side, in output/benchmark.md
bench-all: (test "--bench")

# Everything, before a merge into a shared branch or a push: `quick`, the slow tests and the browser
check: quick slow test test-app
    cargo clippy -p atom-app -p atom-demo -p atom-game -p atom-kota --target wasm32-unknown-unknown -- -D warnings

# Build the player and the host with the voices of people. WebRTC is large: 721 MB, once
voice:
    #!/usr/bin/env bash
    set -euo pipefail
    glib="$(nix build nixpkgs#glib.dev --no-link --print-out-paths)"
    nix shell nixpkgs#clang nixpkgs#pkg-config -c env CXX=clang++ PKG_CONFIG_PATH="$glib/lib/pkgconfig" \
        cargo build --release -p atom-services -p atom-player --features atom-services/voice,atom-player/voice

# Test talking to the guide robot in a browser, and with ATOM_LIVEKIT also the voices
test-talk: build-app
    if [ -n "${ATOM_LIVEKIT:-}" ]; then just voice; else cargo build --release -p atom-services; fi
    cd web && bun run test:talk

# Test that two hear each other through a server of LiveKit, as ATOM_LIVEKIT=ws://127.0.0.1:7880
test-voice:
    #!/usr/bin/env bash
    set -euo pipefail
    glib="$(nix build nixpkgs#glib.dev --no-link --print-out-paths)"
    nix shell nixpkgs#clang nixpkgs#pkg-config -c env CXX=clang++ PKG_CONFIG_PATH="$glib/lib/pkgconfig" \
        cargo test --release -p atom-services --features voice --lib -- --nocapture
