//! What the specification promises of land.

use std::path::PathBuf;

use atom_app::{App, Fault, Files, Id, Package, Value};

fn folder() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/apps/quarry"))
}

fn with(changes: &[(&str, &str, &str)], lines: &str) -> Result<App, Vec<Fault>> {
    let mut files = Files::from_folder(&folder()).unwrap();
    for (path, old, new) in changes {
        let text = files.texts.get_mut(*path).unwrap();
        assert!(text.contains(old), "{path} has no {old}");
        *text = text.replace(old, new);
    }
    let script = files.texts.get_mut("scripts/app.koto").unwrap();
    let lines = lines.replace('\n', "\n  ");
    script.push_str(&format!("\nexport on_go = |me, msg|\n  {lines}\n"));
    App::start(Package::load(files, vec![])?, 1)
}

/// The quarry, whose script does `lines` at `on_go`.
fn doing(lines: &str) -> App {
    let mut app = with(&[], lines).unwrap_or_else(|f| panic!("{f:?}"));
    app.step();
    app
}

fn root(app: &App) -> Id {
    app.tree().root().unwrap()
}

fn go(app: &mut App) -> String {
    app.post(root(app), "go", []);
    app.step();
    app.take_log().join("\n")
}

fn done(lines: &str) -> App {
    let mut app = doing(lines);
    assert_eq!(go(&mut app), "");
    app
}

fn get(app: &App, name: &str) -> Value {
    app.tree()
        .get(root(app), name)
        .cloned()
        .unwrap_or_else(|| panic!("{name}"))
}

fn number(app: &App, name: &str) -> f64 {
    get(app, name).number().unwrap()
}

fn texts(app: &App, name: &str) -> Vec<String> {
    let Value::List(all) = get(app, name) else {
        panic!("{name}");
    };
    all.iter()
        .map(|v| v.text().unwrap_or("null").to_owned())
        .collect()
}

fn press(app: &mut App, person: i64, action: &str) {
    app.press(person, action, true);
    app.press(person, action, false);
    app.step();
}

/// The place of the ground and what it is there, from above.
const DOWN: &str = "down = |x, z| space.ray (x, 900, z), (0, -1, 0), 2000\n";

#[test]
fn a_ray_finds_the_ground_everywhere() {
    let lines = "misses = 0\nfor i in -12..12\n  for j in -12..12\n    if not down i, j * 2\n      misses += 1\nme.set 'misses', misses";
    let changes = [("nodes/app.toml", "[script]", "[script]\nlimit = 1000000")];
    let mut app = with(&changes, &format!("{DOWN}{lines}")).unwrap();
    assert_eq!(go(&mut app), "");
    assert_eq!(number(&app, "misses"), 0.0);
}

#[test]
fn digging_tells_what_was_there_and_leaves_a_hole() {
    let lines = "y = height 0, 0
top = (0, y - 0.5, 0)
me.set 'before', [me.cell(top), me.cell((0, y + 2, 0)), me.cell((0, y - 40, 0))]
gone = me.dig {ball: 2, at: (0, y, 0)}
me.set 'gone', gone
me.set 'after', [me.cell(top), me.cell((0, y - 40, 0))]
me.set 'y', y
me.set 'deeper', me.dig {box: (1, 3, 1), at: (0, y - 5, 0)}
me.set 'again', me.dig {ball: 2, at: (0, y, 0)}";
    let mut app = done(lines);
    assert_eq!(texts(&app, "before"), ["grass", "null", "stone"]);
    assert_eq!(texts(&app, "after"), ["null", "stone"]);
    let Value::Map(gone) = get(&app, "gone") else {
        panic!()
    };
    // Half a ball, more or less, in cells of half a metre.
    let all: f64 = gone.values().filter_map(Value::number).sum();
    assert!((70.0..200.0).contains(&all), "{gone:?}");
    assert!(gone.contains_key("grass"), "{gone:?}");
    let Value::Map(deeper) = get(&app, "deeper") else {
        panic!()
    };
    assert_eq!(deeper.values().filter_map(Value::number).sum::<f64>(), 24.0);
    assert_eq!(get(&app, "again"), Value::Map(Default::default()));
    // Nobody can stand there any more.
    app.join(1);
    app.step();
    let y = number(&app, "y");
    let seen = with(&[], "me.set 'y', height(0, 0)").map(|mut a| {
        assert_eq!(go(&mut a), "");
        number(&a, "y")
    });
    assert_eq!(seen.unwrap(), y);
}

