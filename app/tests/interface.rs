//! What the core promises beside its larger parts: each call has its opposite, and properties that
//! follow others find them.

use lohko_app::{App, Files, Id, Package, Value};

const MANIFEST: &str =
    "api = 1\nid = \"a\"\nname = \"A\"\nversion = \"1\"\npeople = [1, 4]\nshared = true\n";
const MATERIALS: &str = "[stone]\ncolour = \"#808080\"\n[wood]\ncolour = \"#805020\"\n";

fn load(files: &[(&str, &str)]) -> Result<Package, Vec<lohko_app::Fault>> {
    let first = [("app.toml", MANIFEST), ("data/materials.toml", MATERIALS)];
    let all = first.iter().chain(files);
    let texts = all.map(|(path, text)| (path.to_string(), text.to_string()));
    Package::load(Files::from_texts("a", texts).unwrap(), vec![])
}

fn app(node: &str, script: &str, more: &[(&str, &str)]) -> App {
    let node = format!("{node}\n[script]\nfile = \"scripts/app.koto\"\n");
    let own = [
        ("nodes/app.toml", node.as_str()),
        ("scripts/app.koto", script),
    ];
    let files: Vec<_> = own.into_iter().chain(more.iter().copied()).collect();
    App::start(load(&files).unwrap(), 7).unwrap()
}

fn root(app: &App) -> Id {
    app.tree().root().unwrap()
}

fn get(app: &App, name: &str, property: &str) -> Value {
    let tree = app.tree();
    let id = match name {
        "" => tree.root().unwrap(),
        _ => tree.find(tree.root().unwrap(), name).unwrap(),
    };
    tree.get(id, property).cloned().unwrap_or(Value::Null)
}

fn send(app: &mut App, what: &str) {
    let id = root(app);
    app.post(id, what, []);
    app.step();
}

fn log(app: &mut App) -> String {
    app.take_log().join("\n")
}

fn near(value: Value, to: [f64; 3]) {
    let found = value
        .three()
        .unwrap_or_else(|| panic!("{value:?} is no place"));
    let fits = found.iter().zip(to).all(|(a, b)| (a - b).abs() < 1e-9);
    assert!(fits, "{found:?}, not {to:?}");
}

const SHIPS: &str = "
[child.one.properties]
charge = 5
[child.one.child.crew.properties]
note = 'busy'
[child.two.properties]
charge = 8
[child.bar]
bar.part = 0
[child.bar.bind]
'bar.part' = 'ship.charge / 10'
[child.label]
text.text = ''
[child.label.bind]
'text.text' = 'crew.note'
";
const SHIPS_SCRIPT: &str = "
export on_start = |me, msg|
  me.find('bar').set 'ship', me.find 'one'
  me.find('label').set 'crew', me.find 'crew'
export on_other = |me, msg| me.find('bar').set 'ship', me.find 'two'
export on_spend = |me, msg| me.find('two').set 'charge', 3
export on_own = |me, msg| me.find('bar').set 'ship.charge', 1
export on_clobber = |me, msg| me.find('bar').set 'bar.part', 0.9
export on_lose = |me, msg| me.find('one').remove()
export on_move = |me, msg| me.find('crew').move_to me.find('two')
";

#[test]
fn what_follows_finds_a_node_that_a_property_holds() {
    let mut app = app(SHIPS, SHIPS_SCRIPT, &[]);
    app.step();
    assert_eq!(get(&app, "bar", "bar.part"), Value::Float(0.5));
    assert_eq!(get(&app, "label", "text.text"), "busy".into());
    send(&mut app, "other");
    assert_eq!(get(&app, "bar", "bar.part"), Value::Float(0.8));
    send(&mut app, "spend");
    assert_eq!(get(&app, "bar", "bar.part"), Value::Float(0.3));
    // What a script puts there does not stay.
    send(&mut app, "clobber");
    assert_eq!(get(&app, "bar", "bar.part"), Value::Float(0.3));
    // A property that has the whole name comes first.
    send(&mut app, "own");
    assert_eq!(get(&app, "bar", "bar.part"), Value::Float(0.1));
    send(&mut app, "lose");
    assert_eq!(get(&app, "label", "text.text"), "".into());
}

