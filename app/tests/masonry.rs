//! What the design promises of blocks that are made of smaller blocks.

use lohko_app::{App, Fault, Package, Value, open_folder};

use crate::helpers::{changed, folder, root};

fn masonry() -> App {
    let mut app = App::start(open_folder(&folder("masonry")).unwrap(), 1).unwrap();
    app.step();
    clean(&mut app);
    app
}

fn with(changes: &[(&str, &str)]) -> Result<App, Vec<Fault>> {
    let files = changed("masonry", changes);
    App::start(Package::load(files, vec![])?, 1)
}

/// The masonry without its rules, and with nothing in it.
fn empty(rules: &str, lines: &str) -> App {
    let script = std::fs::read_to_string(folder("masonry").join("scripts/app.koto")).unwrap();
    let (_, rest) = script.split_once("# A hole").unwrap();
    let lines = lines.replace('\n', "\n  ");
    let script = format!("export on_start = |me, msg|\n  {lines}\n\n# A hole{rest}");
    let changes = [("rules/masonry.toml", rules), ("scripts/app.koto", &script)];
    let mut app = with(&changes).unwrap_or_else(|f| panic!("{f:?}"));
    app.step();
    clean(&mut app);
    app
}

fn faults(changes: &[(&str, &str)]) -> String {
    let faults = with(changes).err().unwrap_or_default();
    let faults: Vec<String> = faults.iter().map(Fault::to_string).collect();
    faults.join("\n")
}

fn map<const N: usize>(all: [(&str, Value); N]) -> Value {
    Value::Map(all.map(|(k, v)| (k.to_owned(), v)).into())
}

fn send<const N: usize>(app: &mut App, what: &str, with: [(&str, Value); N]) {
    app.post(root(app), what, with.map(|(k, v)| (k.to_owned(), v)));
    app.step();
}

fn steps(app: &mut App, count: usize) {
    for _ in 0..count {
        app.step();
    }
}

fn clean(app: &mut App) {
    assert_eq!(app.take_log().join("\n"), "");
}

fn count(app: &App, id: &str) -> usize {
    app.blocks(root(app)).get(id).copied().unwrap_or(0)
}

fn is(app: &App, at: [f64; 3]) -> String {
    app.block(root(app), at).0
}

fn state(app: &App, at: [f64; 3], name: &str) -> Value {
    app.block(root(app), at).1[name].clone()
}

fn material(app: &App, at: [f64; 3]) -> Option<String> {
    app.material(root(app), at)
}

const WALL: [f64; 3] = [0.25, 0.75, -0.75];

#[test]
fn a_hole_goes_through_a_wall() {
    let mut app = masonry();
    let walls = count(&app, "wall");
    assert_eq!((is(&app, WALL).as_str(), count(&app, "brick")), ("wall", 0));
    assert!(material(&app, WALL).is_some(), "a wall is of its bricks");
    send(&mut app, "hole", [("at", WALL.into())]);
    clean(&mut app);
    assert_eq!(is(&app, WALL), "empty");
    assert_eq!(material(&app, WALL), None);
    assert!(count(&app, "wall") < walls);
    assert!(count(&app, "brick") > 20, "what is left of the walls");
    // Pieces are no smaller than was asked, and far away nothing has changed.
    let at = [0.25, 0.75 - 0.4, -0.75];
    let left = is(&app, at);
    assert!(left == "brick" || left == "stone", "{left}");
    assert!(state(&app, at, "size").number().unwrap() >= 4.0);
    assert_eq!(is(&app, [-2.25, 0.25, -0.75]), "wall");
    let gone = app.tree().get(root(&app), "gone").cloned();
    assert!(gone.is_none_or(|g| matches!(g, Value::Map(_))));
}

#[test]
fn what_is_refused_leaves_blocks_whole() {
    let mut app = masonry();
    let before = app.blocks(root(&app));
    send(&mut app, "both", [("at", WALL.into())]);
    assert!(!app.take_log().is_empty());
    assert_eq!(app.blocks(root(&app)), before);
    assert_eq!(is(&app, WALL), "wall");
}

