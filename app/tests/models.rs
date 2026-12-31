//! What the specification promises of models: files that draw, parts as nodes, clips and aiming.

use lohko_app::{App, Fault, Files, Id, Package, Value, open_folder};

use crate::helpers::{changed, folder};

fn turret() -> App {
    let mut app = App::start(open_folder(&folder("turret")).unwrap(), 1).unwrap();
    app.step();
    app
}

/// The turret's app with other files.
fn with(changes: &[(&str, &str)]) -> Result<App, Vec<Fault>> {
    let files = changed("turret", changes);
    App::start(Package::load(files, vec![])?, 1)
}

fn faults(changes: &[(&str, &str)]) -> Vec<String> {
    let faults = with(changes).err().unwrap_or_default();
    faults.iter().map(Fault::to_string).collect()
}

fn model(name: &str, lines: &str) -> Vec<String> {
    let path = format!("models/{name}.koto");
    faults(&[(&path, &format!("export make = |m|\n{lines}"))])
}

fn id(app: &App, name: &str) -> Id {
    let tree = app.tree();
    tree.find(tree.root().unwrap(), name)
        .unwrap_or_else(|| panic!("no {name}"))
}

/// The part called turret is below the node called turret.
fn part(app: &App, name: &str) -> Id {
    let turret = id(app, "turret");
    app.tree().find(turret, name).unwrap()
}

fn get(app: &App, id: Id, name: &str) -> Value {
    app.tree().get(id, name).cloned().unwrap_or(Value::Null)
}

fn order(app: &mut App, what: &str) {
    let to = id(app, "turret");
    app.post(to, what, []);
    app.step();
}

/// Where a node is in the world.
fn at(app: &App, id: Id) -> [f64; 3] {
    app.place(id).at
}

fn near(a: [f64; 3], b: [f64; 3]) {
    let far = a.iter().zip(b).map(|(a, b)| (a - b).abs());
    assert!(far.fold(0.0, f64::max) < 1e-9, "{a:?} is not {b:?}");
}

/// FNV-1a over all corners.
fn sum(app: &App, node: &str) -> (usize, u64) {
    let node = id(app, node);
    let kind = app.tree().kind(node).to_owned();
    let things = app.things(0.0, 0.0);
    let made = things.iter().find(|t| t.of == node);
    let made = &made.unwrap_or_else(|| panic!("{kind} is not seen")).made;
    let corners = made.model.pieces.iter().flat_map(|p| &p.vertices);
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut count = 0;
    for v in corners {
        count += 1;
        let position = v.position.iter().flat_map(|p| p.to_le_bytes());
        let rest = v.normal[..3].iter().map(|n| *n as u8);
        for byte in position.chain(rest).chain(v.color[..3].iter().copied()) {
            hash = (hash ^ byte as u64).wrapping_mul(0x100_0000_01b3);
        }
    }
    (count, hash)
}

#[test]
fn model_files_draw_what_was_drawn_in_rust() {
    // Of the approved visual style's own maker, at the same materials.
    for (name, accent, material, expected) in ORIGINALS {
        let node = format!(
            "[child.it.model]\nname = \"{name}\"\naccent = \"{accent}\"\nmaterial = \"{material}\""
        );
        let app = with(&[("nodes/app.toml", &node)]).unwrap();
        assert_eq!(sum(&app, "it"), expected, "{name} of {material}");
    }
}

const ORIGINALS: [(&str, &str, &str, (usize, u64)); 3] = [
    ("battery", "power", "copper", (12330, 0x0ae6_4d84_94ee_6564)),
    (
        "battery",
        "power",
        "lithium",
        (12330, 0x7a90_7922_fd5c_9ca0),
    ),
    (
        "propeller",
        "movement",
        "bronze",
        (12852, 0x1de9_0949_5ab6_7edf),
    ),
];

