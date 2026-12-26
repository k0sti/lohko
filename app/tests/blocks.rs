//! What the specification promises of blocks and rules.

use std::collections::BTreeMap;

use lohko_app::{App, Fault, Package, Value, open_folder};

use crate::helpers::{changed, folder, root};

fn garden() -> App {
    let mut app = App::start(open_folder(&folder("garden")).unwrap(), 1).unwrap();
    calm(&mut app);
    app
}

fn package(changes: &[(&str, &str)]) -> Result<Package, Vec<Fault>> {
    let files = changed("garden", changes);
    Package::load(files, vec![])
}

/// The garden with other files.
fn with(changes: &[(&str, &str)]) -> Result<App, Vec<Fault>> {
    App::start(package(changes)?, 1)
}

fn faults(changes: &[(&str, &str)]) -> Vec<String> {
    let faults = with(changes).err().unwrap_or_default();
    faults.iter().map(Fault::to_string).collect()
}

/// An empty garden whose script does `lines` at `on_go`.
fn doing(rules: &str, lines: &str) -> App {
    let lines = lines.replace('\n', "\n  ");
    let script = format!("export on_go = |me, msg|\n  {lines}");
    let changes = [("rules/garden.toml", rules), ("scripts/app.koto", &script)];
    let mut app = with(&changes).unwrap_or_else(|f| panic!("{f:?}"));
    go(&mut app, "go");
    app
}

fn go(app: &mut App, what: &str) {
    app.post(root(app), what, []);
    app.step();
}

/// Steps until nothing is left to do.
fn calm(app: &mut App) -> usize {
    for step in 0..5000 {
        if !app.awake() {
            return step;
        }
        app.step();
    }
    panic!("it never rests");
}

fn press(app: &mut App, action: &str) {
    app.press(1, action, true);
    app.press(1, action, false);
    app.step();
}

fn count(app: &App, id: &str) -> usize {
    app.blocks(root(app)).get(id).copied().unwrap_or(0)
}

fn at(app: &App, x: f64, y: f64, z: f64) -> String {
    app.block(root(app), [x, y, z]).0
}

fn state(app: &App, place: [f64; 3], name: &str) -> Value {
    app.block(root(app), place).1[name].clone()
}

fn log(app: &mut App) -> String {
    app.take_log().join("\n")
}

fn clean(app: &mut App) {
    assert_eq!(log(app), "");
}

#[test]
fn grass_dies_under_a_stone() {
    let mut app = garden();
    assert_eq!((count(&app, "grass"), count(&app, "dirt")), (256, 256));
    press(&mut app, "stone");
    calm(&mut app);
    assert_eq!(at(&app, 1.25, 0.75, -1.25), "stone");
    assert_eq!(at(&app, 1.25, 0.25, -1.25), "dirt");
    assert_eq!((count(&app, "grass"), count(&app, "dirt")), (255, 257));
    clean(&mut app);
}

#[test]
fn sand_falls_and_none_is_lost() {
    let mut app = garden();
    for _ in 0..3 {
        press(&mut app, "sand");
        assert_eq!(at(&app, -1.75, 3.25, -1.75), "sand");
        // The next comes while this one still falls.
        for _ in 0..30 {
            app.step();
        }
    }
    let most = count(&app, "sand");
    while app.awake() {
        app.step();
        assert_eq!(count(&app, "sand"), most);
    }
    // All stand on each other, on the grass.
    let high = most / 4;
    assert_eq!(high, 6);
    for level in 0..high {
        assert_eq!(at(&app, -1.75, 0.75 + level as f64 / 2.0, -1.75), "sand");
    }
    assert_eq!(at(&app, -1.75, 0.75 + high as f64 / 2.0, -1.75), "empty");
}

