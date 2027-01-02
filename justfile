# List recipes
default:
    @just --list

# Open the native demo; arguments as in `just demo --help`
demo *ARGS:
    cargo run --release -p lohko-demo -- {{ARGS}}

# Open an app from its folder in a window; arguments as in `just play`
play *ARGS:
    cargo run --release -q -p lohko-player -- {{ARGS}}

# Open an app from its folder, without a picture; arguments as in `just open`
open *ARGS:
    cargo run --release -q -p lohko-app -- {{ARGS}}

# Let Claude build in a meadow on this computer: ask it for a hut. WORLD is a copy of the meadow, and
# WORLD.json keeps what it builds. SHELF has things to build with, from `just studio-model`. STUDIO makes
# new ones: a folder, or HOST:FOLDER on another computer
mcp WORLD="output/meadow" SHELF="output/shelf" STUDIO=env("LOHKO_STUDIO", "studio"):
    cargo build --release -q -p lohko-mcp
    mkdir -p "$(dirname "{{WORLD}}")" "{{SHELF}}"
    [ -e "{{WORLD}}" ] || cp -r mcp/world "{{WORLD}}"
    claude --mcp-config "{\"mcpServers\":{\"lohko\":{\"command\":\"$PWD/target/release/lohko-mcp\",\"args\":[\"$(realpath "{{WORLD}}")\",\"--save\",\"$(realpath "{{WORLD}}").json\",\"--shelf\",\"$(realpath "{{SHELF}}")\",\"--studio\",\"{{STUDIO}}\"]}}}" --allowedTools mcp__lohko

# Build what the page web/app.html needs into web/pkg
build-app PROFILE="release": packages
    cargo build --profile {{PROFILE}} -p lohko-app --lib --target wasm32-unknown-unknown
    wasm-bindgen --target web --no-typescript --out-dir web/pkg target/wasm32-unknown-unknown/{{PROFILE}}/lohko_app.wasm
    cd web && bun build voice.js --outfile pkg/voice.js --minify

# Serve the page that opens apps, on http://127.0.0.1:8080/app.html (PORT to change)
web-app: build-app
    cd web && bun run serve

# Test that the page does the same as the native command. `just test-app quick` builds much faster
test-app PROFILE="release": (build-app PROFILE)
    cargo build --profile {{PROFILE}} -p lohko-app
    cd web && PROFILE={{PROFILE}} bun run test:app