#[test]
fn parts_and_sockets_are_nodes_where_the_model_has_them() {
    let app = turret();
    let muzzle = part(&app, "muzzle");
    // 22 voxels up and 36 to the front, which is -Z.
    near(at(&app, muzzle), [0.0, 22.0 / 32.0, -36.0 / 32.0]);
    assert_eq!(app.tree().up(muzzle), Some(part(&app, "barrel")));
    assert_eq!(get(&app, muzzle, "node.place"), Value::Null, "0 is as made");
    let spark = app.tree().find(muzzle, "spark").unwrap();
    assert_eq!(get(&app, spark, "node.shown"), false.into());
    near(at(&app, spark), at(&app, muzzle));
}

#[test]
fn a_script_aims_as_fast_as_it_says() {
    let mut app = turret();
    let (head, barrel) = (part(&app, "turret"), part(&app, "barrel"));
    order(&mut app, "aim");
    assert_eq!(get(&app, head, "node.turn").three().unwrap()[1], -3.0);
    for _ in 0..60 {
        app.step();
    }
    assert!(!app.awake(), "it has arrived: {:?}", app.take_log());
    let target = at(&app, id(&app, "target"));
    let (from, ahead) = (app.place(barrel).at, app.place(barrel).ahead());
    let far: Vec<f64> = target.iter().zip(from).map(|(a, b)| a - b).collect();
    let long = far.iter().map(|n| n * n).sum::<f64>().sqrt();
    near(ahead, [far[0] / long, far[1] / long, far[2] / long]);
    let (turned, lifted) = (get(&app, head, "node.turn"), get(&app, barrel, "node.turn"));
    assert_eq!(turned.three().unwrap()[0], 0.0, "only around y");
    assert_eq!(lifted.three().unwrap()[1], 0.0, "only up and down");
}

#[test]
fn a_clip_moves_a_part_along_itself_and_ends() {
    let mut app = turret();
    let muzzle = part(&app, "muzzle");
    order(&mut app, "aim");
    for _ in 0..60 {
        app.step();
    }
    let (before, ahead) = (at(&app, muzzle), app.place(muzzle).ahead());
    let back = |app: &App| {
        let now = at(app, muzzle);
        let far: [f64; 3] = std::array::from_fn(|i| before[i] - now[i]);
        near(
            far,
            ahead.map(|n| n * (0..3).map(|i| far[i] * ahead[i]).sum::<f64>()),
        );
        far.iter().map(|n| n * n).sum::<f64>().sqrt() * 32.0
    };
    order(&mut app, "fire");
    assert!(back(&app) < 1e-9, "it begins");
    for _ in 0..3 {
        app.step();
    }
    assert!((back(&app) - 6.0).abs() < 1e-6, "6 voxels after 0.05 s");
    assert!(app.awake());
    for _ in 0..14 {
        app.step();
    }
    assert_eq!(get(&app, id(&app, "turret"), "ended"), Value::Null);
    app.step();
    assert_eq!(get(&app, id(&app, "turret"), "ended"), "recoil".into());
    near(at(&app, muzzle), before);
    assert!(!app.awake(), "nothing more to do");
    assert_eq!(app.take_log(), [""; 0]);
}

#[test]
fn a_save_within_a_clip_goes_on_the_same() {
    let mut app = turret();
    order(&mut app, "aim");
    order(&mut app, "fire");
    app.step();
    let mut other = App::open(open_folder(&folder("turret")).unwrap(), &app.save()).unwrap();
    for _ in 0..40 {
        assert_eq!(app.save(), other.save());
        let muzzle = part(&app, "muzzle");
        assert_eq!(at(&app, muzzle), at(&other, muzzle));
        app.step();
        other.step();
    }
}

const DOOR: &str = "
export make = |m|
  m.part 'leaf', (-8, 0, 0), ||
    m.box (0, 0, 0), (16, 32, 2), m.material