#[test]
fn much_sand_falls_as_it_should() {
    let rules = std::fs::read_to_string(folder("garden").join("rules/garden.toml")).unwrap();
    let script = "export on_start = |me, msg|
  me.fill {box: (16, 1, 16), at: (0, -3, 0)}, 'stone'
  me.set 'script.limit', 1000000
export on_go = |me, msg|
  for i in 0..600
    at = (chance.roll() * 16 - 8, chance.roll() * 16, chance.roll() * 16 - 8)
    kind = if chance.roll() < 0.8 then 'sand' else 'stone'
    me.put at, kind";
    let mut app = with(&[("rules/garden.toml", &rules), ("scripts/app.koto", script)]).unwrap();
    go(&mut app, "go");
    clean(&mut app);
    let before = count(&app, "sand");
    assert!(before > 300);
    calm(&mut app);
    assert_eq!(count(&app, "sand"), before);
    let mut floating = 0;
    for x in -16..16 {
        for z in -16..16 {
            for y in -4..40 {
                let place = [x, y, z].map(|v| f64::from(v) / 2.0 + 0.25);
                let below = at(&app, place[0], place[1] - 0.5, place[2]);
                let here = at(&app, place[0], place[1], place[2]);
                floating += usize::from(here == "sand" && below == "empty");
            }
        }
    }
    assert_eq!(floating, 0);
}

#[test]
fn a_lamp_follows_its_wire() {
    let mut app = garden();
    let lamp = [2.75, 0.75, 2.25];
    assert_eq!(state(&app, lamp, "lit"), Value::Flag(false));
    press(&mut app, "wire");
    calm(&mut app);
    assert_eq!(state(&app, lamp, "lit"), Value::Flag(true));
    // The rule has told it, once.
    assert_eq!(app.tree().get(root(&app), "lamps"), Some(&Value::Int(1)));
    press(&mut app, "wire");
    calm(&mut app);
    assert_eq!(state(&app, lamp, "lit"), Value::Flag(false));
    clean(&mut app);
}

#[test]
fn a_gate_opens_by_its_state() {
    let mut app = garden();
    let door = |app: &App| {
        let gate = |t: &lohko_app::Thing| t.made.model.parts.len() == 2;
        let things = app.things(0.0, 0.0);
        let doors: Vec<_> = things.iter().filter(|t| gate(t)).collect();
        assert_eq!(doors.len(), 2, "the posts and the door");
        doors[1].pose
    };
    let shut = door(&app);
    press(&mut app, "gate");
    for _ in 0..10 {
        app.step();
    }
    let half = door(&app);
    calm(&mut app);
    let open = door(&app);
    assert!(shut != half && half != open && shut != open);
    let spot = [-1.5, 1.0, 2.5];
    assert_eq!(state(&app, spot, "open"), Value::Flag(true));
    // The same clip, back.
    press(&mut app, "gate");
    calm(&mut app);
    assert_eq!(door(&app), shut);
    // Its node has stayed all the time.
    let node = app.tree().down(root(&app))[0];
    assert_eq!(app.tree().get(node, "used"), Some(&Value::Int(2)));
    clean(&mut app);
}

#[test]
fn a_calm_world_costs_nothing() {
    let mut app = garden();
    assert!(!app.awake());
    let before = app.save();
    let changes = app.step();
    assert!(changes.is_empty() && !app.awake());
    assert_eq!(
        app.save().replace("\"now\":2", "").len(),
        before.replace("\"now\":2", "").len()
    );
}

#[test]
fn a_save_goes_on_in_the_same_way() {
    let mut app = garden();
    for action in ["sand", "stone", "wire", "gate"] {
        press(&mut app, action);
    }
    for steps in [1, 4, 9, 30] {
        for _ in 0..steps {
            app.step();
        }
        let saved = app.save();
        assert!(saved.contains("\"sand\"") && saved.contains("\"open\":{\"Flag\":true}"));
        let mut other = App::open(open_folder(&folder("garden")).unwrap(), &saved).unwrap();
        assert_eq!(other.save(), saved);
        let mut same = App::open(open_folder(&folder("garden")).unwrap(), &saved).unwrap();
        for _ in 0..60 {
            other.step();
            same.step();
        }
        assert_eq!(other.save(), same.save());
        let mut first = App::open(open_folder(&folder("garden")).unwrap(), &saved).unwrap();
        for _ in 0..60 {
            first.step();
        }
        assert_eq!(first.save(), other.save());
    }
}