#[test]
fn what_follows_reads_from_the_nodes_above() {
    let node = "
[child.one.properties]
charge = 5
[child.one.child.deck.child.crew.bind]
x = 'charge'
[child.two.properties]
charge = 8
[child.far.bind]
y = 'who.charge'
";
    let script = "
export on_start = |me, msg| me.find('far').set 'who', me.find 'crew'
export on_spend = |me, msg| me.find('one').set 'charge', 3
export on_fill = |me, msg| me.find('two').set 'charge', 9
export on_nearer = |me, msg| me.find('deck').set 'charge', 1
export on_lose = |me, msg| me.find('deck').set 'charge', null
export on_move = |me, msg| me.find('deck').move_to me.find('two')
";
    let mut app = app(node, script, &[]);
    app.step();
    // The deck may lose its charge to that above it, and take all along when it moves.
    let steps = [
        ("", 5.0),
        ("spend", 3.0),
        ("nearer", 1.0),
        ("lose", 3.0),
        ("fill", 3.0),
        ("move", 9.0),
        ("spend", 9.0),
    ];
    for (what, charge) in steps {
        send(&mut app, what);
        assert_eq!(get(&app, "crew", "x"), Value::Float(charge), "{what}");
        assert_eq!(get(&app, "far", "y"), Value::Float(charge), "{what}");
    }
}

#[test]
fn what_follows_goes_on_after_a_save() {
    let mut first = app(SHIPS, SHIPS_SCRIPT, &[]);
    send(&mut first, "other");
    let node = format!("{SHIPS}\n[script]\nfile = \"scripts/app.koto\"\n");
    let files = [
        ("nodes/app.toml", node.as_str()),
        ("scripts/app.koto", SHIPS_SCRIPT),
    ];
    let mut second = App::open(load(&files).unwrap(), &first.save()).unwrap();
    for app in [&mut first, &mut second] {
        send(app, "spend");
        assert_eq!(get(app, "bar", "bar.part"), Value::Float(0.3));
    }
    assert_eq!(first.save(), second.save());
}

#[test]
fn a_long_chain_follows_in_one_step() {
    let mut node = "[properties]\na = 0\n".to_string();
    let mut path = "child.n0".to_string();
    for i in 0..20 {
        let from = if i == 0 {
            "a".into()
        } else {
            format!("b{}", i - 1)
        };
        node += &format!("[{path}.properties]\nb{i} = 0\n[{path}.bind]\nb{i} = '{from} + 1'\n");
        path += &format!(".child.n{}", i + 1);
    }
    let mut app = app(&node, "export on_go = |me, msg| me.set 'a', 5\n", &[]);
    app.step();
    assert_eq!(get(&app, "n19", "b19"), Value::Float(20.0));
    send(&mut app, "go");
    assert_eq!(get(&app, "n19", "b19"), Value::Float(25.0));
}

#[test]
fn places_go_into_a_node_and_out_of_it() {
    let node = "
[child.arm]
node.place = [10, 0, 0]
node.turn = [0, 90, 0]
node.scale = 2
[child.arm.child.hand]
node.turn = [0, 45, 0]
";
    let script = "
export on_go = |me, msg|
  arm = me.find 'arm'
  me.set 'out', arm.to_world (1, 2, -3)
  me.set 'back', arm.from_world arm.to_world (1, 2, -3)
  me.set 'way', arm.to_world (0, 0, -1), {way: true}
  me.set 'way_back', arm.from_world (-1, 0, 0), {way: true}
  me.set 'turn', me.find('hand').turn()
";
    let mut app = app(node, script, &[]);
    send(&mut app, "go");
    // To the left of the world is ahead of the arm.
    near(get(&app, "", "out"), [4.0, 4.0, -2.0]);
    near(get(&app, "", "back"), [1.0, 2.0, -3.0]);
    near(get(&app, "", "way"), [-1.0, 0.0, 0.0]);
    near(get(&app, "", "way_back"), [0.0, 0.0, -1.0]);
    near(get(&app, "", "turn"), [0.0, 135.0, 0.0]);
    assert_eq!(log(&mut app), "");
}

#[test]
fn a_watch_and_a_timer_can_be_taken_back() {
    let script = "
export on_start = |me, msg|
  me.watch 'x'
  me.after 0.05, 'ring', {of: 'first'}
export on_changed = |me, msg| me.add 'seen', 1
export on_ring = |me, msg| me.set 'rang', msg.of
export on_x = |me, msg| me.add 'x', 1
export on_quiet = |me, msg| me.unwatch 'x'
export on_again = |me, msg|
  me.cancel 'ring'
  me.after 0.1, 'ring', {of: 'second'}
export on_refused_cancel = |me, msg|
  me.cancel 'ring'
  me.unwatch 'x'
  refuse 'no'
";
    let mut app = app("[properties]\nx = 0\nseen = 0\nrang = ''", script, &[]);
    send(&mut app, "x");
    assert_eq!(get(&app, "", "seen"), 1.into());
    send(&mut app, "again");
    send(&mut app, "refused_cancel");
    for _ in 0..3 {
        app.step();
    }
    // The first would have come by now.
    assert_eq!(get(&app, "", "rang"), "".into());
    for _ in 0..4 {
        app.step();
    }
    assert_eq!(get(&app, "", "rang"), "second".into());
    send(&mut app, "x");
    assert_eq!(get(&app, "", "seen"), 2.into());
    send(&mut app, "quiet");
    send(&mut app, "x");
    assert_eq!(get(&app, "", "seen"), 2.into());
}