#[test]
fn much_of_one_block_stays_one_cell() {
    let small = empty(
        "",
        "me.fill {box: (0.5, 0.5, 0.5), at: (0.25, 0, 0.25)}, 'stone'",
    );
    let large = empty("", "me.fill {box: (32, 32, 32), at: (16, 0, 16)}, 'stone'");
    assert_eq!(count(&large, "stone"), 64 * 64 * 64);
    let more = large.save().len() as i64 - small.save().len() as i64;
    assert!(more < 200, "{more} more bytes for 262,143 more blocks");
    // They don't all look the same.
    let variant = |x: usize| state(&large, [x as f64 / 2.0 + 0.1, 1.0, 1.0], "variant");
    let all: Vec<f64> = (0..40).filter_map(|x| variant(x).number()).collect();
    assert!((1..=4).all(|n| all.contains(&f64::from(n))), "{all:?}");
}

#[test]
fn a_piece_keeps_the_look_that_it_had() {
    let mut app = masonry();
    let at = [-0.9, -0.1, -2.1];
    let before = state(&app, at, "variant");
    let mut again = App::open(open_folder(&folder("masonry")).unwrap(), &app.save()).unwrap();
    assert_eq!(state(&again, at, "variant"), before);
    for app in [&mut app, &mut again] {
        send(app, "hole", [("at", WALL.into())]);
        send(app, "hole", [("at", [-1.1, -0.1, -2.6].into())]);
        assert_eq!(is(app, at), "stone");
    }
    assert_eq!(app.save(), again.save());
    let mut third = App::open(open_folder(&folder("masonry")).unwrap(), &app.save()).unwrap();
    for _ in 0..200 {
        app.step();
        third.step();
    }
    assert_eq!(app.save(), third.save());
}

/// The masonry with only this in it, and with beams that can be slopes.
fn slopes(lines: &str) -> App {
    let blocks = std::fs::read_to_string(folder("masonry").join("data/blocks.toml")).unwrap();
    let (first, beam) = blocks.split_once("[beam]").unwrap();
    let more = "\"stairs\", \"slope\", \"under\"]";
    let blocks = format!("{first}[beam]{}", beam.replacen("\"stairs\"]", more, 1));
    let script = format!(
        "export on_start = |me, msg|\n  {}\n
export on_hole = |me, msg| me.dig {{ball: 0.1, at: msg.at, size: 2}}
export on_ball = |me, msg| me.make 'ball', {{name: 'ball', 'node.place': msg.at}}
export on_ray = |me, msg|
  met = space.ray msg.at, (0, -1, 0), 9
  me.set 'high', if met then met.place[1] else null
  me.set 'face', if met then met.face else null",
        lines.replace('\n', "\n  ")
    );
    let changes = [
        ("data/blocks.toml", blocks.as_str()),
        ("scripts/app.koto", &script),
        ("rules/masonry.toml", ""),
    ];
    let mut app = with(&changes).unwrap_or_else(|f| panic!("{f:?}"));
    steps(&mut app, 2);
    clean(&mut app);
    app
}

#[test]
fn a_slope_has_no_steps() {
    let mut app = slopes("me.put (0.1, 0.1, 0.1), 'beam', {shape: 'slope-north'}");
    // It is high in the north, which is -z.
    for i in 1..20 {
        let z = f64::from(i) * 0.025;
        send(&mut app, "ray", [("at", [0.2, 2.0, z].into())]);
        let high = app.tree().get(root(&app), "high").and_then(Value::number);
        assert!((high.unwrap() - (0.5 - z)).abs() < 1e-4, "{z}: {high:?}");
        let face = app.tree().get(root(&app), "face").cloned();
        let [_, up, south] = face.and_then(|f| f.three()).unwrap();
        assert!((up - south).abs() < 1e-6 && up > 0.7);
    }
    assert!(material(&app, [0.2, 0.2, 0.1]).is_some());
    assert!(material(&app, [0.2, 0.45, 0.4]).is_none());
}

#[test]
fn a_ray_goes_over_the_empty_half_of_a_slab() {
    let mut app = slopes("me.put (0.1, 0.1, 0.1), 'beam', {shape: 'slab'}");
    send(&mut app, "ray", [("at", [0.2, 2.0, 0.2].into())]);
    let high = app.tree().get(root(&app), "high").and_then(Value::number);
    assert!((high.unwrap() - 0.25).abs() < 1e-6, "{high:?}");
}