#[test]
fn an_older_save_opens_with_other_blocks() {
    let mut app = garden();
    press(&mut app, "gate");
    let saved = app.save();
    // Numbers move, stones are larger, and there are no gates any more.
    let blocks = std::fs::read_to_string(folder("garden").join("data/blocks.toml")).unwrap();
    let (blocks, _) = blocks.split_once("[gate]").unwrap();
    let blocks = format!("[aaa]\nsize = 1\nmaterial = \"dirt\"\n{blocks}")
        .replace("[wire]\nsize = 16", "[wire]\nsize = 8");
    let text = std::fs::read_to_string(folder("garden").join("app.toml")).unwrap();
    let new = package(&[
        ("data/blocks.toml", &blocks),
        ("app.toml", &text.replace("0.1", "0.2")),
    ]);
    let mut app = App::open(new.unwrap(), &saved).unwrap();
    assert_eq!((count(&app, "grass"), count(&app, "dirt")), (256, 256));
    assert_eq!((count(&app, "wire"), count(&app, "gate")), (0, 0));
    assert!(app.tree().down(root(&app)).is_empty(), "the gate's node");
    let log = log(&mut app);
    assert!(log.contains("`wire`") && log.contains("`gate`"), "{log}");
    calm(&mut app);
    for (from, to) in [("[4,[", "[9,["), ("\"cells\"", "\"other\"")] {
        let broken = saved.replacen(from, to, 1);
        // A panic would be wrong, whatever else it does.
        let _ = App::open(open_folder(&folder("garden")).unwrap(), &broken);
    }
}

#[test]
fn what_is_refused_leaves_nothing() {
    let script = "export on_start = |me, msg|
  me.fill {box: (4, 1, 4), at: (0, 0, 0)}, 'grass'
  me.put (0.5, 1.5, 0.5), 'gate'
export on_go = |me, msg|
  me.fill {ball: 3, at: (0, 0, 0)}, 'sand'
  me.put (5, 0, 0), 'gate'
  me.dig {box: (2, 2, 2), at: (0, 0, 0)}
  refuse 'no'
export on_caught = |me, msg|
  try
    me.fill {box: (400, 400, 400), at: (0, 0, 0)}, 'sand'
  catch _
    me.set 'caught', true";
    let mut app = with(&[("scripts/app.koto", script)]).unwrap();
    calm(&mut app);
    let before = (app.blocks(root(&app)), app.tree().clone(), app.save());
    go(&mut app, "go");
    assert_eq!(
        (app.blocks(root(&app)), app.tree().clone()),
        (before.0.clone(), before.1)
    );
    let saved = app.save();
    let after = |text: &str| text.split_once("\"fields\"").unwrap().1.to_owned();
    assert_eq!(after(&saved), after(&before.2));
    assert!(!app.awake());
    go(&mut app, "caught");
    assert_eq!(app.blocks(root(&app)), before.0);
    assert_eq!(
        app.tree().get(root(&app), "caught"),
        Some(&Value::Flag(true))
    );
}