export clips =
  open:
    seconds: 1
    leaf:
      turn: [[0, (0, 0, 0)], [1, (0, 90, 0)]]
  shake:
    seconds: 0.5
    leaf:
      turn: [[0, (0, 0, 0)], [0.25, (0, 10, 0)], [0.5, (0, 0, 0)]]
      scale: [[0, 1], [0.5, 2]]
";

/// An app of one door, whose script does something when it is told `go`.
fn door(lines: &str) -> App {
    let node = "[script]\nfile = \"scripts/app.koto\"\n[child.door.model]\nname = \"door\"\nmaterial = \"steel\"\n[child.door.child.plain]\n";
    let script = format!(
        "export on_go = |me, msg|\n  door = me.find 'door'\n  leaf = me.find 'leaf'\n  {lines}\nexport on_clip_ended = |me, msg| me.add 'ended', 1\nexport on_back = |me, msg| me.find('door').play 'open', {{speed: -2}}\nexport on_still = |me, msg| me.find('door').stop 'open', {{blend: 0.5}}\n"
    );
    let mut app = with(&[
        ("models/door.koto", DOOR),
        ("nodes/app.toml", node),
        ("scripts/app.koto", &script),
    ])
    .unwrap();
    tell(&mut app, "go");
    app
}

fn tell(app: &mut App, what: &str) {
    let root = app.tree().root().unwrap();
    app.post(root, what, []);
    app.step();
}

fn heading(app: &App) -> f64 {
    app.place(id(app, "leaf")).angles()[1]
}

fn turned(app: &App, degrees: f64) {
    let got = heading(app);
    assert!((got - degrees).abs() < 1e-9, "{got} is not {degrees}");
}

#[test]
fn a_door_stays_open_closes_and_comes_to_rest() {
    let mut app = door("door.play 'open'");
    let root = app.tree().root().unwrap();
    (0..30).for_each(|_| _ = app.step());
    turned(&app, 45.0);
    (0..60).for_each(|_| _ = app.step());
    turned(&app, 90.0);
    assert!(!app.awake());
    assert_eq!(get(&app, root, "ended"), 1.into());
    tell(&mut app, "back");
    (0..15).for_each(|_| _ = app.step());
    turned(&app, 45.0);
    tell(&mut app, "still");
    (0..14).for_each(|_| _ = app.step());
    assert!((0.0..30.0).contains(&heading(&app)));
    (0..40).for_each(|_| _ = app.step());
    turned(&app, 0.0);
    assert!(!app.awake());
    assert_eq!(get(&app, id(&app, "door"), "model.clips"), Value::Null);
}

#[test]
fn a_clip_goes_over_another_and_a_script_below_both() {
    let mut app = door("door.play 'open'\n  leaf.set 'node.turn', (0, 5, 0)");
    (0..70).for_each(|_| _ = app.step());
    turned(&app, 95.0);
    let mut app = door("door.play 'open'\n  door.play 'shake', {repeat: true, blend: 1}");
    (0..30).for_each(|_| _ = app.step());
    // Half of each: 45 degrees, and the start of a round.
    turned(&app, 22.5);
    (0..45).for_each(|_| _ = app.step());
    turned(&app, 10.0);
    assert!((app.place(id(&app, "leaf")).scale - 1.5).abs() < 1e-9);
    let list = get(&app, id(&app, "door"), "model.clips");
    let Value::List(list) = list else { panic!() };
    assert_eq!(list.len(), 1, "the one below can't be seen any more");
    assert!(app.awake());
}

#[test]
fn the_oldest_of_too_many_clips_gives_way() {
    let mut model = "export make = |m| m.part 'leaf', (0, 0, 0), || 1\nexport clips =\n".to_owned();
    for i in 0..40 {
        model += &format!(
            "  c{i}:\n    seconds: 1\n    leaf:\n      place: [[0, (0, 0, 0)], [1, (1, 0, 0)]]\n"
        );
    }
    let script = "export on_start = |me, msg|\n  for i in 0..40\n    me.play 'c{i}', {blend: 9}";
    let node = "[model]\nname = \"many\"\n[script]\nfile = \"scripts/app.koto\"";
    let mut app = with(&[
        ("models/many.koto", &model),
        ("nodes/app.toml", node),
        ("scripts/app.koto", script),
    ])
    .unwrap();
    app.step();
    let root = app.tree().root().unwrap();
    let Value::List(list) = get(&app, root, "model.clips") else {
        panic!("{:?}", app.take_log())
    };
    assert_eq!(list.len(), 32);
}