#[test]
fn things_go_down_a_slope() {
    let lines = "me.fill {box: (4, 0.5, 4), at: (0, -0.5, 0)}, 'plate'
for i in 0..6
  me.fill {box: (4, 0.5, 0.5), at: (0, i * 0.5, 0.75 - i * 0.5)}, 'beam', {shape: 'slope-north'}";
    let mut app = slopes(lines);
    send(&mut app, "ball", [("at", [0.0, 3.0, -1.25].into())]);
    let ball = app.tree().find(root(&app), "ball").unwrap();
    let mut count = 0;
    loop {
        steps(&mut app, 1);
        let [x, y, z] = app.place(ball).at;
        if z > 0.9 {
            break;
        }
        let over = y - (1.0 - z);
        assert!((-0.05..0.8).contains(&over) && x.abs() < 0.2, "{x} {y} {z}");
        count += 1;
        assert!(count < 300, "it stays at {x} {y} {z}");
    }
    clean(&mut app);
}

#[test]
fn what_is_left_of_a_slope_is_as_steep() {
    let mut app = slopes("me.put (0.1, 0.1, 0.1), 'beam', {shape: 'slope-north'}");
    let before = [0.05, 0.25, 0.45].map(|z| material(&app, [0.45, 0.49 - z, z]));
    assert!(before.iter().all(Option::is_some));
    send(&mut app, "hole", [("at", [0.06, 0.06, 0.06].into())]);
    clean(&mut app);
    assert!(material(&app, [0.06, 0.06, 0.06]).is_none());
    // The slanted side goes on over smaller slopes.
    for z in [0.05, 0.12, 0.3, 0.41] {
        send(&mut app, "ray", [("at", [0.45, 2.0, z].into())]);
        let high = app.tree().get(root(&app), "high").and_then(Value::number);
        assert!((high.unwrap() - (0.5 - z)).abs() < 1e-4, "{z}: {high:?}");
    }
    let shape = state(&app, [0.45, 0.26, 0.2], "shape");
    assert_eq!(shape, Value::Text("slope-north".into()));
}

#[test]
fn a_block_of_named_parts_has_no_slopes() {
    let faults = faults(&[(
        "data/blocks.toml",
        "[a]\nsize = 8\nmaterial = \"stone\"\n[b]\nsize = 16\nshapes = [\"full\", \"slope\"]\n\
         parts = [\"a\", \"a\", \"a\", \"a\", \"a\", \"a\", \"a\", \"a\"]",
    )]);
    assert!(
        faults.contains("can't have the shapes `slope` and `under`"),
        "{faults}"
    );
}

const MOSS: &str = "[moss]\nblock = { is = \"stone\", mossy = false }\nbeside = \"water\"\n\
                    becomes = { is = \"stone\", mossy = true }";

#[test]
fn a_rule_holds_in_all_sizes_and_shapes() {
    let lines = "me.put (0.1, 0.1, 0.1), 'water'
me.put (0.6, 0.1, 0.1), 'stone', {shape: 'slab'}
me.put (-0.05, 0.1, 0.1), 'stone', {size: 4}
me.put (0.1, 0.1, 0.55), 'stone', {size: 8, variant: 3}
me.put (2.1, 0.1, 0.1), 'stone'";
    let mut app = empty(MOSS, lines);
    steps(&mut app, 10);
    clean(&mut app);
    let places = [
        ([0.6, 0.1, 0.1], 16, "slab"),
        ([-0.05, 0.1, 0.1], 4, "full"),
    ];
    for (at, size, shape) in places {
        assert_eq!(state(&app, at, "mossy"), Value::Flag(true), "{size}");
        assert_eq!(state(&app, at, "size"), Value::Int(size));
        assert_eq!(state(&app, at, "shape"), Value::Text(shape.into()));
    }
    let third = [0.1, 0.1, 0.55];
    assert_eq!(state(&app, third, "mossy"), Value::Flag(true));
    assert_eq!(state(&app, third, "variant"), Value::Int(3));
    assert_eq!(state(&app, [2.1, 0.1, 0.1], "mossy"), Value::Flag(false));
}

