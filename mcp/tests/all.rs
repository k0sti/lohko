//! An AI's way through a world: over MCP, and then by what is in the save.

use std::path::{Path, PathBuf};

use base64::{Engine, prelude::BASE64_STANDARD};
use lohko_app::{App, Brick, open_folder, write_save};
use lohko_mcp::{rpc, world::World};
use serde_json::{Value as Json, json};

fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("world")
}

/// A save that goes away again.
struct File(PathBuf);

impl File {
    fn new(name: &str) -> Self {
        let name = format!("lohko-mcp-{}-{name}.json", std::process::id());
        Self(std::env::temp_dir().join(name))
    }

    /// The world as another program opens it.
    fn open(&self) -> App {
        let text = std::fs::read_to_string(&self.0).expect("it was saved");
        App::open(open_folder(&folder()).unwrap(), &text).unwrap()
    }
}

impl Drop for File {
    fn drop(&mut self) {
        _ = std::fs::remove_file(&self.0);
    }
}

fn ask(world: &mut World, method: &str, params: Json) -> Json {
    let request = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    let answer = rpc::answer(world, &request.to_string()).expect("it wants an answer");
    serde_json::from_str(&answer).unwrap()
}

/// What a tool says, and if it went well.
fn call(world: &mut World, name: &str, with: Json) -> (String, bool) {
    let answer = ask(
        world,
        "tools/call",
        json!({"name": name, "arguments": with}),
    );
    let result = &answer["result"];
    let text = result["content"][0]["text"].as_str().expect("a text");
    (text.to_owned(), result["isError"] == false)
}

fn done(world: &mut World, name: &str, with: Json) -> String {
    let (text, well) = call(world, name, with);
    assert!(well, "{text}");
    text
}

fn count(app: &App) -> std::collections::BTreeMap<String, usize> {
    app.blocks(app.layers()[0].id)
}

fn at(app: &App, place: [f64; 3]) -> String {
    app.block(app.layers()[0].id, place).0
}

/// 6 by 5 m, with a door to the south, a window to the east and a roof.
fn hut(walls: &str) -> Json {
    json!([
        {"shape": "box", "from": [0, 0, 0], "to": [6, 0.5, 5], "block": "cobble"},
        {"shape": "box", "from": [0, 0.5, 0], "to": [6, 3, 5], "block": walls, "style": "walls", "size": 0.5},
        {"shape": "box", "from": [2.5, 0.5, 4.5], "to": [3.5, 2.5, 5], "block": "empty"},
        {"shape": "box", "from": [5.5, 1.5, 2], "to": [6, 2.5, 3], "block": "glass"},
        {"shape": "pyramid", "from": [-0.5, 3, -0.5], "to": [6.5, 6, 5.5], "block": "thatch", "size": 0.5},
        {"shape": "blocks", "at": [[3, 2.75, 1]], "block": "lamp", "size": 0.25},
    ])
}

#[test]
fn a_hut_is_built_changed_and_taken_back() {
    let file = File::new("hut");
    let mut world = World::open(&folder(), Some(file.0.clone())).unwrap();
    let spot = json!([-3, 1.5, -2]);
    let text = done(
        &mut world,
        "build",
        json!({"name": "Hut", "at": spot, "parts": hut("planks")}),
    );
    assert!(text.contains("Build 1, \"Hut\", stands"), "{text}");
    assert!(
        text.contains("from [-3.5, 1.5, -2.5] to [3.5, 7.5, 3.5]"),
        "{text}"
    );

    let saved = file.open();
    // The floor and a wall, the door and the room, the window and the roof.
    assert_eq!(at(&saved, [0.1, 1.6, 0.1]), "cobble");
    assert_eq!(at(&saved, [-2.9, 3.0, 0.1]), "planks");
    assert_eq!(at(&saved, [0.1, 3.0, 2.8]), "empty");
    assert_eq!(at(&saved, [0.1, 3.0, 0.1]), "empty");
    assert_eq!(at(&saved, [2.9, 3.5, 0.5]), "glass");
    assert_eq!(at(&saved, [0.1, 5.0, 0.4]), "thatch");
    let first = count(&saved);

    let plan = done(&mut world, "map", json!({"cut": 3.2, "wide": 8}));
    assert!(
        plan.contains("P planks") && plan.contains("G glass"),
        "{plan}"
    );

    // Of brick instead: the old one is gone.
    let with = json!({"name": "Hut", "at": spot, "parts": hut("brick"), "replace": 1});
    done(&mut world, "build", with);
    let saved = file.open();
    assert_eq!(at(&saved, [-2.9, 3.0, 0.1]), "brick");
    let second = count(&saved);
    assert_eq!(second.get("planks"), None);
    assert_eq!(second["brick"], first["planks"]);

    // Back to the first, to nothing, and to the first again.
    done(&mut world, "undo", json!({}));
    assert_eq!(count(&file.open()), first);
    done(&mut world, "undo", json!({}));
    let empty = count(&file.open());
    assert!(empty.is_empty(), "{empty:?}");
    done(&mut world, "undo", json!({"again": true}));
    assert_eq!(count(&file.open()), first);
    done(&mut world, "undo", json!({"again": true}));
    assert_eq!(count(&file.open()), second);
    let (text, well) = call(&mut world, "undo", json!({"again": true}));
    assert!(!well, "{text}");
    done(&mut world, "undo", json!({"all": true}));
    assert!(count(&file.open()).is_empty());
}