# Collect what a page around an app needs, in dist/space: `space.js` there tells how
build-space: build-app
    rm -rf dist/space
    mkdir -p dist/space/pkg
    cp web/app.html web/app.js web/grower.js web/loading.js web/meter.js web/tabs.js web/bubbles.js web/trip.js web/chat.js web/loading.css web/speaker.js web/space.js dist/space/
    cp web/pkg/lohko_app.js web/pkg/lohko_app_bg.wasm dist/space/pkg/
    cd dist/space && sha256sum app.html app.js grower.js loading.js meter.js tabs.js bubbles.js trip.js chat.js loading.css speaker.js space.js pkg/* > SHA256SUMS

# Collect the page of one app, as a web address serves it: in dist/page, with BUILD.json. Whoever
# serves it puts the address of these files where `page.html` has {{{{engine}}
build-page PROFILE="release":
    # Without this machine's paths in it.
    RUSTFLAGS="--remap-path-prefix=$HOME=" CARGO_TARGET_DIR=target/page cargo build --profile {{PROFILE}} --locked -p lohko-app --lib --target wasm32-unknown-unknown
    wasm-bindgen --target web --no-typescript --remove-name-section --remove-producers-section --out-dir web/pkg target/page/wasm32-unknown-unknown/{{PROFILE}}/lohko_app.wasm
    bun web/build-page.ts

# Put an app and its kits in a folder that any web server can serve
export APP TO: build-page
    bun web/export.ts "$(realpath {{APP}})" {{TO}}

# Test the page of one app, against a server that does as Kota
test-page PROFILE="release": packages (build-page PROFILE)
    cd web && bun page.test.ts

# Play the tests of the apps in Kota, and check that the engine has nothing of theirs
test-apps FOLDER="~/kota/personal/atom/Apps":
    LOHKO_APPS="$(realpath {{FOLDER}})" cargo test --profile quick -p lohko-app --test all apps::

# Test rooms with places and links, as web/rooms.ts serves them: see web/rooms-check.md
test-rooms: build-app
    cargo build --release -p lohko-app
    bun test web/chat.test.ts web/meter.test.ts web/tabs.test.ts web/bubbles.test.ts web/rooms.test.ts web/room-auth.test.ts web/room-ui.test.js
    bun web/rooms.page.ts
    bun web/chat.page.ts

# The pages of lohko.app, an app in web/site/app, on http://127.0.0.1:8080
site: build-app
    bun web/site/build.ts --serve

# The same for a web server, in dist/site. Its `_headers` tells what the server must send
build-site:
    # Without this machine's paths in it, as everybody can get the file.
    RUSTFLAGS="--remap-path-prefix=$HOME=" CARGO_TARGET_DIR=target/site cargo build --release --locked -p lohko-app --lib --target wasm32-unknown-unknown
    wasm-bindgen --target web --no-typescript --remove-name-section --remove-producers-section --out-dir target/site/pkg target/site/wasm32-unknown-unknown/release/lohko_app.wasm
    bun web/site/build.ts --engine target/site/pkg

# Build the pages and put them on https://lohko.app: whatever is in the working tree. HOST is the
# server, over SSH as root, whose web server shows the folder
deploy-site HOST="nexus": build-site
    rsync -rlt --checksum --delay-updates --delete-delay --chmod=D755,F644 --itemize-changes dist/site/ root@{{HOST}}:/var/lib/lohko-www/
    curl -fsS -o /dev/null -w 'https://lohko.app answers %{http_code}\n' https://lohko.app/

# Test the pages: each one opens, and links, back, copying and examples work in a browser
test-site: build-app
    cargo run --release -p lohko-app -- web/site/app --test
    cd web && bun site/test.ts

# Build the WebGL2 demo into web/pkg
build-web:
    cargo build --release -p lohko-demo --lib --target wasm32-unknown-unknown
    wasm-bindgen --target web --no-typescript --out-dir web/pkg target/wasm32-unknown-unknown/release/lohko_demo.wasm

# Build the worker for Kota's world-app page into dist/kota
build-kota:
    # Without this machine's paths in it.
    RUSTFLAGS="--remap-path-prefix=$HOME=" CARGO_TARGET_DIR=target/kota cargo build --release --locked -p lohko-kota --lib --target wasm32-unknown-unknown
    wasm-bindgen --target web --no-typescript --remove-name-section --remove-producers-section --out-dir kota/pkg target/kota/wasm32-unknown-unknown/release/lohko_kota.wasm
    bun kota/build.ts

# Serve the WebGL2 demo on http://127.0.0.1:8080 (PORT to change)
web: build-web
    cd web && bun run serve

# Draw a map of the huge terrain: FILE [X Z SPAN]
map *ARGS:
    cargo run --release -p lohko-demo --example map -- {{ARGS}}

# Draw grown forms: FILE presets, FILE tree FROM TO [COUNT] to search seeds, or FILE tree SEED,SEED
forms *ARGS:
    cargo run --release -p lohko-demo --example forms -- {{ARGS}}

# Copy Holodeck's cars at a revision, from HOLODECK (default ~/work/holodeck)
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
    # The world they drive in is in the crate itself: see PROVENANCE.md.
    sed -i -E 's/\b[a-z]+_sim::/crate::/g' "$new"/*.rs
    cp "$new"/*.rs vendor/holodeck-vehicle/src/
    sed -i -E "s/at \`[0-9a-f]{40}\`/at \`$rev\`/" vendor/holodeck-vehicle/PROVENANCE.md
    echo "Now at $rev. Run just test."

# Run the testbed natively and in the browser; writes output/testbed/index.html
test *ARGS: packages build-web
    cargo build --release -p lohko-demo
    cd web && bun run test {{ARGS}}

# What the pages and their tests need. A recipe of its own, so that two at once don't both install it
[private]
packages:
    cd web && bun install --frozen-lockfile

# What to run after a change: lints, and all tests but the slow ones. No display or browser
[parallel]
quick: lint tests

# All tests but the slow ones
[private]
tests:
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
    cargo run --release -p lohko-demo -- --bench {{ARGS}}

# Native and WebGL2 benchmarks side by side, in output/benchmark.md
bench-all: (test "--bench")

# Everything, before a merge into a shared branch or a push: `quick`, the slow tests and the browser.
# All at once: cargo builds one after the other, and the tests of one run while it builds the next
[parallel]
check: lint lint-web tests slow test test-app

[private]
lint-web:
    cargo clippy -p lohko-app -p lohko-demo -p lohko-kota --target wasm32-unknown-unknown -- -D warnings

# Build the player and the host with the voices of people. WebRTC is large: 721 MB, once
voice:
    #!/usr/bin/env bash
    set -euo pipefail
    glib="$(nix build nixpkgs#glib.dev --no-link --print-out-paths)"
    nix shell nixpkgs#clang nixpkgs#pkg-config -c env CXX=clang++ PKG_CONFIG_PATH="$glib/lib/pkgconfig" \
        cargo build --release -p lohko-services -p lohko-player --features lohko-services/voice,lohko-player/voice

# Test talking to the guide robot in a browser, and with LOHKO_LIVEKIT also the voices
test-talk: build-app
    if [ -n "${LOHKO_LIVEKIT:-}" ]; then just voice; else cargo build --release -p lohko-services; fi
    cd web && bun run test:talk

# Test that two hear each other through a server of LiveKit, as LOHKO_LIVEKIT=ws://127.0.0.1:7880
test-voice:
    #!/usr/bin/env bash
    set -euo pipefail
    glib="$(nix build nixpkgs#glib.dev --no-link --print-out-paths)"
    nix shell nixpkgs#clang nixpkgs#pkg-config -c env CXX=clang++ PKG_CONFIG_PATH="$glib/lib/pkgconfig" \
        cargo test --release -p lohko-services --features voice --lib -- --nocapture

# Paint ideas over views of Lohko and make models of them, on http://127.0.0.1:8090: see studio/README.md
studio: build-app
    cargo build --release -p lohko-app
    cd studio && LD_LIBRARY_PATH="/run/opengl-driver/lib:${LD_LIBRARY_PATH:-}" uv run --locked server.py

# Write all rounds of the studio as examples to learn from and compare with, each in a folder of FOLDER
studio-export FOLDER:
    cargo build --release -p lohko-app
    cd studio && uv run --locked python export.py "{{absolute_path(FOLDER)}}"

# Make examples of the single things in a list, as studio/first-ten.toml, each in a folder of FOLDER
studio-things LIST FOLDER:
    cargo build --release -p lohko-app
    cd studio && LD_LIBRARY_PATH="/run/opengl-driver/lib:${LD_LIBRARY_PATH:-}" uv run --locked things.py "{{absolute_path(LIST)}}" "{{absolute_path(FOLDER)}}"

# Paint one thing by itself, with a clear background: `just studio-picture boat.png "A small boat" --old photo.jpg --seed 3`
studio-picture OUT WORDS *MORE:
    cd studio && LD_LIBRARY_PATH="/run/opengl-driver/lib:${LD_LIBRARY_PATH:-}" uv run --locked python make.py picture "{{absolute_path(OUT)}}" {{quote(WORDS)}} {{MORE}}

# Make a model of cells from a picture with a clear background, so many METRES high, in FOLDER: see studio/README.md
studio-model PICTURE METRES FOLDER *MORE:
    cd studio && uv run --locked python make.py model "{{absolute_path(PICTURE)}}" {{METRES}} "{{absolute_path(FOLDER)}}" {{MORE}}

# Put an example with cells into a game of ../lohko-games: see studio/README.md
studio-take EXAMPLE GAME:
    cargo build --release -p lohko-app
    cd studio && uv run --locked python games.py "{{absolute_path(EXAMPLE)}}" "{{GAME}}"

# Test the studio, without a graphics card or an account
test-studio:
    cargo build --release -p lohko-app
    cd studio && uv run --locked python -m unittest test

# A tank of water, rock, sand and small life: `just aquarium run --seed 8 --out output/aquarium`, and see aquarium/README.md
aquarium *ARGS:
    cargo run --release -q -p lohko-aquarium -- {{ARGS}}

# Teach the world function of the aquarium anew, simple tanks first. It takes some minutes on all processors
aquarium-teach:
    cargo run --release -q -p lohko-aquarium -- teach --out aquarium/src/function/world.bin --log aquarium/teaching.txt

# The page of the aquarium, in dist/aquarium, for any web server
build-aquarium:
    cargo build --release -p lohko-aquarium --lib --target wasm32-unknown-unknown
    mkdir -p dist/aquarium
    cp aquarium/web/index.html dist/aquarium/
    cp target/wasm32-unknown-unknown/release/lohko_aquarium.wasm dist/aquarium/aquarium.wasm

# Serve it on http://127.0.0.1:8080 (PORT to change)
web-aquarium: build-aquarium
    cd dist/aquarium && python3 -m http.server "${PORT:-8080}" --bind 127.0.0.1