#[test]
fn another_model_or_material_keeps_what_it_can() {
    let mut app = turret();
    let muzzle = part(&app, "muzzle");
    let turret = id(&app, "turret");
    let change = |app: &mut App, lines: &str| {
        let script = format!("export on_go = |me, msg|\n  {lines}");
        let mut files = Files::from_folder(&folder("turret")).unwrap();
        files.texts.insert("scripts/turret.koto".into(), script);
        let package = Package::load(files, vec![]).unwrap();
        *app = App::open(package, &app.save()).unwrap();
        app.post(turret, "go", []);
        app.step();
    };
    change(
        &mut app,
        "me.set 'model.rough', 0.25\n  me.set 'model.metal', 1",
    );
    assert_eq!(get(&app, turret, "model.rough").number(), Some(0.25));
    assert_eq!(get(&app, turret, "model.metal").number(), Some(1.0));
    change(&mut app, "me.set 'model.accent', 'power'");
    assert_eq!(app.tree().find(turret, "muzzle"), Some(muzzle));
    assert!(app.tree().find(turret, "spark").is_some());
    // What can't be made changes nothing.
    let before = app.save();
    for (lines, why) in [
        ("me.set 'model.accent', 'cheese'", "no material `cheese`"),
        ("me.set 'model.name', 'boat'", "is not there"),
        (
            "me.find('barrel').set 'model.name', 'battery'",
            "a node below it",
        ),
        ("me.find('barrel').move_to me", "stays in its model"),
        ("me.find('barrel').set 'model.part', 'x'", "by the engine"),
        ("me.play 'dance'", "no clip `dance`"),
        ("me.play 'recoil', {sped: 2}", "no option `sped`"),
    ] {
        change(&mut app, lines);
        let log = app.take_log().join("\n");
        assert!(log.contains(why), "{lines}: {log}");
        let tree = |save: &str| save.split("\"queue\"").next().unwrap().to_owned();
        assert_eq!(tree(&app.save()), tree(&before), "{lines}");
    }
    // A script that catches the error finds the old parts.
    change(
        &mut app,
        "try\n    me.set 'model.name', 'boat'\n  catch _\n    me.set 'caught', me.find('muzzle') != null",
    );
    assert_eq!(get(&app, turret, "caught"), true.into());
    change(&mut app, "me.find('barrel').remove()");
    assert_eq!(app.tree().find(turret, "muzzle"), None);
    let again = App::open(open_folder(&folder("turret")).unwrap(), &app.save()).unwrap();
    assert_eq!(again.save(), app.save(), "it stays away");
    change(
        &mut app,
        "me.set 'model.name', 'battery'\n  me.set 'model.name', null",
    );
    assert!(app.tree().down(turret).is_empty(), "{:?}", app.take_log());
}

#[test]
fn a_part_within_a_turn_is_turned() {
    let make = "export make = |m|
  m.turn 'y', 90, (0, 0, 0), ||
    m.part 'arm', (0, 0, 16), ||
      m.box (0, 0, 20), (2, 2, 8), 'steel'
      m.turn 'x', -90, (0, 0, 16), || m.socket 'hand', (0, 0, 32)
";
    let node = "[child.it.model]\nname = \"arm\"";
    let app = with(&[("models/arm.koto", make), ("nodes/app.toml", node)]).unwrap();
    // The front goes to +x in the file, which is -X in the world.
    let arm = app.place(id(&app, "arm"));
    near(arm.at, [-0.5, 0.0, 0.0]);
    near(arm.ahead(), [-1.0, 0.0, 0.0]);
    let hand = app.place(id(&app, "hand"));
    near(hand.at, [-0.5, 0.5, 0.0]);
    near(hand.ahead(), [0.0, 1.0, 0.0]);
}