#[test]
fn blocks_of_several_sizes_share_a_node() {
    // A gate is as wide as eight stones.
    let mut app = doing(
        "",
        "me.fill {box: (1, 1, 1), at: (0.5, 0, 0.5)}, 'stone'
me.put (0.75, 0.75, 0.75), 'gate'",
    );
    assert_eq!((count(&app, "stone"), count(&app, "gate")), (0, 1));
    assert_eq!(at(&app, 0.1, 0.1, 0.1), "gate");
    assert_eq!(app.tree().down(root(&app)).len(), 1);
    clean(&mut app);

    // A stone in it takes all of it away, and its node too.
    let app = doing(
        "",
        "me.put (0.5, 0.5, 0.5), 'gate'
me.put (0.75, 0.75, 0.75), 'stone'",
    );
    assert_eq!((count(&app, "stone"), count(&app, "gate")), (1, 0));
    assert_eq!(at(&app, 0.1, 0.1, 0.1), "empty");
    assert!(app.tree().down(root(&app)).is_empty());

    // So does a shape that only touches it.
    let app = doing(
        "",
        "me.put (0.5, 0.5, 0.5), 'gate'
me.fill {box: (0.5, 0.5, 4), at: (0.25, 0, 0)}, 'stone'",
    );
    assert_eq!((count(&app, "stone"), count(&app, "gate")), (8, 0));

    let app = doing(
        "",
        "me.put (0.5, 0.5, 0.5), 'gate'
me.put (0.9, 0.9, 0.9), 'empty'",
    );
    assert!(app.blocks(root(&app)).is_empty());
}

#[test]
fn shapes_take_the_cells_whose_middle_is_in_them() {
    let mut app = doing(
        "",
        "me.fill {ball: 2, at: (0, 0, 0)}, 'stone'
dug = me.dig {box: (8, 8, 8), at: (0, 0, 0)}
me.set 'dug', dug.stone
me.paint {box: (8, 1, 8), at: (0, -0.5, 0)}, 'sand'
me.set 'soil', blocks.of 'soil'
me.set 'none', me.dig({box: (1, 1, 1), at: (50, 0, 0)}).is_empty()",
    );
    clean(&mut app);
    // As counted one by one.
    let mut ball = BTreeMap::new();
    for x in -8..8 {
        for y in -8..8 {
            for z in -8..8 {
                let middle = [x, y, z].map(|v| f64::from(v) / 2.0 + 0.25);
                if middle.iter().map(|v| v * v).sum::<f64>() <= 4.0 {
                    let expected = match y {
                        0.. => "empty",
                        -1 => "sand",
                        _ => "stone",
                    };
                    *ball.entry(expected).or_insert(0) += 1;
                    assert_eq!(at(&app, middle[0], middle[1], middle[2]), expected);
                }
            }
        }
    }
    let get = |name: &str| app.tree().get(root(&app), name).cloned();
    assert_eq!(count(&app, "stone"), ball["stone"]);
    assert_eq!(count(&app, "sand"), ball["sand"]);
    assert_eq!(get("dug"), Some(Value::Int(ball["empty"] as i64)));
    let soil = ["dirt", "grass"].map(Value::from).to_vec();
    assert_eq!(get("soil"), Some(Value::List(soil)));
    assert_eq!(get("none"), Some(Value::Flag(true)));
}

#[test]
fn grass_spreads_by_chance_and_the_same_each_time() {
    let run = |chance: u64| {
        let script = "export on_start = |me, msg|
  me.fill {box: (4, 0.5, 4), at: (0, 0, 0)}, 'dirt'
  me.put (0.25, 0.25, 0.25), 'grass'";
        let package = package(&[("scripts/app.koto", script)]).unwrap();
        let mut app = App::start(package, chance).unwrap();
        for _ in 0..900 {
            app.step();
        }
        let part = count(&app, "grass");
        assert!((2..64).contains(&part), "{part}");
        let text = app.save();
        for _ in 0..60_000 {
            app.step();
        }
        assert_eq!(count(&app, "grass"), 64);
        assert!(!app.awake());
        text
    };
    assert_eq!(run(1), run(1));
    assert_ne!(run(1), run(2));
}