/// Only half of the base is gone, all of it at once, or less than half.
#[test]
fn a_wall_falls_when_half_of_what_is_below_is_gone() {
    let rules = std::fs::read_to_string(folder("masonry").join("rules/masonry.toml")).unwrap();
    let lines = "me.fill {box: (0.5, 0.5, 0.5), at: (0.25, 0, 0.25)}, 'stone'
me.fill {box: (0.5, 1, 0.5), at: (0.25, 0.5, 0.25)}, 'wall'";
    let dug = |high: f64, wide: f64, size: i64| {
        let mut app = empty(&rules, lines);
        steps(&mut app, 30);
        assert_eq!(count(&app, "wall"), 2, "it stands by itself");
        let with = [
            ("box", [wide, high, 0.5].into()),
            ("at", [wide / 2.0, 0.0, 0.25].into()),
            ("size", Value::Int(size)),
        ];
        send(&mut app, "dig", with);
        steps(&mut app, 60);
        clean(&mut app);
        let fallen = app.tree().get(root(&app), "fallen").and_then(Value::number);
        (count(&app, "wall"), fallen.unwrap())
    };
    assert_eq!(dug(0.5, 0.25, 8), (0, 2.0), "half");
    assert_eq!(dug(0.5, 0.5, 16), (0, 2.0), "all");
    assert_eq!(dug(0.25, 0.25, 8), (2, 0.0), "a quarter");
    // Thin pieces are left everywhere, but most is gone.
    assert_eq!(dug(0.375, 0.375, 4), (0, 2.0), "a hollow");
}

#[test]
fn rules_see_the_variant_that_is_shown() {
    let rule = |variant: u32| {
        let rules =
            format!("[a]\nblock = {{ is = \"stone\", variant = {variant} }}\nbecomes = \"empty\"");
        let lines = "me.fill {box: (4, 0.5, 4), at: (0, 0, 0)}, 'stone'";
        let before = empty("", lines);
        let mut app = empty(&rules, lines);
        steps(&mut app, 10);
        for x in 0..8 {
            for z in 0..8 {
                let at = [x as f64 / 2.0 - 1.9, 0.1, z as f64 / 2.0 - 1.9];
                let was = state(&before, at, "variant") == Value::Int(variant.into());
                assert_eq!(is(&app, at) == "empty", was, "{at:?}");
            }
        }
        64 - count(&app, "stone")
    };
    assert_eq!((1..=4).map(rule).sum::<usize>(), 64);
}

#[test]
fn a_part_of_a_hash_is_enough() {
    let mut app = masonry();
    let states = map([("mossy", Value::Flag(true)), ("variant", Value::Int(3))]);
    send(
        &mut app,
        "hash",
        [("block", "stone".into()), ("states", states)],
    );
    let hash = app.tree().get(root(&app), "hash").cloned().unwrap();
    // The start of the SHA-256 of `stone`, n = 6, full, the second state, variant 3.
    let hash = hash.text().unwrap();
    assert_eq!((hash.len(), &hash[8..]), (16, "60000103"));
    let rule = |part: &str| {
        let rules = format!("[a]\nblock = {{ hash = \"{part}\" }}\nbecomes = \"empty\"");
        let lines = "me.fill {box: (2, 0.5, 2), at: (0, 0, 0)}, 'stone', {mossy: true}
me.fill {box: (2, 0.5, 2), at: (4, 0, 0)}, 'stone'
me.put (8.1, 0.1, 0.1), 'plate'";
        let mut app = empty(&rules, lines);
        steps(&mut app, 10);
        (count(&app, "stone"), count(&app, "plate"))
    };
    assert_eq!(rule(&hash[..8]), (0, 1), "the kind");
    assert_eq!(
        rule(&format!("{}??0001", &hash[..8])),
        (16, 1),
        "the kind and its state"
    );
    assert_eq!(rule("????????6"), (0, 0), "the size of anything");
}