#[test]
fn a_ball_falls_into_a_hole_and_the_ground_holds_it() {
    let lines = "y = height 0, 0
me.set 'y', y
me.make 'ball', {name: 'ball', 'node.place': (0, y + 1, 0)}
me.after 3, 'open'";
    let mut app = with(
        &[(
            "scripts/app.koto",
            "export on_build",
            "export on_open = |me, msg|\n  y = me.get 'y'\n  me.dig {box: (8, 8, 8), at: (0, y - 7, 0)}\nexport on_build",
        )],
        lines,
    )
    .unwrap();
    assert_eq!(go(&mut app), "");
    let ball = |app: &App| {
        let id = app
            .tree()
            .ids()
            .find(|id| app.tree().get(*id, "node.name").and_then(Value::text) == Some("ball"));
        app.tree()
            .get(id.unwrap(), "node.place")
            .unwrap()
            .three()
            .unwrap()[1]
    };
    let y = number(&app, "y");
    (0..150).for_each(|_| drop(app.step()));
    let high = ball(&app);
    assert!((high - y).abs() < 1.0, "{high} {y}");
    (0..200).for_each(|_| drop(app.step()));
    let deep = ball(&app);
    assert!(deep < y - 5.0 && deep > y - 8.0, "{deep} {y}");
    assert_eq!(app.take_log(), Vec::<String>::new());
}

#[test]
fn materials_are_cells_without_being_blocks() {
    let lines = "y = height 0, 0
me.fill {box: (2, 2, 2), at: (0, y + 5, 0)}, 'brick'
me.fill {box: (2, 2, 2), at: (0, y + 9, 0)}, 'sand'
me.put (0, y + 12.25, 0), 'crate'
me.set 'all', [me.cell((0, y + 5, 0)), me.cell((0, y + 9, 0)), me.cell((0, y + 12.25, 0))]
met = down 0, 0
me.set 'first', met.block
me.put (0, y + 12.25, 0), 'empty'
met = down 0, 0
me.set 'second', met.block
me.set 'high', met.place[1] - y
me.paint {ball: 3, at: (0, y, 0)}, 'brick'
me.set 'painted', me.cell (0, y - 0.5, 0)
me.set 'block', me.block (0, y + 5, 0)";
    let app = done(&format!("{DOWN}{lines}"));
    assert_eq!(texts(&app, "all"), ["brick", "sand", "wood"]);
    assert_eq!(get(&app, "first").text(), Some("crate"));
    assert_eq!(get(&app, "second").text(), Some("sand"));
    assert!((number(&app, "high") - 11.0).abs() < 0.3);
    assert_eq!(get(&app, "painted").text(), Some("brick"));
    assert_eq!(app.blocks(root(&app)).get("crate"), None);
}

#[test]
fn a_save_goes_on_with_the_same_land() {
    let mut app = doing("me.set 'y', height(-3, -3)");
    app.join(1);
    app.step();
    for action in ["dig", "pave", "heap", "dig", "drop"] {
        press(&mut app, 1, action);
        app.step();
    }
    let saved = app.save();
    assert!(saved.len() < 20_000, "{}", saved.len());
    let files = {
        let mut files = Files::from_folder(&folder()).unwrap();
        files
            .texts
            .get_mut("scripts/app.koto")
            .unwrap()
            .push_str("\nexport on_go = |me, msg|\n  me.set 'y', height(-3, -3)\n");
        files
    };
    let mut other = App::open(Package::load(files, vec![]).unwrap(), &saved).unwrap();
    assert_eq!(go(&mut app), "");
    assert_eq!(go(&mut other), "");
    assert_eq!(get(&app, "y"), get(&other, "y"));
    for _ in 0..200 {
        app.step();
        other.step();
    }
    assert_eq!(app.save(), other.save());
}