#[test]
fn what_is_drawn_follows_shown_power_and_time() {
    let mut app = turret();
    let count = |app: &App| app.things(0.0, 0.0).len();
    assert_eq!(count(&app), 4, "a battery, and three stiff parts");
    let turret_id = id(&app, "turret");
    let barrel = part(&app, "barrel");
    let pose = |app: &App, between: f64| {
        let things = app.things(between, 0.0);
        things.iter().find(|t| t.of == barrel).unwrap().pose
    };
    let still = pose(&app, 0.0);
    assert_eq!(pose(&app, 0.5), still);
    order(&mut app, "fire");
    assert_ne!(pose(&app, 0.5), still, "between two steps");
    order(&mut app, "power");
    assert_eq!(get(&app, turret_id, "model.power"), 0.into());
    assert!(app.things(0.0, 0.0).iter().any(|t| t.power == 0.0));

    let spinning = "[child.it.model]\nname = \"propeller\"\nmaterial = \"bronze\"\naccent = \"movement\"\n[child.gone.node]\nshown = false\n[child.gone.child.it.model]\nname = \"battery\"\nmaterial = \"copper\"\naccent = \"power\"";
    let app = with(&[("nodes/app.toml", spinning)]).unwrap();
    let poses = |seconds| -> Vec<_> {
        let things = app.things(0.0, seconds);
        things.iter().map(|t| t.pose).collect()
    };
    let (a, b) = (poses(0.0), poses(0.4));
    assert_eq!(a.len(), 2);
    assert_eq!((a[0] == b[0], a[1] == b[1]), (true, false));
}