#[test]
fn pieces_are_changed_as_pieces() {
    let mut app = empty("", "me.put (0.1, 0.1, 0.1), 'stone'");
    let small = |x: f64| [x, 0.1, 0.1];
    let bounds = [
        ("box", [0.125, 0.125, 0.125].into()),
        ("at", [0.4375, 0.0, 0.0625].into()),
        ("size", Value::Int(4)),
    ];
    send(&mut app, "dig", bounds);
    assert_eq!(state(&app, small(0.3), "size"), Value::Int(4));
    let states = map([("mossy", Value::Flag(true))]);
    let put = [
        ("at", small(0.3).into()),
        ("block", "stone".into()),
        ("states", states.clone()),
    ];
    send(&mut app, "put", put);
    assert_eq!(
        state(&app, small(0.3), "size"),
        Value::Int(4),
        "it stays as large as it was"
    );
    assert_eq!(state(&app, small(0.3), "mossy"), Value::Flag(true));
    assert_eq!(state(&app, small(0.1), "mossy"), Value::Flag(false));
    let before = count(&app, "stone");
    let paint = [
        ("box", [0.5, 0.5, 0.5].into()),
        ("at", [0.25, 0.0, 0.25].into()),
        ("block", "stone".into()),
        ("states", states),
    ];
    send(&mut app, "paint", paint);
    clean(&mut app);
    assert_eq!(count(&app, "stone"), before);
    for at in [small(0.1), small(0.3), [0.4, 0.4, 0.4]] {
        assert_eq!(state(&app, at, "mossy"), Value::Flag(true));
    }
}

#[test]
fn what_has_no_parts_goes_whole() {
    let mut app = empty(
        "",
        "me.put (0.1, 0.1, 0.1), 'plate'\nme.put (1.1, 0.1, 0.1), 'wall'",
    );
    for x in [0.1, 1.1] {
        let put = [
            ("at", [x, 0.1, 0.1].into()),
            ("block", "brick".into()),
            ("states", map([("size", Value::Int(2))])),
        ];
        send(&mut app, "put", put);
        assert_eq!(state(&app, [x, 0.1, 0.1], "size"), Value::Int(2));
    }
    clean(&mut app);
    assert_eq!(is(&app, [0.3, 0.3, 0.3]), "empty");
    assert_ne!(is(&app, [1.3, 0.3, 0.3]), "empty");
}

#[test]
fn things_lie_on_what_is_there_of_a_block() {
    let lines = "me.put (0.1, 0.1, 0.1), 'stone', {shape: 'slab'}
me.put (2.1, 0.1, 0.1), 'window'";
    let mut app = empty("", lines);
    for (x, floor) in [(0.25, 0.25), (2.25, 0.25)] {
        send(&mut app, "ball", [("at", [x, 1.0, 0.25].into())]);
        steps(&mut app, 180);
        let ball = *app.tree().down(root(&app)).last().unwrap();
        let high = app.place(ball).at[1];
        assert!((high - floor - 0.125).abs() < 0.02, "{high} over {floor}");
    }
}

#[test]
fn sides_that_nobody_sees_are_not_drawn() {
    let app = empty("", "me.put (0.1, 0.1, 0.1), 'wall', {variant: 1}");
    // Eight bricks have 24 sides that look out of the wall.
    assert_eq!(app.things(0.0, 0.0).len(), 24);
    let app = empty(
        "",
        "me.put (0.1, 0.1, 0.1), 'stone'\nme.put (0.6, 0.1, 0.1), 'wall'",
    );
    assert_eq!(app.things(0.0, 0.0).len(), 5 + 20);
    let app = empty(
        "",
        "me.put (0.1, 0.1, 0.1), 'stone'\nme.put (0.6, 0.1, 0.1), 'window'",
    );
    // One sees the side of the stone over the lower half of the window.
    assert_eq!(app.things(0.0, 0.0).len(), 6 + 4 + 4 + 4 + 2);
}