#[test]
fn rules_count_say_not_and_come_in_order() {
    let rules = "[crowded]
block = 'stone'
around = { is = 'stone', least = 4 }
becomes = 'sand'
[second]
block = 'stone'
becomes = 'dirt'
around = { is = 'stone', most = 3 }
[lonely]
block = 'dirt'
not = { beside = ['#soil', 'sand'], below = 'dirt' }
becomes = 'grass'
[late]
block = 'grass'
every = 1
becomes = 'dirt'
north = 'mixed'";
    // A plus of five stones, one far away, and a small one north of another.
    let mut app = doing(
        &rules.replace('\'', "\""),
        "for at in ((0, 0, 0), (0.5, 0, 0), (-0.5, 0, 0), (0, 0, 0.5), (0, 0, -0.5), (4, 0, 4))
  me.put at, 'stone'",
    );
    calm(&mut app);
    clean(&mut app);
    assert_eq!(at(&app, 0.0, 0.0, 0.0), "sand");
    assert_eq!(at(&app, 0.5, 0.0, 0.0), "dirt", "beside sand");
    assert_eq!(at(&app, 4.0, 0.0, 4.0), "grass");
}

#[test]
fn smaller_blocks_in_a_cell_are_mixed() {
    let blocks = std::fs::read_to_string(folder("garden").join("data/blocks.toml")).unwrap();
    let blocks = format!("{blocks}\n[grit]\nsize = 2\nmaterial = \"sand\"");
    let rules = "[mixed]\nblock = \"grass\"\nnorth = \"mixed\"\nbecomes = \"dirt\"
[gate]\nblock = \"grass\"\nsouth = \"gate\"\nbecomes = \"sand\"";
    let node = std::fs::read_to_string(folder("garden").join("nodes/app.toml")).unwrap();
    let script = "export on_start = |me, msg|
  me.put (0, 0, 0), 'grass'
  me.put (0.1, 0.1, -0.1), 'grit'
  me.put (3, 0, 0), 'grass'
  me.put (3, 0, 0.5), 'gate'";
    let changes = [
        ("data/blocks.toml", blocks.as_str()),
        ("rules/garden.toml", rules),
        (
            "nodes/app.toml",
            &node.replace("size = 0.5", "size = 0.0625"),
        ),
        ("scripts/app.koto", script),
    ];
    let mut app = with(&changes).unwrap_or_else(|f| panic!("{f:?}"));
    calm(&mut app);
    assert_eq!(at(&app, 0.0, 0.0, 0.0), "dirt");
    // The larger one covers the cell beside it. It stands at a multiple of its own size.
    assert_eq!(at(&app, 3.9, 0.9, 0.9), "gate");
    assert_eq!(at(&app, 3.0, 0.0, -0.1), "empty");
}

#[test]
fn small_blocks_see_a_large_one_change() {
    let blocks = std::fs::read_to_string(folder("garden").join("data/blocks.toml")).unwrap();
    let small = "size = 2\nmaterial = \"sand\"";
    let blocks = format!("{blocks}\n[grit]\n{small}\n[mud]\n{small}");
    let rules =
        "[opens]\nblock = { is = \"gate\", open = false }\nbecomes = { is = \"gate\", open = true }
[wet]\nblock = \"grit\"\nbeside = { is = \"gate\", open = true }\nbecomes = \"mud\"";
    let node = std::fs::read_to_string(folder("garden").join("nodes/app.toml")).unwrap();
    let script = "export on_start = |me, msg|
  for at in ((1, 0, 0), (1, 0.9, 0.9), (-0.05, 0.5, 0), (0.5, 0.5, 1), (0.5, 0.5, -0.05), (1.1, 0, 0))
    me.put at, 'grit'
  me.put (0, 0, 0), 'gate'";
    let changes = [
        ("data/blocks.toml", blocks.as_str()),
        ("rules/garden.toml", rules),
        (
            "nodes/app.toml",
            &node.replace("size = 0.5", "size = 0.0625"),
        ),
        ("scripts/app.koto", script),
    ];
    let mut app = with(&changes).unwrap_or_else(|f| panic!("{f:?}"));
    calm(&mut app);
    clean(&mut app);
    assert_eq!((count(&app, "mud"), count(&app, "grit")), (5, 1));
}