#[test]
fn what_someone_else_does_meanwhile_is_seen_and_stays() {
    let file = File::new("other");
    let mut world = World::open(&folder(), Some(file.0.clone())).unwrap();
    let wall = json!([{"shape": "box", "from": [0, 2, 0], "to": [4, 5, 1], "block": "stone"}]);
    done(&mut world, "build", json!({"name": "Wall", "parts": wall}));

    // Someone opens the save in another program, and puts one lamp into the wall.
    let mut other = file.open();
    let layer = other.layers().remove(0);
    let number = other.number(&layer, "lamp", 5, &Default::default());
    let lamp = Brick {
        level: 5,
        at: [32, 96, 0],
        number: number.unwrap(),
    };
    other.write(layer.id, &[lamp]).unwrap();
    write_save(&file.0, &other).unwrap();

    let text = done(&mut world, "around", json!({}));
    assert!(
        text.contains("lamp: 1") && text.contains("Someone else"),
        "{text}"
    );
    // What they made is not built over without a word.
    let door = json!([{"shape": "box", "from": [1, 2, 0], "to": [2, 4, 1], "block": "empty"}]);
    let with = json!({"name": "Door", "parts": door});
    let (text, well) = call(&mut world, "build", with);
    assert!(!well && text.contains("1 blocks are in the way"), "{text}");
    assert_eq!(count(&world.app)["stone"], 11);

    let text = done(&mut world, "undo", json!({}));
    assert!(
        text.contains("1 places were left") && text.contains("[1, 3, 0]"),
        "{text}"
    );
    let saved = count(&file.open());
    assert_eq!(saved.into_iter().collect::<Vec<_>>(), [("lamp".into(), 1)]);
}

/// One block of 1 m, and holes in it.
fn cube(block: &str, from: [f64; 3], to: [f64; 3]) -> Json {
    json!([{"shape": "box", "from": from, "to": to, "block": block}])
}

#[test]
fn a_change_of_a_change_leaves_nothing_of_the_first() {
    let mut world = World::open(&folder(), None).unwrap();
    let parts = |x: f64, block| cube(block, [x, 5.0, 0.0], [x + 1.0, 6.0, 1.0]);
    let has = |world: &World| count(&world.app).into_keys().collect::<Vec<_>>();
    done(
        &mut world,
        "build",
        json!({"name": "A", "parts": parts(0.0, "stone")}),
    );
    for (old, block) in [(1, "brick"), (2, "slate")] {
        let parts = parts(f64::from(old) * 4.0, block);
        done(
            &mut world,
            "build",
            json!({"name": "B", "parts": parts, "replace": old}),
        );
    }
    assert_eq!(has(&world), ["slate"]);
    // Neither of the first two comes back into the third.
    for with in [json!({"again": true}), json!({"again": true, "build": 1})] {
        assert!(!call(&mut world, "undo", with).1);
    }
    for left in ["brick", "stone"] {
        done(&mut world, "undo", json!({}));
        assert_eq!(has(&world), [left]);
    }
    done(&mut world, "undo", json!({"again": true}));
    assert_eq!(has(&world), ["brick"]);
    done(&mut world, "undo", json!({}));
    // Another takes the place of the first, so the second can't return.
    let with = json!({"name": "C", "parts": parts(9.0, "glass"), "replace": 1});
    done(&mut world, "build", with);
    assert!(!call(&mut world, "undo", json!({"again": true})).1);
    done(&mut world, "undo", json!({"all": true}));
    assert!(has(&world).is_empty());
}

