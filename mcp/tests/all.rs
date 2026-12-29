//! An AI's way through a world: over MCP, and then by what is in the save.

use std::path::{Path, PathBuf};

use base64::{Engine, prelude::BASE64_STANDARD};
use lohko_app::{App, Brick, Value, open_folder, write_save};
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
    let mut world = World::open(&folder(), Some(file.0.clone()), None).unwrap();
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
    let mut world = World::open(&folder(), Some(file.0.clone()), None).unwrap();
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
    let mut world = World::open(&folder(), None, None).unwrap();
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
    let mut world = World::open(&folder(), None, None).unwrap();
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
    let mut world = World::open(&folder(), Some(file.0.clone()), None).unwrap();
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
    let mut world = World::open(&folder(), None, None).unwrap();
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
    let mut world = World::open(&folder(), None, None).unwrap();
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
    let mut world = World::open(&folder(), None, None).unwrap();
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
    let mut world = World::open(&folder(), Some(file.0.clone()), None).unwrap();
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
    let mut world = World::open(&folder(), None, None).unwrap();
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

/// A world of its own to write into, and a shelf with one thing: 2 m wide, 3 m high and 1 m deep.
struct Yard(PathBuf);

impl Yard {
    fn new(name: &str) -> Self {
        let yard =
            Self(std::env::temp_dir().join(format!("lohko-mcp-{}-{name}", std::process::id())));
        for file in [
            "app.toml",
            "data/blocks.toml",
            "data/materials.toml",
            "nodes/app.toml",
        ] {
            let text = std::fs::read_to_string(folder().join(file)).unwrap();
            yard.write(&format!("world/{file}"), &text);
        }
        yard.shelve("post", "#d02010");
        yard
    }

    fn write(&self, file: &str, text: &str) {
        let file = self.0.join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    fn shelve(&self, name: &str, colour: &str) {
        let about = "[words]\ntext = \"A red post\"\n[cells]\nmetres = 0.0625\n\
                     low = [-16, 0, -8]\nhigh = [16, 48, 8]\n";
        self.write(&format!("shelf/{name}/about.toml"), about);
        self.write(&format!("shelf/{name}/node.json"), r#"{"node.scale": 2.0}"#);
        let paint = format!("{name}-paint = {{ colour = \"{colour}\" }}\n");
        self.write(&format!("shelf/{name}/materials.toml"), &paint);
        // Only its front is of the colour.
        let model = format!(
            "export make = |m|\n  m.box (0, 0, 0), (32, 48, 16), 'stone'\n  \
             m.box (0, 0, 7.5), (32, 48, 1), '{name}-paint'\n"
        );
        self.write(&format!("shelf/{name}/model.koto"), &model);
    }

    fn open(&self) -> World {
        let shelf = Some(self.0.join("shelf"));
        World::open(&self.0.join("world"), Some(self.0.join("save.json")), shelf).unwrap()
    }

    /// The things in the save, as another program finds them: place and turn.
    fn posts(&self) -> Vec<(Value, Value)> {
        let app = self.other();
        let tree = app.tree();
        let posts = tree.ids().filter(|id| tree.kind(*id) == "post");
        let of = |id, name| tree.get(id, name).cloned().unwrap();
        posts
            .map(|id| (of(id, "node.place"), of(id, "node.turn")))
            .collect()
    }

    fn other(&self) -> App {
        let text = std::fs::read_to_string(self.0.join("save.json")).unwrap();
        App::open(open_folder(&self.0.join("world")).unwrap(), &text).unwrap()
    }
}

impl Drop for Yard {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.0);
    }
}

fn post(at: Json, front: &str) -> Json {
    json!([{"shape": "thing", "thing": "post", "at": at, "front": front}])
}

#[test]
fn a_thing_is_placed_turned_and_taken_back() {
    let yard = Yard::new("thing");
    let mut world = yard.open();
    let text = done(&mut world, "find", json!({"what": "things"}));
    assert!(
        text.contains(
            "on the shelf, to build with: `post`, 2 m wide, 3 m high, 1 m deep: \"A red post\""
        ),
        "{text}"
    );

    // Only to check it leaves the world as it is.
    let parts = json!({"name": "Post", "at": [1, 5, 2], "parts": post(json!([0, 0, 0]), "east")});
    let mut check = parts.clone();
    check["check"] = true.into();
    let text = done(&mut world, "build", check);
    assert!(text.contains("1 things and 0 blocks"), "{text}");
    assert!(!yard.0.join("world/nodes/post.toml").exists());

    // Looking east it is as wide as it was deep.
    let text = done(&mut world, "build", parts);
    assert!(
        text.contains("1 things and 0 blocks, from [0.5, 5, 1] to [1.5, 8, 3]"),
        "{text}"
    );
    let first = vec![(Value::from([1.0, 5.0, 2.0]), Value::from([0.0, -90.0, 0.0]))];
    assert_eq!(yard.posts(), first);

    // Another place instead, with blocks. Then all of it back, and again.
    let mut both = post(json!([4, 5, 0]), "north");
    both.as_array_mut().unwrap().extend(
        cube("stone", [0.0, 5.0, 0.0], [1.0, 6.0, 1.0])
            .as_array()
            .unwrap()
            .clone(),
    );
    done(
        &mut world,
        "build",
        json!({"name": "Post", "parts": both, "replace": 1}),
    );
    let second = vec![(Value::from([4.0, 5.0, 0.0]), Value::from([0.0, 0.0, 0.0]))];
    assert_eq!(yard.posts(), second);
    done(&mut world, "undo", json!({}));
    assert_eq!(yard.posts(), first);
    assert!(count(&yard.other()).is_empty());
    done(&mut world, "undo", json!({}));
    assert!(yard.posts().is_empty());
    done(&mut world, "undo", json!({"again": true}));
    done(&mut world, "undo", json!({"again": true}));
    assert_eq!(yard.posts(), second);
    assert_eq!(count(&yard.other())["stone"], 1);

    // A new session knows it from the folder of the world, also without the shelf.
    drop(world);
    let save = Some(yard.0.join("save.json"));
    let mut world = World::open(&yard.0.join("world"), save, None).unwrap();
    let text = done(&mut world, "find", json!({"what": "things"}));
    assert!(
        text.contains("in the world: ") && text.contains("post"),
        "{text}"
    );
}