#[test]
fn those_who_are_here_are_listed() {
    let script = "
export on_go = |me, msg|
  me.set 'all', people.here().each(|p| '{p.person}:{p.host}:{p.away}').to_tuple()
";
    let mut app = app("", script, &[]);
    app.join(1);
    app.join(3);
    send(&mut app, "go");
    let texts = |all: &[&str]| Value::List(all.iter().map(|t| (*t).into()).collect());
    assert_eq!(
        get(&app, "", "all"),
        texts(&["1:true:false", "3:true:false"])
    );
    app.leave(1);
    app.nobody_here();
    send(&mut app, "go");
    assert_eq!(get(&app, "", "all"), texts(&["3:true:true"]));
}

/// 32 voxels wide, 16 high and 16 deep, with a post that is a part of its own.
const HOUSE: &str = "
export make = |m|
  m.box (16, 0, 8), (32, 16, 16), 'stone'
  m.part 'post', (4, 16, 8), ||
    m.box (4, 16, 8), (8, 16, 8), 'wood'
";

fn building(size: f64, script: &str) -> App {
    let node = format!("[cells]\nsize = {size}\n");
    app(&node, script, &[("models/house.koto", HOUSE)])
}

#[test]
fn a_model_is_written_as_cells() {
    let script = "
export on_go = |me, msg|
  me.set 'count', me.paste 'house', (0, 0, 0)
  # The front of a model is ahead, and its right is to the left of the world.
  me.set 'stone', me.cell (-0.9, 0.1, -0.1)
  me.set 'wood', me.cell (-0.1, 0.9, -0.25)
  me.set 'none', me.cell (0.1, 0.1, -0.1)
export on_turned = |me, msg|
  me.paste 'house', (10, 0, 0), {turn: 90}
  # What was ahead is to the left.
  me.set 'stone', me.cell (9.9, 0.1, 0.9)
  me.set 'none', me.cell (9.9, 0.1, -0.1)
export on_odd = |me, msg| me.paste 'house', (0, 0, 0), {turn: 30}
export on_unknown = |me, msg| me.paste 'tower', (0, 0, 0)
export on_far = |me, msg| me.paste 'house', (1e9, 0, 0)
";
    let mut app = building(0.03125, script);
    send(&mut app, "go");
    assert_eq!(log(&mut app), "");
    assert_eq!(get(&app, "", "count"), (32 * 16 * 16 + 8 * 16 * 8).into());
    assert_eq!(get(&app, "", "stone"), "stone".into());
    assert_eq!(get(&app, "", "wood"), "wood".into());
    assert_eq!(get(&app, "", "none"), Value::Null);
    send(&mut app, "turned");
    assert_eq!(get(&app, "", "stone"), "stone".into());
    assert_eq!(get(&app, "", "none"), Value::Null);
    for (what, why) in [
        ("odd", "`turn` is"),
        ("unknown", "is not there"),
        ("far", "32 km"),
    ] {
        send(&mut app, what);
        let log = log(&mut app);
        assert!(log.contains(why), "{what}: {log}");
    }
}

#[test]
fn a_model_is_written_in_the_cells_that_a_node_has() {
    let script = "
export on_go = |me, msg|
  me.set 'count', me.paste 'house', (0, 0, 0)
  me.set 'wood', me.cell (-0.1, 0.9, -0.25)
";
    let mut app = building(0.25, script);
    send(&mut app, "go");
    assert_eq!(log(&mut app), "");
    // The post is one cell wide, two high and half of two deep.
    assert_eq!(get(&app, "", "count"), (4 * 2 * 2 + 4).into());
    assert_eq!(get(&app, "", "wood"), "wood".into());
}

#[test]
fn what_the_core_does_not_have_is_a_fault() {
    let odd = "[reach]\nto = 'x'\n[cells]\nsize = 0.5\nsmoothing = 1\n[camera]\nvoxels = -1\n";
    let faults = load(&[("nodes/app.toml", odd)]).err().unwrap();
    let all: Vec<String> = faults.iter().map(|f| f.to_string()).collect();
    let all = all.join("\n");
    for why in [
        "no component `reach`",
        "no property `cells.smoothing`",
        "`camera.voxels` is a number",
    ] {
        assert!(all.contains(why), "{why}: {all}");
    }
}