#[test]
fn builds_over_each_other_go_in_their_order() {
    let mut world = World::open(&folder(), None).unwrap();
    let wall = cube("stone", [0.0, 5.0, 0.0], [4.0, 8.0, 1.0]);
    let lamp = cube("lamp", [1.0, 6.0, 0.0], [2.0, 7.0, 1.0]);
    let away = cube("brick", [9.0, 6.0, 0.0], [10.0, 7.0, 1.0]);
    for parts in [&wall, &lamp, &away] {
        done(&mut world, "build", json!({"name": "It", "parts": parts}));
    }
    let (text, well) = call(&mut world, "undo", json!({"build": 1}));
    assert!(
        !well && text.contains("build 2 was made over build 1"),
        "{text}"
    );
    let with = json!({"name": "It", "parts": wall, "replace": 1});
    assert!(!call(&mut world, "build", with).1);
    done(&mut world, "undo", json!({"build": 2}));
    done(&mut world, "undo", json!({"build": 1}));
    assert_eq!(count(&world.app).into_keys().collect::<Vec<_>>(), ["brick"]);
}

#[test]
fn it_knows_its_own_blocks_from_those_of_others() {
    let file = File::new("own");
    let mut world = World::open(&folder(), Some(file.0.clone())).unwrap();
    let hole = |wide: f64| cube("empty", [0.0, 5.0, 0.0], [wide, 5.25, 0.25]);
    let own = cube("stone", [0.0, 5.0, 0.0], [1.0, 6.0, 1.0]);
    done(&mut world, "build", json!({"name": "Mine", "parts": own}));
    // The first hole breaks the block, and the rest of it is still its own.
    for wide in [0.25, 0.75] {
        done(
            &mut world,
            "build",
            json!({"name": "Hole", "parts": hole(wide)}),
        );
    }

    done(&mut world, "undo", json!({"all": true}));
    let mut other = file.open();
    let layer = other.layers().remove(0);
    let number = other
        .number(&layer, "brick", 5, &Default::default())
        .unwrap();
    let theirs = Brick {
        level: 5,
        at: [0, 160, 0],
        number,
    };
    other.write(layer.id, &[theirs]).unwrap();
    write_save(&file.0, &other).unwrap();
    // It may cut one hole, and not more by that.
    let first = json!({"name": "Hole", "parts": hole(0.25), "over": true});
    done(&mut world, "build", first);
    let more = json!({"name": "Hole", "parts": hole(0.75)});
    let (text, well) = call(&mut world, "build", more);
    assert!(!well && text.contains("in the way"), "{text}");
}

#[test]
fn nothing_comes_of_what_is_wrong_or_only_checked() {
    let mut world = World::open(&folder(), None).unwrap();
    let good =
        json!({"shape": "ball", "from": [0, 2, 0], "to": [5, 7, 5], "block": "brick", "size": 1});
    let wrong = [
        (
            json!({"shape": "box", "from": [0, 0, 0], "to": [1, 1, 1], "block": "cheese"}),
            "no block",
        ),
        (
            json!({"shape": "box", "from": [0, 0, 0], "block": "brick"}),
            "needs `to`",
        ),
        (
            json!({"shape": "box", "from": [0, 0, 1e9], "to": [1, 1, 1], "block": "brick"}),
            "30000",
        ),
        (
            json!({"shape": "ring", "from": [0, 0, 0], "to": [1, 1, 1], "block": "brick"}),
            "no shape",
        ),
        (
            json!({"shape": "box", "from": [0, 0, 0], "to": [1, 1, 1], "block": "brick", "color": 1}),
            "color",
        ),
        (
            json!({"shape": "box", "from": [0, 0, 0], "to": [1, 1, 1], "block": "brick", "size": 0.3}),
            "sizes",
        ),
        (
            json!({"shape": "box", "from": [0, 0, 0], "to": [900, 900, 900], "block": "brick"}),
            "at most",
        ),
        (
            json!({"shape": "box", "from": [0, 0, 0], "to": [1, 1, 1], "block": "brick", "style": 5}),
            "style",
        ),
        (
            json!({"shape": "line", "from": [0, 0, 0], "to": [1, 1, 1], "block": "brick", "style": "walls"}),
            "style",
        ),
    ];
    for (part, why) in wrong {
        let with = json!({"name": "Wrong", "parts": [good, part]});
        let (text, well) = call(&mut world, "build", with);
        assert!(
            !well && text.contains(why) && text.contains("part 2"),
            "{text}"
        );
    }
    let with = json!({"name": "Ball", "parts": [good], "check": true});
    let text = done(&mut world, "build", with);
    assert!(
        text.contains("Nothing was built yet") && text.contains("81 blocks"),
        "{text}"
    );
    assert!(count(&world.app).is_empty());
    let (_, well) = call(&mut world, "undo", json!({}));
    assert!(!well);
}

