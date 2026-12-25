# Jam with ATOM

ATOM is an engine for games made of cells of any size. A game is a folder of text files: settings
in TOML, scripts in Koto, models and sounds. You need no Rust for that, only a built engine. If you are
an AI, read this page first, then the examples in `app/tests/apps/`, and *Apps* in `README.md`.

You have the source from the space *ATOM engine* in Kota (read-only; no account elsewhere needed), or
from the private repository `k0sti/atom` on GitHub, branch `jam`. Both are the same.

## Build

- **All:** Rust 1.90 or newer from <https://rustup.rs>, a graphics card with OpenGL 3.3, and the
  internet for the first build.
- **Linux:** a C linker (`sudo apt install build-essential`, or your system's `gcc`).
- **Mac:** `xcode-select --install`. **Windows:** the C++ Build Tools of Visual Studio, which the
  Rust installer offers.

**Build outside Kota's folders**, or gigabytes of build files go to everybody. Set this in each terminal:

    export CARGO_TARGET_DIR="$HOME/atom-target"          # Linux, Mac
    $env:CARGO_TARGET_DIR="$HOME/atom-target"            # Windows, PowerShell

Then, in the folder of the engine (the first build takes minutes, and about 2 GB):

    cargo run --release --locked -p atom-player -- app/tests/apps/plaza     # an example game
    cargo run --release --locked -p atom-game -- --bots 4                   # the marble race

## Open a game

`atom-player` opens any folder that has an `app.toml`, and writes its keys in the terminal. Drag to look
around, the wheel comes closer, F11 fills the screen, F10 turns the sound off, Esc quits. After a change in the
files, open it again. Faults come with file and line. Without a picture, `atom-app` does the same
faster, which suits AIs:

    cargo run --release --locked -p atom-app -- FOLDER --join 1 --press toggle   # writes the tree after it
    cargo run --release --locked -p atom-app -- FOLDER --test                    # plays tests/*.koto
    cargo run --release --locked -p atom-player -- FOLDER --screenshot a.png --after 3

| Example | Shows | | Example | Shows |
|---|---|---|---|---|
| `lamp` | the smallest: actors and one key | | `yard` | bodies, joints, light, sounds |
| `plaza` | blocks, walking, several people | | `quarry` | a huge land to dig in |
| `garden` | blocks with rules | | `road` | a car, and tests |
| `turret` | a model with moving parts | | `range` | cameras and rays, and tests |
| `menu`, `checklist` | only buttons and lists | | `guide` | a robot to talk to (needs keys) |

## Start your own

Copy `app/tests/apps/lamp` to your team's folder, `Teams/<team>/<game>`, and change `id` and `name` in its
`app.toml`. It works, but shows nothing yet. Give the lamp a form that one sees:

1. `models/lamp.koto`, in voxels: the middle of its floor, then its size:

        export make = |m|
          m.box (0, 0, 0), (8, 2, 8), 'steel'
          m.box (0, 2, 0), (2, 6, 2), 'steel'
          m.box (0, 8, 0), (6, 6, 6), m.material

2. `data/materials.toml`:

        steel = { colour = "#8b949f" }
        off = { colour = "#30343c" }
        on = { colour = "#ffd866" }

3. In `nodes/app.toml`, below `node.place`: `model.name = "lamp"` and `model.material = "off"`.
4. In `scripts/lamp.koto`, a second line in `on_toggle`:
   `me.set 'model.material', if me.get('on') then 'on' else 'off'`

Now Space lights it. For a world with ground and people, copy `plaza` instead. The language: <https://koto.dev>.

## Play together

A game with `shared = true` in `app.toml` can be opened for others. The host plays along:

    cargo run --release --locked -p atom-player -- FOLDER --host 0.0.0.0:7777

It writes an invitation. Send it to the others, with your computer's address in it. They need no copy of the game:

    cargo run --release --locked -p atom-player -- --join "ws://192.168.1.5:7777/#letters" --name Anna

Your firewall must let port 7777 in. The connection is not encrypted, so keep to a network that you trust.

## Tried and not tried

| | |
|---|---|
| **Works** | Linux (NixOS, x86-64), from a fresh copy: build, tests of the engine, example games and the marble race in a window, two players joined in `plaza` on one computer |
| **Mac, Windows** | Nobody has tried. In a window there is no sound and there are no gamepads |
| **Phone** | Not tried. The page below is served only to the computer it runs on |
| **Real gamepad** | Not tried in this version; the tests use virtual ones |
| **Two computers, internet** | Not tried |
| **Browser** | Partly, on Linux: the page opens and plays example apps. Its test did not finish: the huge land of `quarry` drew too slowly on a busy computer |
| **Speech, voices** | Not tried here. Speech needs keys of your own, and voices also a server and Nix: see `README.md` |

The page: `just web-app`, then <http://127.0.0.1:8080/app.html>. It needs `just`, Bun, `rustup target add
wasm32-unknown-unknown` and `cargo install wasm-bindgen-cli --version 0.2.130`, and builds into `target/` here, so
unset `CARGO_TARGET_DIR` and do it only in a copy outside Kota. Tell in the Stream how it went on yours.

## Change the engine or the marble race

Copy all of the source out of the read-only space; the parts find each other by their place. The rules of the
race are at the top of `game/src/play.rs`, its courses in `levels.rs`, its keys in `hands.rs`, and `--help`
lists its options. Always build with `--release`, and never run `cargo update`.

- Two people editing one file at once can get a conflict copy from Kota. Agree who has which.
- No passwords or keys in the spaces: every member can read them.