#[test]
fn faults_of_models_come_when_the_app_opens() {
    let steel = "'steel'";
    for (lines, expected) in [
        (
            "  m.box (0, 0, 0), (1, 1), 'steel'",
            "models/battery.koto:2: m.box at, size, material: three numbers was expected",
        ),
        (
            "  x = 1\n  m.box (0, 0, 0), (1, 1, 1), 'cheese'",
            "models/battery.koto:3: there is no material `cheese`",
        ),
        ("  m.ball (0, 0, 0), 200, 'steel'", "is too large"),
        ("  m.ball (0, 0, 0), 1e9, 'steel'", "too far or too large"),
        ("  m.ball (0, 0, 0), 0 / 0, 'steel'", "too far or too large"),
        ("  m.egg (0, 0, 0), (0, 1, 1), 'steel'", "more than 0"),
        ("  m.land 500, 5, 'steel', |x, z| 1", "voxels wide"),
        (
            "  m.land 5, 5, 'steel', |x, z| 'a'",
            "a height was expected",
        ),
        ("  loop\n    m.ball (0, 0, 0), 1, 'steel'", "20000 shapes"),
        ("  loop\n    x = 1", "too many steps"),
        ("  m.cheese()", "models/battery.koto:2:"),
        (
            "  m.part 'a', (0, 0, 0), ||\n    1\n  m.part 'a', (0, 0, 0), || 1",
            "a name of its own",
        ),
        (
            "  m.spin 'y', (0, 0, 0), 1, ||\n    m.part 'a', (0, 0, 0), || 1",
            "`a` is in a movement",
        ),
        ("  m.part 'seconds', (0, 0, 0), || 1", "clips use that word"),
        (
            "  m.rod 'w', (0, 0, 0), 1, 1, 'steel'",
            "x, y or z, not `w`",
        ),
        ("  m.cut 5", "a function was expected"),
        ("  1\nexport clips = {a: 1}", "clip `a`: is a map"),
        (
            "  1\nexport clips = {a: {seconds: 1, b: {}}}",
            "no part `b`",
        ),
        ("  1\nexport clips = {a: {seconds: 0}}", "needs `seconds`"),
        (
            "  m.part 'b', (0, 0, 0), || 1\nexport clips = {a: {seconds: 1, b: {turn: [[2, (0, 0, 0)]]}}}",
            "`b.turn` is a list",
        ),
    ] {
        assert!(steel.len() > 1);
        let got = model("battery", lines);
        assert!(
            got.iter().any(|f| f.contains(expected)),
            "{lines}\n{got:#?}"
        );
    }
    for (path, text, expected) in [
        (
            "nodes/a.toml",
            "[model]\nname = \"turret\"\naccent = \"sensing\"\n\n[part.wing]\nnode.place = [0, 0, 0]",
            "nodes/a.toml:5: the model turret has no part `wing`",
        ),
        (
            "nodes/a.toml",
            "[part.wing]\n",
            "nodes/a.toml:1: `part` needs `model.name`",
        ),
        (
            "nodes/a.toml",
            "[model]\nname = \"turret\"\npart = \"x\"",
            "set by the engine",
        ),
        (
            "nodes/a.toml",
            "[model]\nname = \"turret\"\n[part.turret.model]\nname = \"battery\"",
            "a part can't have `model`",
        ),
        (
            "nodes/a.toml",
            "[model]\nname = \"boat\"",
            "models/boat.koto: is not there",
        ),
        (
            "nodes/a.toml",
            "[model]\nname = \"battery\"",
            "is `model.material`",
        ),
        ("models/a.koto", "x = = 1", "models/a.koto:1"),
        (
            "data/materials/a.toml",
            "[steel]\ncolour = \"#000000\"",
            "two materials called `steel`",
        ),
        (
            "data/materials/a.toml",
            "[a]\ncolour = \"red\"",
            "data/materials/a.toml:1: a material needs",
        ),
        (
            "data/materials/a.toml",
            "[a]\ncolour = \"#000000\"\npattern = \"dots\"",
            ":3: a pattern is one of",
        ),
    ] {
        let got = faults(&[(path, text)]);
        assert!(got.iter().any(|f| f.contains(expected)), "{text}\n{got:#?}");
    }
}

#[test]
fn a_kept_m_draws_into_nothing() {
    let lines = "  m.box (0, 0, 0), (4, 4, 4), 'steel'\n  m.around 'y', 3, (0, 0, 0), || m.box (8, 0, 0), (2, 2, 2), 'steel'";
    assert_eq!(model("battery", lines), [""; 0]);
    assert_eq!(
        model("battery", &format!("{lines}\n  held.push m\nheld = []")).len(),
        1
    );
}

#[test]
fn a_view_is_made_of_its_own_material() {
    let look =
        "name: 'panel', 'view.material': 'steel', 'view.accent': 'power', 'view.model': 'swatch'";
    let script = |lines: &str| {
        let script = format!("export on_made = |me, msg|\n{lines}");
        let mut app = with(&[
            (
                "models/swatch.koto",
                "export make = |m|\n  m.box (0, 0, 0), (4, 4, 4), m.material\n  m.box (0, 4, 0), (4, 4, 4), m.accent",
            ),
            ("nodes/panel.toml", "[view]\n"),
            ("scripts/app.koto", &script),
        ])
        .unwrap_or_else(|f| panic!("{f:?}"));
        app.step();
        app
    };
    let mut app = script(&format!("  me.make 'panel', {{{look}}}"));
    assert_eq!(app.take_log(), Vec::<String>::new());
    let panel = id(&app, "panel");
    assert_eq!(get(&app, panel, "view.model"), "swatch".into());

    // One after another, and what can't be made changes nothing.
    let mut app = script(
        "  panel = me.make 'panel', {name: 'panel'}
  panel.set 'view.material', 'steel'
  panel.set 'view.rough', 0.35
  panel.set 'view.metal', 1
  panel.set 'view.accent', 'power'
  panel.set 'view.model', 'swatch'
  try
    panel.set 'view.material', 'cheese'
  catch error
    me.set 'why', '{error}'",
    );
    assert_eq!(app.take_log(), Vec::<String>::new());
    let panel = id(&app, "panel");
    assert_eq!(get(&app, panel, "view.model"), "swatch".into());
    assert_eq!(get(&app, panel, "view.material"), "steel".into());
    assert_eq!(get(&app, panel, "view.rough").number(), Some(0.35));
    assert_eq!(get(&app, panel, "view.metal").number(), Some(1.0));
    let root = app.tree().root().unwrap();
    let why = get(&app, root, "why");
    assert!(
        why.text().unwrap().contains("no material `cheese`"),
        "{why:?}"
    );
}