#[test]
fn old_and_new_clients_are_answered() {
    let mut world = World::open(&folder(), None).unwrap();
    let old = ask(
        &mut world,
        "initialize",
        json!({"protocolVersion": "2025-06-18"}),
    );
    assert_eq!(old["result"]["protocolVersion"], "2025-06-18");
    let note = r#"{"jsonrpc": "2.0", "method": "notifications/initialized"}"#;
    assert_eq!(rpc::answer(&mut world, note), None);

    let version = |v: &str| json!({"_meta": {"io.modelcontextprotocol/protocolVersion": v}});
    let new = ask(&mut world, "server/discover", version("2026-07-28"));
    assert_eq!(new["result"]["supportedVersions"], json!(["2026-07-28"]));
    assert_eq!(new["result"]["resultType"], "complete");
    let later = ask(&mut world, "tools/list", version("2030-01-01"));
    assert_eq!(later["error"]["code"], -32022);

    let list = ask(&mut world, "tools/list", json!({}));
    let tools = list["result"]["tools"].as_array().unwrap().iter();
    let reads = |t: &Json| t["annotations"]["readOnlyHint"] == true;
    let tools: Vec<_> = tools
        .map(|t| (t["name"].as_str().unwrap(), reads(t)))
        .collect();
    let all = [
        ("around", true),
        ("find", true),
        ("map", true),
        ("look", true),
        ("build", false),
        ("undo", false),
    ];
    assert_eq!(tools, all);
    assert_eq!(
        ask(&mut world, "tools/call", json!({"name": "rights"}))["error"]["code"],
        -32602
    );
    let two =
        r#"[{"jsonrpc":"2.0","id":1,"method":"ping"},{"jsonrpc":"2.0","id":2,"method":"ping"}]"#;
    let two: Json = serde_json::from_str(&rpc::answer(&mut world, two).unwrap()).unwrap();
    assert_eq!(two[1]["id"], 2);
    let broken = rpc::answer(&mut world, "{").unwrap();
    assert!(broken.contains("-32700"), "{broken}");
}

#[test]
fn land_is_found_and_told() {
    let mut world = World::open(&folder(), None).unwrap();
    let text = done(
        &mut world,
        "find",
        json!({"what": "land", "near": [0, 0], "within": 40}),
    );
    assert!(text.contains("x = "), "{text}");
    let text = done(&mut world, "map", json!({"at": [0, 0], "wide": 64}));
    assert!(
        text.contains("w water") && text.contains("g grass"),
        "{text}"
    );
    let text = done(
        &mut world,
        "find",
        json!({"what": "blocks", "text": "glass"}),
    );
    assert!(
        text.contains("glass: #d6f0ee, 0.25 or 0.5 or 1 m, see-through"),
        "{text}"
    );
}

/// The picture that comes with an answer, as rows of red, green and blue. None where no graphics card
/// can be used, as on some servers. That it says so is then all there is to test.
fn look(world: &mut World, with: Json) -> Option<(String, [u32; 2], Vec<u8>)> {
    let answer = ask(
        world,
        "tools/call",
        json!({"name": "look", "arguments": with}),
    );
    let content = &answer["result"]["content"];
    let text = content[0]["text"].as_str().expect("a text").to_owned();
    if answer["result"]["isError"] == true {
        assert!(text.contains("No pictures can be made"), "{text}");
        eprintln!("not tested: {text}");
        return None;
    }
    assert_eq!(content[1]["mimeType"], "image/png");
    let data = content[1]["data"].as_str().expect("a picture");
    let data = BASE64_STANDARD.decode(data).unwrap();
    let mut reader = png::Decoder::new(std::io::Cursor::new(data))
        .read_info()
        .unwrap();
    let mut rows = vec![0; reader.output_buffer_size().unwrap()];
    let about = reader.next_frame(&mut rows).unwrap();
    Some((text, [about.width, about.height], rows))
}