#[test]
fn scripts_make_rules_while_they_load() {
    let node = std::fs::read_to_string(folder("garden").join("nodes/app.toml")).unwrap();
    let node = node.replace("[\"garden\"]", "[\"rust\"]");
    let script = "for one in ('stone', 'sand')
  blocks.rule 'rust-{one}', {block: one, above: 'empty', becomes: 'dirt', tells: 'rusted'}
blocks.rule 'rust', {block: 'stone', above: 'empty', becomes: 'dirt', tells: 'rusted'}
export on_start = |me, msg| me.put (0, 0, 0), 'stone'
export on_rusted = |me, msg|
  me.set 'told', (msg.block, msg.rule, msg.at, me.block(msg.at).is)
export on_go = |me, msg| blocks.rule 'x', {block: 'stone', becomes: 'dirt'}";
    let mut app = with(&[("nodes/app.toml", &node), ("scripts/app.koto", script)]).unwrap();
    calm(&mut app);
    clean(&mut app);
    let place = Value::from([0.25, 0.0, 0.25]);
    let told = vec!["dirt".into(), "rust".into(), place, "dirt".into()];
    assert_eq!(app.tree().get(root(&app), "told"), Some(&Value::List(told)));
    go(&mut app, "go");
    assert!(log(&mut app).contains("only while the app is loaded"));
}

#[test]
fn what_scripts_do_wrong_is_told() {
    for (lines, expected) in [
        ("me.put (0, 0, 0), 'gold'", "there is no block `gold`"),
        ("me.put (0, 0, 0), 'lamp', {on: true}", "has no state `on`"),
        ("me.put (0, 0, 0), 'lamp', {lit: 3}", "can't be that"),
        ("me.put (0, 0), 'stone'", "a place was expected"),
        ("me.put (0, 40000, 0), 'stone'", "32 km"),
        ("me.block (0, -1e300, 0)", "32 km"),
        ("me.fill {box: (1, 1, 1)}, 'stone'", "a shape is"),
        (
            "me.fill {box: (1, -1, 1), at: (0, 0, 0)}, 'stone'",
            "a shape is",
        ),
        (
            "me.fill {ball: 1, at: (0, 0, 0), wide: 2}, 'stone'",
            "a shape is",
        ),
        (
            "me.fill {ball: 1e9, at: (0, 0, 0)}, 'stone'",
            "1000000 blocks",
        ),
        (
            "me.fill {box: (1e-9, 1e300, 1), at: (0, 0, 0)}, 'stone'",
            "1000000 blocks",
        ),
        (
            "me.fill {box: (1, 1, 1), at: (0, 0, 0)}, 'empty'",
            "use `dig`",
        ),
        ("me.dig {ball: 1e9, at: (0, 0, 0)}", "32 km"),
        ("me.set 'cells.rules', ()", "can't change while"),
        ("me.make('gate').put (0, 0, 0), 'stone'", "has no `cells`"),
        (
            "me.fill {box: (40, 40, 40), at: (0, 0, 0)}, 'stone'",
            "more than",
        ),
    ] {
        let mut app = doing("", lines);
        let log = log(&mut app);
        if !lines.contains("(40, 40, 40)") {
            assert!(log.contains(expected), "{lines}: {log}");
            assert!(app.blocks(root(&app)).is_empty());
        }
    }
}