#[test]
fn what_is_wrong_is_told() {
    let faults = |changes: &[(&str, &str, &str)]| {
        let faults = with(changes, "null").err().unwrap_or_default();
        faults.iter().map(Fault::to_string).collect::<Vec<_>>()
    };
    let said = faults(&[("app.toml", "modules = [\"terrain\"]", "")]);
    assert!(
        said[0].contains("needs `modules = [\"terrain\"]`"),
        "{said:?}"
    );
    let said = faults(&[("nodes/app.toml", "size = 0.5", "size = 2")]);
    assert!(said[0].contains("`cells.size` of 0.125"), "{said:?}");
    let said = faults(&[("nodes/app.toml", "seed = 6", "seed = 6\nhills = 9")]);
    assert!(
        said[0].contains("`terrain.hills` is a number from 0 to 2.5"),
        "{said:?}"
    );
    let said = faults(&[("nodes/app.toml", "seed = 6", "seed = 6\nat = [1, -4]")]);
    assert!(
        said[0].contains("`terrain.at` is a list of two numbers"),
        "{said:?}"
    );
    for (line, said) in [
        (
            "me.dig {box: (24, 24, 24), at: (0, 0, 0)}",
            "100000 cells of land",
        ),
        (
            "me.fill {ball: 1, at: (0, 0, 0)}, 'cheese'",
            "there is no block `cheese`",
        ),
        (
            "me.fill {ball: 1, at: (0, 0, 0)}, 'sand', {on: true}",
            "`sand` has no state `on`",
        ),
        (
            "me.fill {ball: 1, at: (0, 0, 0)}, 'water'",
            "there is no block `water`",
        ),
        ("me.set 'terrain.hills', 2", "terrain.hills"),
    ] {
        let log = go(&mut doing(line));
        assert!(log.contains(said), "{line}: {log}");
    }
}

#[test]
fn rules_take_the_ground_as_something_that_is_there() {
    let mut files = Files::from_folder(&folder()).unwrap();
    let node = files.texts.get_mut("nodes/app.toml").unwrap();
    *node = node.replace("size = 0.5", "size = 0.5\nrules = [\"fall\"]");
    let rules = "[comes]\nblock = 'empty'\nabove = 'crate'\nbecomes = 'crate'\n[goes]\nblock = 'crate'\nbelow = 'empty'\nbecomes = 'empty'\n";
    files.texts.insert("rules/fall.toml".into(), rules.into());
    let lines = "\nexport on_go = |me, msg|\n  y = height 0.25, 0.25\n  me.set 'y', y\n  me.put (0.25, y + 4, 0.25), 'crate'\nexport on_open = |me, msg|\n  me.dig {box: (3, 4, 3), at: (0, me.get('y') - 4, 0)}\n";
    files
        .texts
        .get_mut("scripts/app.koto")
        .unwrap()
        .push_str(lines);
    let mut app = App::start(Package::load(files, vec![]).unwrap(), 1).unwrap();
    app.step();
    assert_eq!(go(&mut app), "");
    let y = number(&app, "y");
    let high = |app: &App| {
        let mut all = (0..40).map(|i| y + 5.0 - f64::from(i) * 0.5);
        let found = all.find(|y| app.block(root(app), [0.25, *y, 0.25]).0 == "crate");
        assert_eq!(app.blocks(root(app)).get("crate"), Some(&1));
        found.unwrap()
    };
    (0..300).for_each(|_| drop(app.step()));
    assert!((high(&app) - y).abs() <= 1.0, "{} {y}", high(&app));
    // It falls on when the ground below it goes.
    app.post(root(&app), "open", []);
    (0..300).for_each(|_| drop(app.step()));
    assert!((high(&app) - y + 4.0).abs() <= 1.0, "{} {y}", high(&app));
    assert_eq!(app.take_log(), Vec::<String>::new());
}

#[test]
fn things_float_in_the_sea() {
    let changes = [
        ("nodes/app.toml", "seed = 6", "seed = 7"),
        (
            "nodes/ball.toml",
            "kind = \"moving\"",
            "kind = \"moving\"\nmass = 40",
        ),
    ];
    let lines = "me.make 'ball', {name: 'ball', 'node.place': (0, 2, 0)}
me.set 'all', [me.cell((0, 1, 0)), me.cell((0, -1, 0))]";
    let mut app = with(&changes, lines).unwrap();
    app.step();
    assert_eq!(go(&mut app), "");
    assert_eq!(texts(&app, "all"), ["null", "water"]);
    (0..1200).for_each(|_| drop(app.step()));
    let tree = app.tree();
    let ball = tree.find(root(&app), "ball").unwrap();
    let high = tree.get(ball, "node.place").unwrap().three().unwrap()[1];
    assert!(high.abs() < 0.5, "{high}");
}