#[test]
fn faults_have_file_and_line() {
    let blocks = |text: &str| faults(&[("data/blocks.toml", text), ("rules/masonry.toml", "")]);
    let stone = "[stone]\nsize = [4, 8]\nmaterial = \"stone\"\n";
    for (text, expected) in [
        (
            "size = 16\nparts = [\"stone\"]",
            "`parts` is a list of eight",
        ),
        (
            "size = 16\nparts = [\"gold\", \"stone\", \"stone\", \"stone\", \"stone\", \"stone\", \"stone\", \"stone\"]",
            "6: a: `parts`: there is no block `gold`",
        ),
        (
            "size = 32\nparts = [\"stone\", \"stone\", \"stone\", \"stone\", \"stone\", \"stone\", \"stone\", \"stone\"]",
            "`stone` doesn't come in 16 voxels, half of this",
        ),
        (
            "size = 16\nmaterial = \"stone\"\nshapes = [\"full\", \"slab\"]",
            "`shapes` need `parts`, or the next smaller size too",
        ),
        (
            "size = [16, 8]\nmaterial = \"stone\"\nshapes = [\"slab\"]",
            "with full as the first",
        ),
        (
            "size = 16\nmaterial = \"stone\"\nvariants = 0",
            "`variants` is a whole number from 1 to 64",
        ),
        ("size = [16, 16]\nmaterial = \"stone\"", "or a list of them"),
        (
            "size = [1, 2, 4, 8, 16]\nmaterial = \"stone\"\nvariants = 64\nstate.b = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]\nstate.c = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]\nstate.d = [0, 1, 2]",
            "variant counted: `a` takes 97500, `stone` takes 2",
        ),
        (
            "size = 16\nmaterial = \"stone\"\ndetail = \"lace\"",
            "there is no detail `lace`",
        ),
        (
            "size = [16, 8]\nmaterial = \"stone\"\nstate.size = [1, 2]",
            "`size` can't be a state too",
        ),
    ] {
        let found = blocks(&format!("{stone}[a]\n{text}"));
        assert!(found.contains(expected), "{text}\n{found}");
        assert!(found.contains("data/blocks.toml:"), "{found}");
    }
    let rule = |text: &str| faults(&[("rules/masonry.toml", &format!("[a]\n{text}"))]);
    for (text, expected) in [
        (
            "block = \"empty\"\nbecomes = \"stone\"",
            "needs `size`, as `stone` comes in several",
        ),
        (
            "block = \"wall\"\nbelow = { within = \"empty\", least = 9 }\nbecomes = \"empty\"",
            "from 0 to 8, in eighths",
        ),
        (
            "block = \"wall\"\naround = { within = \"empty\" }\nbecomes = \"empty\"",
            "name a side",
        ),
        (
            "block = { is = \"stone\", size = 3 }\nbecomes = \"empty\"",
            "`size` of `stone` can't be that",
        ),
        (
            "block = { hash = \"xyz\" }\nbecomes = \"empty\"",
            "as its first digits",
        ),
        ("block = \"stone\"\nbecomes = \"plate\"", "of its own size"),
    ] {
        let found = rule(text);
        assert!(found.contains(expected), "{text}\n{found}");
    }
    let detail = |text: &str| faults(&[("data/details.toml", text)]);
    for (text, expected) in [
        ("[tufts]\nfirst = \"a\"", "`first` names the kind"),
        (
            "[tufts]\nfirst = \"a\"\na = { becomes = { b = 1 } }",
            "3: tufts: a: there is no kind `b`",
        ),
        (
            "[tufts]\nfirst = \"a\"\na = { becomes = { a = 0 } }",
            "not all 0",
        ),
        (
            "[tufts]\nfirst = \"a\"\na = { deep = 9 }",
            "from 0 to 4 units",
        ),
        (
            "[tufts]\nfirst = \"a\"\na = { until = 3, then = \"a\" }",
            "a power of two",
        ),
    ] {
        let found = detail(text);
        assert!(found.contains(expected), "{text}\n{found}");
    }
    let found = detail("");
    assert!(
        found.contains("moss: there is no detail `tufts`"),
        "{found}"
    );
}

#[test]
fn a_size_below_the_cells_is_refused() {
    let node = std::fs::read_to_string(folder("masonry").join("nodes/app.toml")).unwrap();
    let node = node.replace("size = 0.03125", "size = 0.25");
    let mut app = with(&[("nodes/app.toml", &node)]).unwrap();
    app.step();
    clean(&mut app);
    send(&mut app, "hole", [("at", WALL.into())]);
    let log = app.take_log().join("\n");
    assert!(log.contains("`size` is smaller than the cells of"), "{log}");
}