#[test]
fn faults_in_blocks_and_rules_have_file_and_line() {
    let block = |text: &str| faults(&[("data/blocks/more.toml", text)]);
    for (text, expected) in [
        (
            "[a]\nmaterial = \"stone\"",
            "data/blocks/more.toml:1: a: needs `size`",
        ),
        (
            "[a]\nsize = 3\nmaterial = \"stone\"",
            "more.toml:2: a: `size` is a power of two",
        ),
        (
            "[a]\nsize = 4",
            "more.toml:1: a: needs a `material` or a `model`",
        ),
        (
            "[a]\nsize = 4\nmaterial = \"gold\"",
            "more.toml:3: a: there is no material `gold`",
        ),
        (
            "[a]\nsize = 4\nmodel = \"none\"",
            "a: its model has a fault: models/none.koto",
        ),
        (
            "[a]\nsize = 4\nmaterial = \"stone\"\nnode = \"b\"",
            "more.toml:4: a: there is no nodes/b.toml",
        ),
        (
            "[a]\nsize = 4\nmaterial = \"stone\"\nweight = 2",
            "more.toml:4: a: there is no key `weight`",
        ),
        (
            "[stone]\nsize = 4\nmaterial = \"stone\"",
            "stone: there are two blocks with this name",
        ),
        (
            "[empty]\nsize = 4\nmaterial = \"stone\"",
            "empty: a block can't have this name",
        ),
        ("a = 3", "more.toml:1: only tables belong here"),
        (
            "[a]\nsize = 4\nmaterial = \"stone\"\nstate.on = []",
            "more.toml:4: a: `state` is",
        ),
        (
            "[a]\nsize = 4\nmodel = \"gate\"\nmaterial = \"stone\"\nstate.on = [1, 2]\nlook = [{ when = { on = 2 }, clip = \"shut\" }]",
            "more.toml:6: a: the model gate has no clip `shut`",
        ),
        (
            "[a]\nsize = 4\nmaterial = \"stone\"\nstate.on = [1, 2]\nlook = [{ when = { on = 3 }, power = 0 }]",
            "more.toml:5: a: `on` of `a` can't be that",
        ),
    ] {
        let all = block(text);
        assert!(
            all.iter().any(|f| f.contains(expected)),
            "{expected}: {all:?}"
        );
    }
    let many: Vec<String> = (0..300).map(|n| n.to_string()).collect();
    let many = many.join(", ");
    let all = block(&format!(
        "[a]\nsize = 4\nmaterial = \"stone\"\nstate.x = [{many}]\nstate.y = [{many}]"
    ));
    assert!(all.iter().any(|f| f.contains("60000 blocks")), "{all:?}");

    let rule = |text: &str| faults(&[("rules/garden.toml", text)]);
    for (text, expected) in [
        (
            "[a]\nblock = \"stone\"",
            "rules/garden.toml:1: a: needs `becomes`",
        ),
        (
            "[a]\nblock = \"gold\"\nbecomes = \"dirt\"",
            "garden.toml:2: a: `block` there is no block `gold`",
        ),
        (
            "[a]\nblock = \"stone\"\nbecomes = \"gate\"",
            "garden.toml:3: a: a block can only become one of its own size",
        ),
        (
            "[a]\nblock = \"empty\"\nbecomes = \"empty\"",
            "that changes nothing",
        ),
        (
            "[a]\nblock = \"mixed\"\nbecomes = \"dirt\"",
            "can't change what is `mixed`",
        ),
        (
            "[a]\nblock = \"stone\"\nbecomes = \"dirt\"\nover = \"dirt\"",
            "garden.toml:4: a: there is no key `over`",
        ),
        (
            "[a]\nblock = \"stone\"\nbecomes = \"dirt\"\nabove = \"#none\"",
            "garden.toml:4: a: `above` no block has the tag",
        ),
        (
            "[a]\nblock = \"stone\"\nbecomes = \"dirt\"\nabove = { is = \"lamp\", lit = 7 }",
            "`lit` of `lamp` can't be that",
        ),
        (
            "[a]\nblock = \"stone\"\nbecomes = \"dirt\"\nnot = \"dirt\"",
            "`not` is a table",
        ),
        (
            "[a]\nblock = \"stone\"\nbecomes = \"dirt\"\naround = { is = \"dirt\", least = 30 }",
            "from 0 to 26",
        ),
        (
            "[a]\nblock = \"stone\"\nbecomes = \"dirt\"\nchance = 2",
            "`chance` is a number from 0 to 1",
        ),
    ] {
        let all = rule(text);
        assert!(
            all.iter().any(|f| f.contains(expected)),
            "{expected}: {all:?}"
        );
    }
    let node = "[cells]\nsize = 0.5\nrules = [\"none\"]\n[script]\nfile = \"scripts/app.koto\"";
    let all = faults(&[("nodes/app.toml", node)]);
    assert!(
        all.iter()
            .any(|f| f.contains("there is no rules/none.toml")),
        "{all:?}"
    );
    let node =
        "[cells]\nrules = [\"garden\"]\nsmoothing = true\n[script]\nfile = \"scripts/app.koto\"";
    let all = faults(&[("nodes/app.toml", node)]).join("\n");
    assert!(
        all.contains("`cells` needs a `size`") && all.contains("no property `cells.smoothing`"),
        "{all}"
    );
}