#[test]
fn a_refused_message_leaves_the_land_as_it_was() {
    let changes = [(
        "scripts/app.koto",
        "export on_build",
        "export on_wrong = |me, msg|\n  y = height 0, 0\n  me.dig {box: (4, 4, 4), at: (0, y - 4, 0)}\n  me.set 'dug', 1\n  refuse 'no'\nexport on_build",
    )];
    let mut app = with(&changes, "me.set 'y', height(0, 0)").unwrap();
    app.step();
    assert_eq!(go(&mut app), "");
    let y = number(&app, "y");
    app.post(root(&app), "wrong", []);
    app.step();
    app.take_log();
    assert_eq!(go(&mut app), "");
    assert_eq!(number(&app, "y"), y);
    assert_eq!(
        app.material(root(&app), [0.1, y - 1.0, 0.1]).as_deref(),
        Some("dirt")
    );
}

const WALLS: &str = "[brick]\nsize = [4, 8]\nmaterial = \"brick\"\n
[wall]\nsize = 16\nparts = [\"brick\", \"brick\", \"brick\", \"brick\", \"brick\", \"brick\", \"brick\", \"brick\"]\n
[crate]";

/// A wall stands on land that nobody has changed, until the land below it is dug away.
#[test]
fn a_wall_falls_when_the_land_below_is_dug() {
    let rule = "[wall-falls]\nblock = \"wall\"\nbelow = { within = \"empty\", least = 4 }\nbecomes = \"empty\"\n";
    let mut files = Files::from_folder(&folder()).unwrap();
    files.texts.insert("rules/walls.toml".into(), rule.into());
    let mut change = |path: &str, old: &str, new: &str| {
        let text = files.texts.get_mut(path).unwrap();
        assert!(text.contains(old), "{path} has no {old}");
        *text = text.replacen(old, new, 1);
    };
    change("data/blocks.toml", "[crate]", WALLS);
    change(
        "nodes/app.toml",
        "size = 0.5",
        "size = 0.125\nrules = [\"walls\"]",
    );
    // The wall is as deep in the ground as it can be with all of its base on land.
    let script = "
export on_go = |me, msg|
  y = (height(5, 5) * 2).floor() / 2 - 0.5
  me.set 'high', y
  me.put (5.1, y + 0.1, 5.1), 'wall'
export on_hole = |me, msg|
  me.dig {box: (0.25, 0.25, 0.25), at: (5.125, me.get('high'), 5.125), size: 4}
export on_under = |me, msg|
  me.dig {box: (0.5, 0.5, 0.5), at: (5.25, me.get('high') - 0.5, 5.25)}
";
    files
        .texts
        .get_mut("scripts/app.koto")
        .unwrap()
        .push_str(script);
    let package = Package::load(files, vec![]).unwrap_or_else(|f| panic!("{f:?}"));
    let mut app = App::start(package, 1).unwrap_or_else(|f| panic!("{f:?}"));
    app.step();
    let send = |app: &mut App, what: &str| {
        app.post(root(app), what, []);
        (0..40).for_each(|_| drop(app.step()));
        assert_eq!(app.take_log().join("\n"), "");
    };
    let count = |app: &App, id: &str| app.blocks(root(app)).get(id).copied().unwrap_or(0);
    send(&mut app, "go");
    assert_eq!(count(&app, "wall"), 1, "it stands on the land");
    let mut other = App::open(app.package().clone(), &app.save()).unwrap();
    send(&mut app, "under");
    assert_eq!(count(&app, "wall"), 0, "nothing is below it");
    // Where a piece of a wall goes, there is air and not the ground that was there before.
    send(&mut other, "hole");
    let y = number(&other, "high");
    assert_eq!((count(&other, "wall"), count(&other, "brick")), (0, 7));
    assert_eq!(other.material(root(&other), [5.1, y + 0.1, 5.1]), None);
    assert!(other.material(root(&other), [5.4, y + 0.1, 5.1]).is_some());
}
