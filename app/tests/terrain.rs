//! What the specification promises of land.

use lohko_app::{App, Fault, Files, Package, Value};
use lohko_terrain::drawn::{Cause, Map};

use crate::helpers::{folder, root};

fn with(changes: &[(&str, &str, &str)], lines: &str) -> Result<App, Vec<Fault>> {
    let mut files = Files::from_folder(&folder("quarry")).unwrap();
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
fn land_is_counted_if_asked_for() {
    let lines = "y = height(0, 0).floor()
box = {box: (1, 1, 1), at: (0.5, y - 4, 0.5)}
all = {box: (1, 1, 1), at: (0.5, y - 4, 0.5), land: true}
some = |found| found.values().fold 0, |sum, v| sum + v
me.set 'untold', size(me.blocks box)
me.set 'whole', some(me.blocks all)
me.dig {box: (1, 0.5, 1), at: (0.5, y - 4, 0.5)}
me.set 'half', some(me.blocks all)";
    let app = done(lines);
    assert_eq!(number(&app, "untold"), 0.0);
    assert_eq!(number(&app, "whole"), 1.0);
    assert_eq!(number(&app, "half"), 0.5);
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
fn land_can_be_as_it_was_again() {
    // A hole and a heap, and then neither: the same material at each place as before.
    let look =
        "all = []\nfor y in -8..8\n  all.push '{me.cell (0.25, height(0, 0) + y / 2, 0.25)}'\n";
    let app = done(&format!(
        "{look}me.set 'before', all\n\
         at = (0, height(0, 0), 0)\n\
         me.dig {{ball: 1.5, at}}\n\
         me.fill {{ball: 1, at: (0, at[1] + 2, 0)}}, 'sand'\n\
         {look}me.set 'changed', all\n\
         me.restore {{ball: 5, at}}\n\
         {look}me.set 'after', all"
    ));
    let before = texts(&app, "before");
    assert_ne!(before, texts(&app, "changed"));
    assert_eq!(before, texts(&app, "after"));
}

#[test]
fn all_that_was_built_can_go_at_once() {
    let look = "all = []\nfor x, y in tops\n  for i in 0..4\n    all.push '{me.cell (x + 0.25, y + i / 2, 0.25)}'\n";
    let app = done(&format!(
        "tops = ((0, height(0, 0)), (20, height(20, 0)))\n\
         {look}me.set 'before', all\n\
         for x, y in tops\n  me.fill {{ball: 1, at: (x, y + 1, 0)}}, 'sand'\n\
         {look}me.set 'changed', all\n\
         me.restore()\n\
         {look}me.set 'after', all"
    ));
    let before = texts(&app, "before");
    assert_ne!(before, texts(&app, "changed"));
    assert_eq!(before, texts(&app, "after"));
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
fn a_copy_to_save_stays_as_it_was_while_the_app_goes_on() {
    let mut app = doing("0");
    app.join(1);
    app.step();
    press(&mut app, 1, "heap");
    let (saved, copied) = (app.save(), app.copied());
    let (start, wait) = std::sync::mpsc::channel::<()>();
    let text = std::thread::spawn(move || {
        wait.recv().unwrap();
        copied.text()
    });
    for action in ["dig", "pave", "drop"] {
        press(&mut app, 1, action);
    }
    start.send(()).unwrap();
    assert_eq!(text.join().unwrap(), saved);
    assert_ne!(app.save(), saved);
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
        let mut files = Files::from_folder(&folder("quarry")).unwrap();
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
    let few = "seed = 6\nclearings = [[1, 4]]";
    let said = faults(&[("nodes/app.toml", "seed = 6", few)]);
    assert!(
        said[0].contains("`terrain.clearings` is a list of regions"),
        "{said:?}"
    );
    let small = "seed = 6\ntowns = [[0, 0, 20, 3, 1]]";
    let said = faults(&[("nodes/app.toml", "seed = 6", small)]);
    assert!(
        said[0].contains("`terrain.towns` is a list of cities"),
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
    let mut files = Files::from_folder(&folder("quarry")).unwrap();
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
fn what_is_built_at_the_surface_keeps_the_sea_out() {
    let lines = "me.make 'ball', {name: 'ball', 'node.place': (0, -4, 0)}
me.fill {box: (8, 0.5, 8), at: (0, -0.5, 0)}, 'crate'
me.set 'all', [me.cell((0, -2, 0)), me.cell((6, -2, 0))]";
    let changes = [("nodes/app.toml", "seed = 6", "seed = 7")];
    let mut app = with(&changes, lines).unwrap();
    app.step();
    assert_eq!(go(&mut app), "");
    assert_eq!(texts(&app, "all"), ["null", "water"]);
    // It falls as in air.
    (0..60).for_each(|_| drop(app.step()));
    let tree = app.tree();
    let ball = tree.find(root(&app), "ball").unwrap();
    let high = tree.get(ball, "node.place").unwrap().three().unwrap()[1];
    assert!(high < -7.5, "{high}");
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
    let mut files = Files::from_folder(&folder("quarry")).unwrap();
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

/// The quarry with a script of its own besides `on_go`.
fn with_script(changes: &[(&str, &str, &str)], script: &str, lines: &str) -> App {
    let script = format!("{script}\nexport on_build");
    let mut all = changes.to_vec();
    all.push(("scripts/app.koto", "export on_build", &script));
    let mut app = with(&all, lines).unwrap_or_else(|f| panic!("{f:?}"));
    app.step();
    app
}

fn ball(app: &App) -> [f64; 3] {
    let tree = app.tree();
    let ball = tree.find(root(app), "ball").unwrap();
    tree.get(ball, "node.place").unwrap().three().unwrap()
}

fn post(app: &mut App, what: &str) {
    app.post(root(app), what, []);
    app.step();
    assert_eq!(app.take_log(), Vec::<String>::new());
}

/// A ball in a room under the ground, which has its floor 10 m down.
const ROOM: &str = "y = height 0, 0
me.set 'y', y
me.dig {box: (6, 4, 6), at: (0, y - 10, 0)}
me.make 'ball', {name: 'ball', 'node.place': (0, y - 9, 0)}";

#[test]
fn a_room_under_the_sea_is_hollow() {
    let changes = [("nodes/app.toml", "seed = 6", "seed = 7")];
    let lines = "met = space.ray (0, 900, 0), (0, -1, 0), 9000
bed = met.place[1]
me.dig {box: (6, 4, 6), at: (0, bed - 10, 0)}
up = space.ray (0, bed - 8, 0), (0, 1, 0), 50
down = space.ray (0, bed - 8, 0), (0, -1, 0), 50
out = space.ray (0, bed - 3, 0), (0, 1, 0), 50
me.set 'inside', out.contains_key('inside') and not (up.contains_key('inside') or met.contains_key('inside'))
me.set 'roof', up.place[1] - bed
me.set 'floor', down.place[1] - bed";
    let mut app = with(&changes, lines).unwrap();
    app.step();
    assert_eq!(go(&mut app), "");
    assert!((number(&app, "roof") + 6.0).abs() < 0.5);
    assert!((number(&app, "floor") + 10.0).abs() < 0.5);
    assert_eq!(
        get(&app, "inside"),
        Value::Flag(true),
        "a ray tells that it begins in the ground"
    );
}

#[test]
fn what_is_buried_comes_to_the_surface() {
    let fills = ["'sand'", "'brick'", "'crate'"];
    for fill in fills {
        let bury = format!(
            "export on_bury = |me, msg|\n  me.fill {{ball: 1.5, at: me.find('ball').get('node.place')}}, {fill}"
        );
        let mut app = with_script(&[], &bury, ROOM);
        assert_eq!(go(&mut app), "");
        (0..200).for_each(|_| drop(app.step()));
        let y = number(&app, "y");
        let low = ball(&app)[1] - y;
        assert!((-10.5..-9.0).contains(&low), "{fill}: {low}");
        post(&mut app, "bury");
        let high = ball(&app)[1] - y;
        assert!((-9.0..-6.0).contains(&high), "{fill}: {high}");
        (0..600).for_each(|_| drop(app.step()));
        let after = ball(&app)[1] - y;
        assert!((-10.5..-6.0).contains(&after), "{fill}: {after}");
    }
}

#[test]
fn a_heap_beside_a_ball_leaves_it_where_it_is() {
    let heap = "export on_heap_up = |me, msg|\n  me.fill {ball: 0.8, at: (2, me.get('y') - 9.5, 2)}, 'sand'";
    let mut app = with_script(&[], heap, ROOM);
    assert_eq!(go(&mut app), "");
    (0..300).for_each(|_| drop(app.step()));
    let was = ball(&app);
    post(&mut app, "heap_up");
    (0..60).for_each(|_| drop(app.step()));
    let now = ball(&app);
    assert!(
        (0..3).all(|a| (now[a] - was[a]).abs() < 0.05),
        "{was:?} {now:?}"
    );
}

#[test]
fn another_land_is_solid_where_it_is_seen() {
    let lines = "y = height 0, 0\nme.make 'ball', {name: 'ball', 'node.place': (0, y + 1, 0)}";
    let other = "export on_other = |me, msg|
  me.set msg.name, msg.value
export on_look = |me, msg|
  at = me.find('ball').get 'node.place'
  met = space.ray (at[0], 5000, at[2]), (0, -1, 0), 9000, {without: me.find 'ball'}
  me.set 'under', met.place[1]";
    let place = [2_000_000.0, 2_100_000.0].map(Value::Float);
    for (name, value, is_higher) in [
        ("terrain.seed", Value::Int(9), false),
        ("terrain.seed", Value::Int(12), true),
        ("terrain.at", Value::List(place.to_vec()), true),
    ] {
        let mut app = with_script(&[], other, lines);
        assert_eq!(go(&mut app), "");
        (0..60).for_each(|_| drop(app.step()));
        let was = ball(&app)[1];
        let id = root(&app);
        let with = [("name".into(), name.into()), ("value".into(), value)];
        app.post(id, "other", with);
        app.step();
        assert_eq!(app.take_log(), Vec::<String>::new());
        (0..120).for_each(|_| drop(app.step()));
        post(&mut app, "look");
        let (now, under) = (ball(&app)[1], number(&app, "under"));
        assert!(now > under - 0.5, "{name}: {now} {under}");
        assert_eq!(under > was, is_higher);
        // It falls, or lies on the ground that has come over it.
        assert!(if is_higher {
            now < under + 3.0
        } else {
            now < was - 15.0
        });
    }
}

#[test]
#[ignore = "slow, for `just check`"]
fn slow_a_message_can_not_ask_about_too_much_land() {
    let far = |n: i32| {
        format!("n = 0\nfor i in 0..{n}\n  if me.cell((i * 16 - 8000, -50, 0))\n    n += 1")
    };
    assert_eq!(go(&mut doing(&far(20))), "");
    let log = go(&mut doing(&far(400)));
    assert!(log.contains("too many steps"), "{log}");
}

#[test]
fn the_same_places_again_cost_no_more() {
    assert_eq!(
        go(&mut doing("for i in 0..300\n  me.cell (i % 10, -50, 0)")),
        ""
    );
}

#[test]
#[ignore = "slow, for `just check`"]
fn slow_places_of_another_land_cost_again() {
    let lines = "for i in 0..300\n  me.set 'terrain.seed', i % 2 + 1\n  me.cell (0, -50, 0)";
    assert!(go(&mut doing(lines)).contains("too many steps"));
}

#[test]
fn a_long_ray_along_the_ground_is_possible() {
    assert_eq!(
        go(&mut doing("space.ray (3, 300, 5), (1, 0, 0.6), 1000")),
        ""
    );
}

#[test]
#[ignore = "slow, for `just check`"]
fn slow_what_was_made_before_costs_as_much() {
    let refused = |n: usize| {
        let mut app = doing(&format!("for i in 0..{n}\n  me.cell (i * 40, -50, 0)"));
        let first = go(&mut app);
        assert_eq!(first, go(&mut app), "{n}");
        !first.is_empty()
    };
    let refused: usize = std::thread::scope(|s| {
        let all: Vec<_> = (10..250)
            .step_by(20)
            .map(|n| s.spawn(move || refused(n)))
            .collect();
        all.into_iter()
            .map(|t| usize::from(t.join().unwrap()))
            .sum()
    });
    assert!((1..11).contains(&refused), "{refused}");
}

#[test]
fn land_has_cells_that_fit_and_stays_level() {
    let size = "needs a `cells.size` of 0.125, 0.25, 0.5 or 1";
    let level = "no `node.turn` and no `node.scale`";
    for (new, said) in [
        ("size = 0.5\n[node]\nturn = [0, 90, 0]", level),
        ("size = 0.5\n[node]\nscale = 2", level),
    ] {
        let faults = with(&[("nodes/app.toml", "size = 0.5", new)], "null").err();
        let faults = faults
            .unwrap_or_default()
            .iter()
            .map(Fault::to_string)
            .collect::<Vec<_>>();
        assert!(faults.iter().any(|f| f.contains(said)), "{new}: {faults:?}");
    }
    assert!(
        with(
            &[(
                "nodes/app.toml",
                "size = 0.5",
                "size = 0.5\n[node]\nturn = [0, 0, 0]"
            )],
            "null"
        )
        .is_ok()
    );
    let kinds = [("nodes/ball.toml", "[model]", "[cells]\nsize = 2\n[model]")];
    let small = [("nodes/ball.toml", "[model]", "[cells]\nsize = 1\n[model]")];
    for (changes, line, said) in [
        (&kinds, "me.make 'ball', {'terrain.seed': 5}", size),
        (
            &kinds,
            "ball = me.make 'ball', {}\nball.set 'terrain.seed', 5",
            size,
        ),
        (
            &small,
            "me.make 'ball', {'terrain.seed': 5, 'node.turn': (0, 9, 0)}",
            level,
        ),
        (
            &small,
            "ball = me.make 'ball', {'node.scale': 2}\nball.set 'terrain.seed', 5",
            level,
        ),
        (&small, "me.set 'node.turn', (0, 90, 0)", level),
        (&small, "me.set 'node.scale', 2", level),
        (
            &small,
            "up = me.make 'digger', {'node.turn': (0, 90, 0)}\nball = me.make 'ball', {'terrain.seed': 5}\nball.move_to up",
            "can't be turned or scaled there",
        ),
        (
            &small,
            "me.make 'ball', {'terrain.seed': 5, 'node.turn': (0, 0, 0)}",
            "",
        ),
    ] {
        let mut app = with(changes, line).unwrap();
        app.step();
        let log = go(&mut app);
        assert!(
            log.contains(said) && log.is_empty() == said.is_empty(),
            "{line}: {log}"
        );
    }
}

#[test]
fn what_is_dug_in_the_air_is_empty() {
    let changes = [
        (
            "nodes/app.toml",
            "size = 0.5",
            "size = 0.125\nrules = [\"fall\"]",
        ),
        (
            "data/blocks.toml",
            "[crate]",
            "[chip]\nsize = 4\nmaterial = \"wood\"\n[crate]",
        ),
    ];
    let mut files = Files::from_folder(&folder("quarry")).unwrap();
    for (path, old, new) in changes {
        let text = files.texts.get_mut(path).unwrap();
        assert!(text.contains(old), "{path} has no {old}");
        *text = text.replacen(old, new, 1);
    }
    let rule = "[goes]\nblock = 'crate'\nbelow = 'empty'\nbecomes = 'empty'\n";
    files.texts.insert("rules/fall.toml".into(), rule.into());
    files.texts.get_mut("scripts/app.koto").unwrap().push_str(
        "
export on_go = |me, msg|
  y = height(0.25, 0.25).floor() + 20
  me.set 'y', y
  me.put (0.06, y + 0.06, 0.06), 'chip'
  me.put (0.25, y + 0.75, 0.25), 'crate'
export on_open = |me, msg|
  me.dig {box: (0.1, 0.1, 0.1), at: (0.06, (me.get 'y') + 0.01, 0.06)}
",
    );
    let package = Package::load(files, vec![]).unwrap_or_else(|f| panic!("{f:?}"));
    let mut app = App::start(package, 1).unwrap_or_else(|f| panic!("{f:?}"));
    app.step();
    for (what, left) in [("go", 1), ("open", 0)] {
        app.post(root(&app), what, []);
        (0..60).for_each(|_| _ = app.step());
        let crates = app.blocks(root(&app)).get("crate").copied();
        assert_eq!(crates.unwrap_or(0), left, "{what} {:?}", app.take_log());
    }
}

/// A map of a plain at 300 m, 4 km wide, with the usual place of land in the middle.
pub fn plain() -> Vec<u8> {
    let low = lohko_terrain::landscape::START.map(|v| (v as i32 / 512 - 4) * 512);
    let cause = Cause {
        height: 300.0,
        temperature: 0.5,
        moisture: 0.5,
        ..Cause::default()
    };
    let map = Map::new(low, 128, vec![cause; 128 * 128], 1, 0.0);
    map.expect("it is a map").write()
}

fn with_map(bytes: Vec<u8>, name: &str) -> Result<App, Vec<Fault>> {
    let mut files = Files::from_folder(&folder("quarry")).unwrap();
    let node = files.texts.get_mut("nodes/app.toml").unwrap();
    *node = node.replace("seed = 6", &format!("seed = 6\n{name}"));
    let files = files.with_bytes([("data/plain.land".to_owned(), bytes)])?;
    App::start(Package::load(files, vec![])?, 1)
}

#[test]
fn land_follows_a_map_among_the_files() {
    let app = with_map(plain(), "map = 'plain'").unwrap_or_else(|f| panic!("{f:?}"));
    let solid = |y: f64| app.material(root(&app), [0.25, y, 0.25]).is_some();
    assert!(solid(270.0) && !solid(330.0));
    // Without its name the land is the seed's.
    let app = with_map(plain(), "").unwrap_or_else(|f| panic!("{f:?}"));
    assert!(app.material(root(&app), [0.25, 270.0, 0.25]).is_none());
}

#[test]
fn a_saved_island_can_go_on_on_a_map() {
    let mut old = with_map(plain(), "island = 3000").unwrap_or_else(|f| panic!("{f:?}"));
    old.step();
    let new = with_map(plain(), "map = 'plain'").unwrap_or_else(|f| panic!("{f:?}"));
    let app = App::open(new.package().clone(), &old.save()).unwrap_or_else(|f| panic!("{f:?}"));
    let saved: serde_json::Value = serde_json::from_str(&app.save()).unwrap();
    // The first node is the root.
    let own = saved["world"]["tree"]["nodes"]["0"]["properties"].as_object();
    let own = own.expect("the root has properties");
    assert!(own.contains_key("terrain.seed"), "{own:?}");
    assert!(own.keys().all(|k| !k.starts_with("terrain.island")));
    // Where the files still have it, it stays.
    let same = App::open(old.package().clone(), &old.save()).unwrap();
    assert!(same.save().contains("terrain.island"));
}

#[test]
fn what_is_wrong_with_a_map_is_told() {
    let said = |bytes, name: &str| {
        let faults = with_map(bytes, name).err().expect("it is wrong");
        faults.iter().map(Fault::to_string).collect::<String>()
    };
    let cut = plain()[..5000].to_vec();
    for (bytes, name, part) in [
        (plain(), "map = 'hills'", "there is no data/hills.land"),
        (
            cut,
            "map = 'plain'",
            "data/plain.land: is not a map of land",
        ),
        (
            plain(),
            "map = 'plain'\noverhangs = 1",
            "`terrain.overhangs`",
        ),
    ] {
        let said = said(bytes, name);
        assert!(said.contains(part), "{said}");
    }
}

#[test]
fn an_air_sky_over_the_sea_brings_water_sounds() {
    let changes = [
        ("nodes/app.toml", "seed = 6", "seed = 7"),
        (
            "nodes/app.toml",
            "[child.eye]",
            "[child.sky]\nsky.form = 'air'\nsky.wind = [0, 0, 0]\n[child.ear]\near.on = true\nnode.place = [0, 1, 0]\n[child.eye]",
        ),
    ];
    let mut app = with(&changes, "me.find('ear').set 'node.place', (0, 300, 0)").unwrap();
    let mut hearing = lohko_app::Hearing::default();
    app.step();
    let near = hearing.listen(&mut app, None);
    assert!(near.voices.iter().any(|(_, v)| v.volume > 0.20 && v.repeat));
    assert_eq!(go(&mut app), "");
    for _ in 0..180 {
        app.step();
    }
    assert!(hearing.listen(&mut app, None).voices.is_empty());
}

/// A street of a town, which is level at 5 m.
const STREET: (&str, &str, &str) = (
    "nodes/app.toml",
    "seed = 6",
    "seed = 6\ntowns = [[0, 0, 280, 5, 24]]",
);

#[test]
fn furniture_stands_on_the_land_and_what_slides_does_not_stumble() {
    for cells in [0.5, 0.25] {
        stand_and_slide(cells);
    }
}

fn stand_and_slide(cells: f64) {
    // Four short legs under a tall box, as a dresser has them.
    let lines = "all = []
for i in 0..12
  x = i * 1.37 - 8
  body = me.make 'thing', {name: 'thing{i}', 'node.place': (x, 5.02, -40.3 + i * 0.21), 'node.turn': (0, i * 17, 0)}
for name, form, size, at, speed in STARTS
  me.make 'mover', {name, 'node.place': at, 'shape.form': form, 'shape.size': size, 'body.speed': speed, 'body.turn_drag': if name == 'walker' then 1000 else 0.1}"
        .replace(
            "STARTS",
            "(('ball', 'ball', 0.25, (-20, 5.25, -44), (6, 0, 0)), ('box', 'box', (0.6, 0.6, 0.6), (-20, 5.3, -46), (6, 0, 0)), ('walker', 'capsule', (0.3, 1.2), (-20, 5.25, -48), (6, 0, 0)))",
        );
    let mut files = Files::from_folder(&folder("quarry")).unwrap();
    let text = files.texts.get_mut(STREET.0).unwrap();
    *text = text.replace(STREET.1, STREET.2);
    assert!(text.contains("size = 0.5") && text.contains(STREET.2));
    *text = text.replace("size = 0.5", &format!("size = {cells}"));
    for (path, text) in [
        (
            "nodes/thing.toml",
            "[body]\nkind = 'moving'\nmass = 40\n[shape]\nform = 'model'\n[model]\nname = 'dresser'\n",
        ),
        (
            "models/dresser.koto",
            "export make = |m|\n  m.bevel (0, 2, 0), (40, 25, 16), 1, 'wood'\n  for x, z in ((-16, -5), (16, -5), (-16, 5), (16, 5))\n    m.box (x, 0, z), (3, 2, 3), 'wood'\n",
        ),
        (
            "nodes/mover.toml",
            "[body]\nkind = 'moving'\nmass = 5\nfriction = 0\n",
        ),
    ] {
        files.texts.insert(path.into(), text.replace('\'', "\""));
    }
    let script = files.texts.get_mut("scripts/app.koto").unwrap();
    script.push_str(&format!(
        "\nexport on_go = |me, msg|\n  {}\n",
        lines.replace('\n', "\n  ")
    ));
    let mut app =
        App::start(Package::load(files, vec![]).unwrap(), 1).unwrap_or_else(|f| panic!("{f:?}"));
    app.step();
    assert_eq!(go(&mut app), "");
    let three = |app: &App, name: &str, what: &str| {
        let tree = app.tree();
        let id = tree.find(root(app), name).unwrap();
        tree.get(id, what).unwrap().three().unwrap()
    };
    let starts = ["ball", "box", "walker"].map(|n| (n, three(&app, n, "node.place")));
    for step in 1..=160 {
        app.step();
        for (name, from) in starts {
            let now = three(&app, name, "node.place");
            let gone = [0, 1, 2].map(|a| now[a] - from[a]);
            let far = f64::from(step) * 0.1;
            // They come down a little at first.
            let straight = (gone[0] - far).abs() < 0.02 && gone[2].abs() < 0.02;
            let level = (-0.32..0.02).contains(&gone[1]);
            assert!(
                straight && level,
                "{name} is at {gone:?} after {step} steps, cells {cells}"
            );
        }
    }
    for i in 0..12 {
        let name = format!("thing{i}");
        let at = three(&app, &name, "node.place");
        let turn = three(&app, &name, "node.turn");
        let stands = (at[1] - 5.0).abs() < 0.01 && turn[0].abs() < 0.5 && turn[2].abs() < 0.5;
        assert!(
            stands,
            "{name} is at {at:?}, turned {turn:?}, cells {cells}"
        );
    }
}

#[test]
fn a_town_tells_where_things_can_stand() {
    let lines = "found = me.spots (300, 3, 0), 60
me.set 'ids', found.each(|s| s.id).to_list()
me.set 'kinds', found.each(|s| s.kind).to_list()
me.set 'first', found.first()
me.set 'again', me.spots((300, 3, 0), 60) == found
me.set 'none', size me.spots((-900, 3, 0), 60)
me.set 'town', me.people (300, 3, 0)
me.set 'country', me.people (-900, 3, 0)";
    let changes = [
        ("nodes/app.toml", "[script]", "[script]\nlimit = 1000000"),
        (
            "nodes/app.toml",
            "[terrain]",
            "[terrain]\ntowns = [[300, 0, 200, 3, 24, 50]]",
        ),
    ];
    let mut app = with(&changes, lines).unwrap_or_else(|f| panic!("{f:?}"));
    app.step();
    assert_eq!(go(&mut app), "");
    let ids = texts(&app, "ids");
    assert!(ids.len() > 20, "{}", ids.len());
    let kinds = texts(&app, "kinds");
    assert!(
        ["room", "square", "street"]
            .iter()
            .all(|k| kinds.iter().any(|own| own == k))
    );
    let Value::Map(first) = get(&app, "first") else {
        panic!()
    };
    assert!(
        ["id", "kind", "by", "at", "turn", "size", "storey", "room"]
            .iter()
            .all(|k| first.contains_key(*k))
    );
    assert_eq!(get(&app, "again"), Value::Flag(true));
    assert_eq!(number(&app, "none"), 0.0);
    assert_eq!(number(&app, "town"), 0.5);
    assert!(number(&app, "country") <= 0.1);
    let wrong = done_with_fault("me.spots (0, 0, 0), 5000");
    assert!(wrong.contains("0 to 120"), "{wrong}");
}

#[test]
fn a_save_gets_the_towns_that_the_files_have_now() {
    let files = |towns: &str| {
        let mut files = Files::from_folder(&folder("quarry")).unwrap();
        let node = files.texts.get_mut("nodes/app.toml").unwrap();
        *node = node.replace("[terrain]", &format!("[terrain]\n{towns}"));
        let script = files.texts.get_mut("scripts/app.koto").unwrap();
        script.push_str("\nexport on_go = |me, msg|\n  me.set 'town', me.people (300, 3, 0)\n");
        Package::load(files, vec![]).unwrap()
    };
    let one = "towns = [[300, 0, 200, 3, 24, 50]]";
    let mut app = App::start(files(""), 1).unwrap();
    app.join(1);
    app.step();
    press(&mut app, 1, "dig");
    app.step();
    assert_eq!(go(&mut app), "");
    assert!(number(&app, "town") <= 0.1);
    let cells = |app: &App| {
        let saved: serde_json::Value = serde_json::from_str(&app.save()).unwrap();
        saved["world"]["fields"]["0"]["state"]["grid"].clone()
    };
    let mut other = App::open(files(one), &app.save()).unwrap();
    assert!(!cells(&app).is_null() && cells(&app) == cells(&other));
    assert_eq!(go(&mut other), "");
    assert_eq!(number(&other, "town"), 0.5);
    // And one that is gone from the files is gone from the land.
    let mut again = App::open(files(""), &other.save()).unwrap();
    go(&mut again);
    assert!(number(&again, "town") <= 0.1);
}

#[test]
fn an_island_has_sea_around_it() {
    let island = |lines| {
        let changes = [("nodes/app.toml", "[terrain]", "[terrain]\nisland = 3000")];
        with(&changes, lines)
    };
    let lines = "me.set 'middle', me.people (0, 0, 0)
me.set 'sea', me.people (9000, 0, 0)
me.set 'far', me.people (-90000, 0, 5000)";
    let mut app = island(lines).unwrap_or_else(|f| panic!("{f:?}"));
    app.step();
    assert_eq!(go(&mut app), "");
    assert!(number(&app, "middle") > 0.0);
    assert_eq!([number(&app, "sea"), number(&app, "far")], [0.0, 0.0]);
    // Its middle can be elsewhere.
    let away = [(
        "nodes/app.toml",
        "[terrain]",
        "[terrain]\nisland = 3000\nisland_x = -9000",
    )];
    let lines = "me.set 'middle', me.people (-9000, 0, 0)
me.set 'sea', me.people (0, 0, 0)";
    let mut app = with(&away, lines).unwrap();
    app.step();
    assert_eq!(go(&mut app), "");
    assert!(number(&app, "middle") > 0.0 && number(&app, "sea") == 0.0);
    let both = [(
        "nodes/app.toml",
        "[terrain]",
        "[terrain]\nisland = 3000\noverhangs = 1",
    )];
    assert!(with(&both, "").is_err());
}

fn done_with_fault(lines: &str) -> String {
    let mut app = doing(lines);
    go(&mut app)
}

#[test]
fn settings_of_the_land_can_change() {
    // The heights of a line of places.
    let more = "export on_look = |me, msg|
  heights = []
  for i in 0..24
    met = space.ray (i * 1.5, 900, 0), (0, -1, 0), 2000
    heights.push met.place[1]
  me.set 'line', heights
export on_other = |me, msg|
  me.set 'terrain.settings', msg.value";
    let mut app = with_script(&[], more, "1");
    let line = |app: &mut App| -> Vec<f64> {
        post(app, "look");
        let Value::List(all) = get(app, "line") else {
            panic!()
        };
        all.iter().map(|v| v.number().unwrap()).collect()
    };
    let other = |app: &mut App, name: &str, value: Value| {
        let value = Value::Map([(name.to_owned(), value)].into());
        app.post(root(app), "other", [("value".into(), value)]);
        app.step();
        app.take_log().join("\n")
    };
    let rough = |by: f64| Value::List(vec![Value::Float(by); 5]);
    // How uneven it is from place to place.
    let uneven = |line: &[f64]| -> f64 {
        let bends = line.windows(3).map(|w| (w[0] - 2.0 * w[1] + w[2]).abs());
        bends.sum()
    };
    let usual = line(&mut app);
    let [same, high, low] = [1.0, 2.0, 0.0].map(|by| {
        assert_eq!(other(&mut app, "spectrum", rough(by)), "");
        line(&mut app)
    });
    assert_eq!(same, usual);
    assert!(
        uneven(&high) > 1.5 * uneven(&usual) && uneven(&low) < uneven(&usual),
        "{high:?}\n{usual:?}\n{low:?}"
    );
    for (name, value) in [
        ("spectrum", Value::List(vec![Value::Int(3)])),
        ("hills", Value::Int(9)),
        ("seed", Value::Int(3)),
        ("overhangs", Value::Int(0)),
        ("cheese", Value::Int(1)),
    ] {
        let log = other(&mut app, name, value);
        assert!(log.contains("a map of settings"), "{name}: {log}");
    }
}

#[test]
fn a_draft_shows_another_land_without_making_it() {
    let app = doing("1");
    let picture = |seed: i64, settings: Value| {
        let mut draft = app
            .draft([seed.into(), settings], [0.0, 0.0], 800.0, 64)
            .unwrap();
        let mut all = Vec::new();
        loop {
            let some = draft.next(10);
            if some.is_empty() {
                return all;
            }
            all.extend(some);
        }
    };
    let seed = get(&app, "terrain.seed");
    let Value::Int(seed) = seed else { panic!() };
    let none = || Value::Map([].into());
    let same = picture(seed, none());
    assert_eq!(same.len(), 64 * 64 * 4);
    assert_eq!(same, picture(seed, none()));
    assert_ne!(same, picture(seed + 1, none()));
    let flat = [("hills".to_owned(), Value::Int(0))].into();
    assert_ne!(same, picture(seed, Value::Map(flat)));
    assert_eq!(get(&app, "terrain.seed"), Value::Int(seed));
    let wrong = [("hills".to_owned(), Value::Int(9))].into();
    let refused = app.draft([1.into(), Value::Map(wrong)], [0.0; 2], 800.0, 64);
    assert!(refused.is_err());
}

#[test]
fn it_is_colder_higher_up() {
    let lines = "low, high = (me.climate (0, 10, 0)), (me.climate (0, 900, 0))
me.set 'low', low.degrees
me.set 'high', high.degrees
me.set 'biome', low.biome
me.set 'moisture', low.moisture";
    let app = done(lines);
    let (low, high) = (number(&app, "low"), number(&app, "high"));
    assert!(low > high + 5.0 && low < 60.0, "{low} {high}");
    assert!((0.0..=1.0).contains(&number(&app, "moisture")));
    assert!(get(&app, "biome").text().is_some_and(|b| !b.is_empty()));
}

#[test]
fn the_ground_is_known_without_a_ray() {
    let lines = "for i in 0..12
  x, z = i * 7.3, i * 3.1
  met = space.ray (x, 900, z), (0, -1, 0), 2000
  high = me.ground (x, 900, z)
  if (high - met.place[1]).abs() > 1
    throw '{high} is not {met.place[1]}'
  if (me.ground((x, high - 5, z)) - high).abs() > 0.001
    throw 'it is over what is in the ground'";
    assert_eq!(done_with_fault(lines), "");
}