/// The share of the picture where red is much stronger than green and blue.
fn red(rows: &[u8]) -> f64 {
    let all = rows.as_chunks::<3>().0;
    let is_red = |p: &&[u8; 3]| p[0] > 60 && f64::from(p[0]) > 1.5 * f64::from(p[1].max(p[2]));
    all.iter().filter(is_red).count() as f64 / all.len() as f64
}

#[test]
fn a_picture_shows_what_was_built_and_what_was_taken_back() {
    let file = File::new("look");
    let mut world = World::open(&folder(), Some(file.0.clone())).unwrap();
    let Some((_, size, before)) = look(&mut world, json!({"at": [0, 4, 0]})) else {
        return;
    };
    assert_eq!(size, [640, 360]);
    assert!(red(&before) < 0.01, "{}", red(&before));

    let parts = cube("brick", [-3.0, 2.0, -3.0], [3.0, 8.0, 3.0]);
    done(
        &mut world,
        "build",
        json!({"name": "Tower", "parts": parts}),
    );
    let (text, _, after) = look(&mut world, json!({})).unwrap();
    assert!(
        text.contains("Looking at [0, 5, 0] from the south-east"),
        "{text}"
    );
    assert!(!text.contains("in the way"), "{text}");
    assert!(red(&after) > 0.05, "{}", red(&after));

    // Each of the four sides has it.
    let (text, size, all) = look(&mut world, json!({"four": true, "build": 1})).unwrap();
    assert_eq!(size, [1280, 720]);
    assert!(text.contains("Bottom right: from the west"), "{text}");
    for (left, top) in [(0, 0), (640, 0), (0, 360), (640, 360)] {
        let row = |y: usize| &all[(y * 1280 + left) * 3..][..640 * 3];
        let part: Vec<u8> = (top..top + 360).flat_map(row).copied().collect();
        assert!(red(&part) > 0.05, "{left} {top}: {}", red(&part));
    }

    // From behind a wall it is told that one doesn't see it.
    let wall = cube("stone", [-6.0, 2.0, 10.0], [6.0, 12.0, 11.0]);
    done(&mut world, "build", json!({"name": "Wall", "parts": wall}));
    let with = json!({"build": 1, "from": [0, 5, 16]});
    let (text, _, hidden) = look(&mut world, with).unwrap();
    assert!(
        text.contains("Blocks or land are in the way, 5.0 m"),
        "{text}"
    );
    assert!(red(&hidden) < 0.01, "{}", red(&hidden));

    // Also from close by, and with the eye in the wall. Not if nothing is there.
    for (z, is_hidden) in [(12.0, true), (10.5, true), (9.0, false)] {
        let with = json!({"at": [0, 5, 8], "from": [0, 5, z]});
        let (text, ..) = look(&mut world, with).unwrap();
        assert_eq!(text.contains("in the way"), is_hidden, "{z}: {text}");
    }
    // What was taken back is not shown as if it stood.
    done(&mut world, "undo", json!({"build": 2}));
    let (text, well) = call(&mut world, "look", json!({"build": 2}));
    assert!(!well && text.contains("doesn't stand"), "{text}");

    // Another program takes all of it away.
    let fresh = App::start(open_folder(&folder()).unwrap(), 1).unwrap();
    write_save(&file.0, &fresh).unwrap();
    let (text, _, gone) = look(&mut world, json!({"at": [0, 5, 0]})).unwrap();
    assert!(text.contains("Someone else"), "{text}");
    assert!(red(&gone) < 0.01, "{}", red(&gone));
}

#[test]
fn one_cannot_look_in_two_ways_at_once() {
    let mut world = World::open(&folder(), None).unwrap();
    for (with, why) in [
        (json!({"four": true, "side": "west"}), "`four`"),
        (json!({"from": [0, 9, 9], "far": 5}), "`from`"),
        (json!({"at": [0, 9, 9], "from": [0, 9, 9]}), "the eye is"),
        (json!({"side": "left"}), "north-east"),
        (json!({"build": 3}), "no build 3"),
        (json!({"build": 3, "at": [0, 0]}), "not both"),
        (json!({"at": "here"}), "[x, z]"),
    ] {
        let (text, well) = call(&mut world, "look", with);
        assert!(!well && text.contains(why), "{text}");
    }
}