/// What `--cells` writes, for tools outside of the engine.
#[test]
fn the_cells_of_a_model_are_runs_along_z() {
    let lines = "
export make = |m|
  m.box (0, 0, 0), (2, 1, 4), 'steel'
  m.part 'lid', (0, 1, 0), ||
    m.box (0, 1, 1), (2, 1, 2), 'glass'
";
    let app = with(&[("models/crate.koto", lines)]).unwrap();
    let all = app.cells("crate").unwrap();
    let all: serde_json::Value = serde_json::from_str(&all).unwrap();
    let names: Vec<_> = all["materials"].as_array().unwrap().iter().collect();
    let names: Vec<_> = names.iter().map(|m| m["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["glass", "steel"]);
    let runs = [
        [-1, 0, -2, 4, 1],
        [-1, 1, 0, 2, 0],
        [0, 0, -2, 4, 1],
        [0, 1, 0, 2, 0],
    ];
    assert_eq!(all["runs"], serde_json::json!(runs));
    assert_eq!((&all["voxels"], &all["metre"]), (&12.into(), &32.0.into()));
    assert!(app.cells("nothing").unwrap_err().contains("nothing.koto"));
}

#[test]
fn model_round_changes_only_the_drawing() {
    let make = |round: &str, high: u8| {
        with(&[
            ("nodes/app.toml", "[child.it.model]\nname = 'seat'"),
            (
                "models/seat.koto",
                &format!("export make = |m| m.box (0, 0, 0), (12, {high}, 12), 'seat-cover'"),
            ),
            (
                "data/materials.toml",
                "seat-cover = { colour = '#ff8000', rough = 0.9, metal = 0 }",
            ),
            ("data/model-round.toml", round),
        ])
        .unwrap()
    };
    let cloth = "[cloth]\nround = 1\nmaterials = ['seat-cover']";
    let old = make("", 8);
    let new = make(cloth, 8);
    assert_ne!(sum(&old, "it"), sum(&new, "it"));
    assert_eq!(old.cells("seat").unwrap(), new.cells("seat").unwrap());
    let old = &old.things(0., 0.)[0].made.model.pieces[0];
    let new = &new.things(0., 0.)[0].made.model.pieces[0];
    assert!(old.solid.is_none());
    let solid = new.solid.as_ref().unwrap();
    assert!(old.corners().map(|v| v.position).eq(solid.iter().copied()));
    for axis in 0..3 {
        for sign in [-1., 1.] {
            let limit = |v: &[lohko_render::mesh::Vertex]| {
                v.iter()
                    .map(|p| sign * p.position[axis])
                    .fold(f32::MIN, f32::max)
            };
            assert!((limit(&old.vertices) - limit(&new.vertices)).abs() < 1e-5);
        }
    }
    assert_eq!(old.bulk.volume, new.bulk.volume);
    assert_eq!(old.bulk.weight, new.bulk.weight);
    assert_eq!(sum(&make("", 1), "it"), sum(&make(cloth, 1), "it"));
}

#[test]
fn model_round_rejects_bad_and_ambiguous_values() {
    for (table, why) in [
        (
            "[cloth]\nround = 2\nmaterials = ['copper']",
            "between 0 and 1",
        ),
        (
            "[a]\nround = 0\nmaterials = ['copper']\n[b]\nround = 1\nmaterials = ['copper']",
            "two groups",
        ),
    ] {
        let errors = faults(&[("data/model-round.toml", table)]);
        assert!(errors.iter().any(|e| e.contains(why)), "{errors:?}");
    }
}

#[test]
fn a_new_surface_keeps_the_hands_on_saved_arms() {
    let mut files = changed(
        "turret",
        &[
            ("nodes/app.toml", "[child.it.model]\nname = 'person'"),
            (
                "models/person.koto",
                "export make = |m|\n  m.part 'arm', (0, 0, 0), ||\n    m.part 'hand', (0, 1, 0), || m.box (0, 0, 0), (6, 6, 6), 'copper'",
            ),
        ],
    );
    let old = App::start(Package::load(files.clone(), vec![]).unwrap(), 1).unwrap();
    let hand = |app: &App| {
        let arm = app.tree().find(id(app, "it"), "arm").unwrap();
        app.tree().find(arm, "hand").unwrap()
    };
    files.texts.insert(
        "data/model-round.toml".into(),
        "[metal]\nround = 0.4\nmaterials = ['copper']".into(),
    );
    let new = App::open(Package::load(files, vec![]).unwrap(), &old.save()).unwrap();
    assert_eq!(hand(&old), hand(&new));
}

#[test]
fn a_ball_keeps_its_curve_when_the_material_gets_soft() {
    let ball = |surface| {
        with(&[
            ("nodes/app.toml", "[child.it.model]\nname = 'ball'"),
            (
                "models/ball.koto",
                "export make = |m| m.ball (0, 3, 0), 3, 'copper'",
            ),
            ("data/model-round.toml", surface),
        ])
        .unwrap()
    };
    let old = ball("");
    let new = ball("[soft]\nround = 1\nmaterials = ['copper']");
    let old = &old.things(0., 0.)[0].made.model.pieces[0];
    let new = &new.things(0., 0.)[0].made.model.pieces[0];
    assert!(
        old.corners()
            .map(|v| v.position)
            .eq(new.corners().map(|v| v.position))
    );
    assert!(
        old.corners()
            .zip(new.corners())
            .any(|(a, b)| a.normal != b.normal)
    );
}

#[test]
fn one_cell_on_a_flat_face_leaves_no_bump() {
    let board = "
export make = |m|
  m.box (0, 0, 0), (40, 8, 40), 'copper'
  m.box (0.5, 8, 0.5), (1, 1, 1), 'copper'
";
    let make = |round| {
        let surface = format!("[metal]\ncells = true\nround = {round}\nmaterials = ['copper']");
        with(&[
            ("nodes/app.toml", "[child.it.model]\nname = 'board'"),
            ("models/board.koto", board),
            ("data/model-round.toml", &surface),
        ])
        .unwrap()
    };
    let (cut, cast) = (make(0), make(1));
    let cut = &cut.things(0., 0.)[0].made.model.pieces[0];
    let cast = &cast.things(0., 0.)[0].made.model.pieces[0];
    assert_eq!(cut.solid, cast.solid);
    // The top stays level all the way to a sharp edge.
    for v in &cut.vertices {
        if v.normal[1] > 0 {
            assert!(v.position[1] > 8.95 && v.normal[1] == 127, "{v:?}");
        }
    }
    // A cast edge rolls over, but the middle is still level.
    let mut level = None;
    for v in &cast.vertices {
        let [x, y, z] = v.position;
        if x.abs() < 3. && z.abs() < 3. && y > 4. {
            let top = *level.get_or_insert(y);
            assert!((y - top).abs() < 0.01 && v.normal[1] == 127, "{v:?}");
        }
    }
    assert!(level.is_some());
    assert!(
        cast.vertices
            .iter()
            .any(|v| v.normal[1] > 40 && v.normal[1] < 100)
    );
}