#[test]
fn a_thing_stands_on_the_ground_and_is_seen() {
    let yard = Yard::new("ground");
    let mut world = yard.open();
    done(
        &mut world,
        "build",
        json!({"name": "Post", "parts": post(json!([3, 4]), "south")}),
    );
    let Value::List(at) = yard.posts().remove(0).0 else {
        panic!("a place");
    };
    let y = at[1].number().unwrap();
    // As low as the land under it, which a build in the air above is told.
    let above = cube("stone", [2.0, 20.0, 3.5], [4.0, 21.0, 4.5]);
    let with = json!({"name": "Above", "parts": above, "check": true});
    let text = done(&mut world, "build", with);
    let (_, ground) = text.split_once("The ground there is at y = ").unwrap();
    let lowest: f64 = ground.split(' ').next().unwrap().parse().unwrap();
    assert!((y - lowest).abs() < 0.1, "{y} {text}");
    done(&mut world, "undo", json!({}));
    // Its front is seen from where it looks to, and from nowhere else.
    for front in ["south", "east", "north", "west"] {
        let parts = post(json!([3, 4]), front);
        done(&mut world, "build", json!({"name": "Post", "parts": parts}));
        for side in ["south", "east", "north", "west"] {
            let Some((_, _, picture)) = look(&mut world, json!({"side": side})) else {
                return;
            };
            assert_eq!(
                red(&picture) > 0.04,
                side == front,
                "{front} from the {side}: {}",
                red(&picture)
            );
        }
        done(&mut world, "undo", json!({}));
    }
}

#[test]
fn a_thing_that_someone_moved_stays() {
    let yard = Yard::new("moved");
    let mut world = yard.open();
    done(
        &mut world,
        "build",
        json!({"name": "Post", "parts": post(json!([0, 5, 0]), "south")}),
    );
    let mut other = yard.other();
    let id = other
        .tree()
        .ids()
        .find(|id| other.tree().kind(*id) == "post")
        .unwrap();
    other
        .set(id, "node.place", Some(Value::from([2.0, 5.0, 0.0])))
        .unwrap();
    write_save(&yard.0.join("save.json"), &other).unwrap();
    let text = done(&mut world, "undo", json!({}));
    assert!(text.contains("1 places were left"), "{text}");
    assert_eq!(yard.posts().len(), 1);
}

#[test]
fn wrong_things_are_told_and_change_nothing() {
    let yard = Yard::new("wrong");
    let mut world = yard.open();
    let spot = json!([0, 5, 0]);
    let of = |part: Json| json!({"name": "X", "parts": [part]});
    for (part, says) in [
        (
            json!({"shape": "thing", "thing": "boat", "at": spot}),
            "part 1: there is no thing `boat`",
        ),
        (
            json!({"shape": "thing", "thing": "../shelf/post", "at": spot}),
            "part 1: there is no thing",
        ),
        (
            json!({"shape": "thing", "thing": "post"}),
            "part 1: it needs `at`",
        ),
        (
            json!({"shape": "thing", "at": spot}),
            "part 1: it needs `thing`",
        ),
        (
            json!({"shape": "thing", "thing": "post", "at": spot, "front": "up"}),
            "part 1: `front`",
        ),
        (
            json!({"shape": "thing", "thing": "post", "at": spot, "block": "stone"}),
            "part 1:",
        ),
        (
            json!({"shape": "box", "from": [0, 5, 0], "to": [1, 6, 1]}),
            "part 1:",
        ),
    ] {
        let (text, well) = call(&mut world, "build", of(part));
        assert!(!well && text.contains(says), "{text}");
    }
    let one = post(spot.clone(), "south")[0].clone();
    let many = json!({"name": "X", "parts": vec![one.clone(); 201]});
    let (text, well) = call(&mut world, "build", many);
    assert!(!well && text.contains("at most 200 things"), "{text}");

    // One whose shape is broken leaves no files behind, and the world goes on.
    yard.write("shelf/post/model.koto", "export make = |m|\n  m.box (");
    let (text, well) = call(&mut world, "build", of(one.clone()));
    assert!(!well, "{text}");
    for file in [
        "nodes/post.toml",
        "models/post.koto",
        "data/materials/post.toml",
    ] {
        assert!(!yard.0.join("world").join(file).exists(), "{file}");
    }
    yard.shelve("post", "#d02010");
    done(&mut world, "build", of(one.clone()));

    // Another one of the same name doesn't change those that stand.
    yard.shelve("post", "#1020d0");
    let (text, well) = call(&mut world, "build", of(one));
    assert!(!well && text.contains("another `post` already"), "{text}");
    assert_eq!(yard.posts().len(), 1);
}