#[test]
fn a_save_knows_when_models_have_changed() {
    let node = "[model]\nname = 'house'\n[script]\nfile = 'scripts/app.koto'\n";
    let script = "export on_upgrade = |me, msg| me.set 'upgraded', true\n";
    let files = |house: &str| {
        let own = [("nodes/app.toml", node), ("scripts/app.koto", script)];
        load(&[&own[..], &[("models/house.koto", house)]].concat()).unwrap()
    };
    let first = App::start(files(HOUSE), 7).unwrap();
    let mut same = App::open(files(HOUSE), &first.save()).unwrap();
    assert_eq!(log(&mut same), "");
    // The part has another name now, so its node is another one.
    let mut other = App::open(files(&HOUSE.replace("post", "pole")), &first.save()).unwrap();
    assert!(log(&mut other).contains("have changed since the save"));
    other.step();
    let find = |name| other.tree().find(root(&other), name);
    assert!(find("pole").is_some() && find("post").is_none());
    // That is for another version.
    assert_eq!(get(&other, "", "upgraded"), Value::Null);
}

#[test]
fn a_material_has_no_other_keys() {
    let odd = "[stone]\ncolour = \"#808080\"\nhardnes = 3\n";
    let faults = load(&[("nodes/app.toml", "[node]\n"), ("data/materials.toml", odd)]);
    let all = format!("{:?}", faults.err().unwrap());
    assert!(all.contains("a material has no `hardnes`"), "{all}");
}

/// How long steps take in which nothing changes that 2,000 bars follow, and in which all of it does.
#[test]
#[ignore = "only measures"]
fn time_of_what_follows() {
    let node = "[child.ship.properties]\ncharge = 5\n";
    let bar = "[properties]\ncharge = 1\n[bar]\npart = 0\n[bind]\n'bar.part' = 'charge / (capacity + 1)'\n";
    let script = "
export on_start = |me, msg|
  for i in 0..2000
    me.make 'bar'
export on_all = |me, msg|
  for bar in me.down()
    if (bar.get 'bar.part') != null
      bar.set 'charge', msg.to
";
    let mut app = app(node, script, &[("nodes/bar.toml", bar)]);
    app.step();
    let time = |app: &mut App| {
        let start = std::time::Instant::now();
        (0..100).for_each(|_| _ = app.step());
        start.elapsed().as_secs_f64() * 10.0
    };
    println!("still: {:.4} ms a step", time(&mut app));
    let id = root(&app);
    let start = std::time::Instant::now();
    for to in 0..100 {
        app.post(id, "all", [("to".to_owned(), Value::Int(to))]);
        app.step();
    }
    println!(
        "all change: {:.3} ms a step",
        start.elapsed().as_secs_f64() * 10.0
    );
}

#[test]
fn lists_leave_their_nodes_alone_after_a_save() {
    let node = "[properties]\nthings = []\n[child.all.list]\nof = 'things'\nkind = 'thing'\n";
    let script = "
export on_start = |me, msg| me.set 'things', [{count: 1}, {count: 1}]
export on_more = |me, msg| me.find('all').down().first().add 'count', 1
export on_drop = |me, msg| me.find('all').down().last().remove()
";
    let node = format!("{node}[script]\nfile = 'scripts/app.koto'\n");
    let files = [
        ("nodes/app.toml", node.as_str()),
        ("scripts/app.koto", script),
        ("nodes/thing.toml", "[text]\ntext = 'x'\n"),
    ];
    let mut first = App::start(load(&files).unwrap(), 7).unwrap();
    first.step();
    send(&mut first, "more");
    send(&mut first, "drop");
    let mut second = App::open(load(&files).unwrap(), &first.save()).unwrap();
    first.step();
    second.step();
    let tree = first.tree();
    let all = tree.down(tree.find(tree.root().unwrap(), "all").unwrap());
    assert_eq!(all.len(), 1);
    assert_eq!(tree.get(all[0], "count"), Some(&Value::Int(2)));
    assert_eq!(first.save(), second.save());
}

#[test]
fn a_list_follows_both_the_node_and_the_items_it_reads() {
    let mut app = app(
        "[child.one.properties]\nrows = [1]\n[child.two.properties]\nrows = [2,3]\n[child.all.list]\nof = 'source.rows'\nkind = 'thing'",
        "
export on_start = |me, msg| me.set 'source', me.find('one')
export on_switch = |me, msg| me.set 'source', me.find('two')
export on_more = |me, msg| me.find('two').set 'rows', (4, 5, 6)
export on_hide = |me, msg| me.set 'source.rows', ()
",
        &[("nodes/thing.toml", "[text]\ntext = 'x'\n")],
    );
    let all = app.tree().find(root(&app), "all").unwrap();
    for (message, count) in [("switch", 2), ("more", 3), ("hide", 0)] {
        app.step();
        app.step();
        send(&mut app, message);
        assert_eq!(log(&mut app), "");
        assert_eq!(app.tree().down(all).len(), count);
    }
}