#[test]
fn only_sides_that_can_be_seen_are_drawn() {
    // Two by two by two, and a hole in the middle of nothing.
    let app = doing("", "me.fill {box: (1, 1, 1), at: (0, 0, 0)}, 'stone'");
    assert_eq!(app.things(0.0, 0.0).len(), 24);
    let app = doing("", "me.fill {box: (8, 8, 8), at: (0, 0, 0)}, 'stone'");
    assert_eq!(app.things(0.0, 0.0).len(), 6 * 16 * 16);
    // Blocks of a model hide nothing.
    let app = doing(
        "",
        "me.put (0, 0, 0), 'stone'
me.put (0, 0.5, 0), 'wire'",
    );
    assert_eq!(app.things(0.0, 0.0).len(), 7);
}

/// `cargo test --release -p lohko-app --test all blocks:: -- --ignored --nocapture`
#[test]
#[ignore = "it measures"]
fn how_many_blocks_can_change() {
    let rules = std::fs::read_to_string(folder("garden").join("rules/garden.toml")).unwrap();
    for wide in [8, 16, 32, 64] {
        let script = format!(
            "export on_start = |me, msg|
  me.set 'script.limit', 1000000
  me.fill {{box: ({wide}, 0.5, {wide}), at: (0, 0, 0)}}, 'stone'
  me.fill {{box: ({wide}, 2, {wide}), at: (0, 16, 0)}}, 'sand'"
        );
        let changes = [
            ("rules/garden.toml", rules.as_str()),
            ("scripts/app.koto", &script),
        ];
        let mut app = with(&changes).unwrap();
        let sand = count(&app, "sand").max(4 * 4 * wide * wide);
        let (mut most, mut all, mut steps) = (0.0f64, 0.0, 0);
        app.step();
        app.step();
        while app.awake() {
            let begin = std::time::Instant::now();
            app.step();
            let took = begin.elapsed().as_secs_f64() * 1000.0;
            most = most.max(took);
            all += took;
            steps += 1;
        }
        assert_eq!(count(&app, "sand"), sand);
        let begin = std::time::Instant::now();
        let seen = app.things(0.0, 0.0).len();
        let drawn = begin.elapsed().as_secs_f64() * 1000.0;
        println!(
            "{sand} grains fall: {:.2} ms a step, {most:.1} the longest, {steps} steps; {seen} sides in {drawn:.1} ms",
            all / f64::from(steps)
        );
    }
}

#[test]
fn a_new_version_leaves_the_emptiness_alone() {
    let toml = std::fs::read_to_string(folder("garden").join("app.toml")).unwrap();
    assert!(toml.contains("0.1"));
    let script = "export on_start = |me, msg|\n  me.put (0.5, 0.5, 0.5), 'stone'\n  me.put (16.5, 0.5, 0.5), 'stone'";
    let mut app = with(&[("scripts/app.koto", script)]).unwrap();
    calm(&mut app);
    let first = app.save().len();
    for version in 2..5 {
        let toml = toml.replace("0.1", &format!("0.{version}"));
        let new = package(&[("scripts/app.koto", script), ("app.toml", &toml)]).unwrap();
        app = App::open(new, &app.save()).unwrap_or_else(|f| panic!("{f:?}"));
        let now = app.save().len();
        assert!(now < first + 20_000, "{first}, then {now}");
    }
    calm(&mut app);
    assert_eq!(app.blocks(root(&app))["stone"], 2);
}