/// Though a whole floor is one cell.
#[test]
fn blocks_beside_each_other_look_different() {
    for id in ["stone", "plate"] {
        let app = empty(
            "",
            &format!("me.fill {{box: (4, 4, 4), at: (0, 0, 0)}}, '{id}'"),
        );
        let looks: std::collections::BTreeSet<usize> = app
            .things(0.0, 0.0)
            .iter()
            .map(|t| std::rc::Rc::as_ptr(&t.made).addr())
            .collect();
        assert_eq!(looks.len(), 4, "{id}");
    }
}

/// Sides are found again only near what has changed, and must be as if all were.
#[test]
fn what_is_seen_after_changes_is_what_is_there() {
    let lines = "me.fill {box: (24, 3, 24), at: (0, -3, 0)}, 'stone'
me.fill {box: (12, 2, 0.5), at: (0, 0, 0.25)}, 'wall'
me.fill {box: (3, 0.5, 0.5), at: (0, 1, 0.25)}, 'window'";
    let sides = |app: &App| {
        let one = |t: &lohko_app::Thing| {
            let at = t.pose.to_cols_array().map(|v| (v * 1024.0).round() as i64);
            let first = t.made.model.pieces[t.piece].vertices.len();
            (at, t.piece, first)
        };
        let mut all: Vec<_> = app.things(0.0, 0.0).iter().map(one).collect();
        all.sort_unstable();
        all
    };
    let mut app = empty(MOSS, lines);
    let mut roll = 7u32;
    let mut dice = |most: u32| {
        roll = roll.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from((roll >> 16) % (most * 8)) / 8.0
    };
    let before = sides(&app);
    for round in 0..40 {
        let at = [dice(20) - 10.0, dice(4) - 3.0, dice(6) - 3.0];
        match round % 5 {
            0 | 1 => send(&mut app, "hole", [("at", at.into())]),
            2 => {
                let wide = [dice(8) + 0.5, 0.5, dice(8) + 0.5];
                let with = [
                    ("box", wide.into()),
                    ("at", at.into()),
                    ("size", Value::Int(16)),
                ];
                send(&mut app, "dig", with);
            }
            3 => {
                let block = ["water", "stone", "brick", "window"][round / 5 % 4];
                let states = Value::Map(Default::default());
                let with = [
                    ("at", at.into()),
                    ("block", block.into()),
                    ("states", states),
                ];
                send(&mut app, "put", with);
            }
            // It is refused, so all of it is undone.
            _ => {
                send(&mut app, "both", [("at", at.into())]);
                app.take_log();
            }
        }
        clean(&mut app);
        let seen = sides(&app);
        let fresh = App::open(app.package().clone(), &app.save()).unwrap();
        assert!(seen == sides(&fresh), "round {round}");
    }
    assert_ne!(before, sides(&app));
}

/// `cargo test --release -p lohko-app --test all masonry:: -- --ignored --nocapture`
#[test]
#[ignore = "it measures"]
fn how_much_it_takes() {
    let ms = |from: std::time::Instant| from.elapsed().as_secs_f64() * 1000.0;
    for wide in [16, 32, 64] {
        let lines = format!(
            "me.set 'script.limit', 1000000
me.fill {{box: ({wide}, 0.5, {wide}), at: (0, 0, 0)}}, 'stone'
me.fill {{box: ({wide}, 4, 0.5), at: (0, 0.5, 0.25)}}, 'wall'"
        );
        let from = std::time::Instant::now();
        let mut app = empty("", &lines);
        let opened = ms(from);
        let from = std::time::Instant::now();
        let seen = app.things(0.0, 0.0).len();
        let first = ms(from);
        let from = std::time::Instant::now();
        app.things(0.0, 0.0);
        let again = ms(from);
        let from = std::time::Instant::now();
        send(&mut app, "hole", [("at", [0.25, 1.75, 0.25].into())]);
        let dug = ms(from);
        let from = std::time::Instant::now();
        app.things(0.0, 0.0);
        println!(
            "{wide} m: opened in {opened:.1} ms, {seen} sides first in {first:.1} ms and then in \
             {again:.2}, a hole in {dug:.2} ms and seen in {:.1}, {} bytes saved",
            ms(from),
            app.save().len()
        );
    }
}
