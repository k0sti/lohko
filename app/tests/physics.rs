//! What the specification promises of bodies, joints, areas and floating.

use lohko_app::{App, Fault, Files, Id, Package, Value, open_folder};

use crate::helpers::{folder, root};

fn yard() -> App {
    let mut app = App::start(open_folder(&folder("yard")).unwrap(), 5).unwrap();
    app.join(1);
    steps(&mut app, 300);
    app
}

fn package(nodes: &str, script: &str) -> Result<Package, Vec<Fault>> {
    let mut files = Files::from_folder(&folder("yard")).unwrap();
    let root = format!("[script]\nfile = \"scripts/app.koto\"\n{nodes}");
    files.texts.insert("nodes/app.toml".into(), root);
    files.texts.insert("scripts/app.koto".into(), script.into());
    files.texts.insert("scripts/told.koto".into(), TOLD.into());
    let matter = "data/materials/matter.toml";
    files.texts.insert(matter.into(), MATTER.into());
    Package::load(files, vec![])
}

const MATTER: &str = "
[springy]
colour = '#c0433f'
bounce = 0.8
hard = 0.4
[pillow]
colour = '#e8e0d0'
hard = 0.1
";

/// Counts what the engine tells it.
const TOLD: &str = "
export on_hit = |me, msg|
  me.add 'hits', 1
  me.set 'hard', msg.how_hard
  me.set 'matter', msg.hard
  me.set 'by', msg.with
export on_entered = |me, msg| me.add 'came', 1
export on_left = |me, msg| me.add 'went', 1
export on_broke = |me, msg| me.set 'broke', msg.force
";

/// A world of these nodes, whose root does `script` at `on_go`.
fn world(nodes: &str, script: &str) -> App {
    let script = if script.is_empty() { "0" } else { script };
    let script = format!(
        "export on_go = |me, msg|\n  {}\n",
        script.replace('\n', "\n  ")
    );
    let package = package(nodes, &script).unwrap_or_else(|f| panic!("{f:?}"));
    App::start(package, 1).unwrap_or_else(|f| panic!("{f:?}"))
}

const FLOOR: &str = "
[child.floor]
node.place = [0, -1, 0]
shape.form = 'box'
shape.size = [40, 1, 40]
";

fn steps(app: &mut App, count: usize) {
    for _ in 0..count {
        app.step();
    }
}

fn find(app: &App, name: &str) -> Id {
    let found = app.tree().find(root(app), name);
    found.unwrap_or_else(|| panic!("no {name}"))
}

fn go(app: &mut App) {
    app.post(root(app), "go", []);
    app.step();
    assert_eq!(app.take_log(), Vec::<String>::new());
}

fn at(app: &App, name: &str) -> [f64; 3] {
    app.place(find(app, name)).at
}

fn three(app: &App, name: &str, property: &str) -> [f64; 3] {
    let value = app.tree().get(find(app, name), property).cloned();
    value.and_then(|v| v.three()).unwrap_or_default()
}

fn number(app: &App, name: &str, property: &str) -> f64 {
    let value = app.tree().get(find(app, name), property).cloned();
    value.and_then(|v| v.number()).unwrap_or(0.0)
}

/// Steps until all rests.
fn calm(app: &mut App) -> usize {
    for step in 0..3000 {
        if !app.awake() {
            return step;
        }
        app.step();
    }
    panic!("it never rests: {:#}", app.shown());
}

fn near(got: f64, wanted: f64, by: f64) {
    assert!((got - wanted).abs() <= by, "{got}, not {wanted}");
}

#[test]
fn a_ball_falls_as_on_earth_and_comes_to_rest() {
    let ball = "
[child.ball]
node.place = [0, 10, 0]
body.kind = 'moving'
shape.form = 'ball'
shape.size = 0.5
";
    let mut app = world(&format!("{FLOOR}{ball}"), "");
    assert!(app.awake());
    steps(&mut app, 60);
    near(at(&app, "ball")[1], 10.0 - 9.81 / 2.0, 0.1);
    near(three(&app, "ball", "body.speed")[1], -9.81, 0.05);
    calm(&mut app);
    near(at(&app, "ball")[1], 0.5, 0.01);
    assert_eq!(three(&app, "ball", "body.speed"), [0.0; 3]);
    let before = app.save();
    app.step();
    assert_eq!(app.step(), [], "what sleeps changes nothing");
    assert_eq!(before.len(), app.save().len());
}

#[test]
fn an_app_without_moving_bodies_has_no_physics() {
    let mut app = world(FLOOR, "");
    app.step();
    assert!(!app.awake());
}

#[test]
fn boxes_stand_on_each_other_and_a_capsule_on_its_end() {
    let mut nodes = FLOOR.to_owned();
    for i in 0..5 {
        nodes += &format!(
            "[child.box{i}]\nnode.place = [0, {}, 0]\nbody.kind = 'moving'\nshape.form = 'box'\nshape.size = [1, 1, 1]\n",
            f64::from(i) * 1.05
        );
    }
    nodes += "[child.pin]\nnode.place = [5, 0.1, 0]\nbody.kind = 'moving'\nshape.form = 'capsule'\nshape.size = [0.3, 1.8]\n";
    let mut app = world(&nodes, "");
    let pin = app.place(find(&app, "pin")).at[1];
    near(pin, 0.1, 1e-9);
    steps(&mut app, 20);
    near(at(&app, "pin")[1], 0.0, 0.02);
    calm(&mut app);
    for i in 0..5 {
        let [x, y, z] = at(&app, &format!("box{i}"));
        near(y, f64::from(i), 0.03);
        near(x.hypot(z), 0.0, 0.03);
    }
}

#[test]
fn a_node_below_another_and_scaled_is_where_it_is_seen() {
    let nodes = "
[child.table]
node.place = [3, 2, 1]
node.turn = [0, 90, 0]
node.scale = 2
[child.table.child.ball]
node.place = [1, 5, 0]
body.kind = 'moving'
shape.form = 'ball'
shape.size = 0.25
";
    let mut app = world(&format!("{FLOOR}{nodes}"), "");
    let before = at(&app, "ball");
    near(before[1], 12.0, 1e-9);
    calm(&mut app);
    let after = at(&app, "ball");
    near(after[1], 0.5, 0.01);
    near(after[0], before[0], 1e-3);
    near(after[2], before[2], 1e-3);
}

#[test]
fn weight_comes_from_the_material_or_is_given() {
    let nodes = "
[child.wood]
body.kind = 'moving'
shape.form = 'box'
shape.size = [1, 1, 1]
model.material = 'wood'
[child.crate]
node.place = [3, 0, 0]
body.kind = 'moving'
model.name = 'crate'
model.material = 'wood'
[child.given]
node.place = [6, 0, 0]
body.kind = 'moving'
body.mass = 7
shape.form = 'ball'
shape.size = 1
";
    let mut app = world(
        &format!("{FLOOR}{nodes}"),
        "for name in ('wood', 'crate', 'given')\n  me.set name, me.find(name).get('body.mass')",
    );
    app.step();
    go(&mut app);
    let get = |name| app.tree().get(root(&app), name).unwrap().number().unwrap();
    near(get("wood"), 550.0, 1e-3);
    // 24 voxels are 0.75 m. Of the 24 × 4 × 1 of steel on its front, half is in the wood.
    let steel = 24.0 * 4.0 * 0.5 / 32768.0 * 7800.0;
    near(get("crate"), 550.0 * 0.75f64.powi(3) + steel, 20.0);
    near(get("given"), 7.0, 1e-9);
}

#[test]
fn a_fast_ball_does_not_go_through_blocks_and_falls_when_they_go() {
    let nodes = "
[cells]
size = 0.5
rules = []
[child.ball]
node.place = [0.25, 30, 0.25]
body.kind = 'moving'
body.speed = [0, -400, 0]
shape.form = 'ball'
shape.size = 0.1
";
    let script = "me.dig {box: (0.5, 0.5, 0.5), at: (0.25, 0, 0.25)}";
    let mut app = world(nodes, script);
    let fill = "export on_start = |me, msg| me.fill {box: (8, 0.5, 8), at: (0, 0, 0)}, 'floor'";
    let both = format!("{fill}\nexport on_go = |me, msg|\n  {script}\n");
    app = App::start(package(nodes, &both).unwrap(), 1).unwrap_or(app);
    calm(&mut app);
    near(at(&app, "ball")[1], 0.6, 0.02);
    go(&mut app);
    assert!(app.awake(), "what lies on a block that goes wakes");
    steps(&mut app, 60);
    assert!(at(&app, "ball")[1] < 0.0);
}

#[test]
fn a_ball_rolls_over_blocks_as_over_one_floor() {
    // Where chunks of blocks meet, near the edge of the floor, and over both kinds of stone.
    for z in [0.1, 2.3, 7.9, -7.95] {
        let nodes = format!(
            "
[cells]
size = 0.5
rules = []
[child.ball]
node.place = [-6, 0.75, {z}]
body.kind = 'moving'
body.speed = [4, 0, 0]
body.spin = [0, 0, -916.7]
body.turn_drag = 0
shape.form = 'ball'
shape.size = 0.25
"
        );
        let script = "export on_start = |me, msg|
  me.fill {box: (16, 0.5, 16), at: (0, 0, 0)}, 'floor'
  me.fill {box: (4, 0.5, 16), at: (0, 0, 0)}, 'ice'";
        let mut files = Files::from_folder(&folder("yard")).unwrap();
        let root = format!("[script]\nfile = \"scripts/app.koto\"\n{nodes}");
        files.texts.insert("nodes/app.toml".into(), root);
        files.texts.insert("scripts/app.koto".into(), script.into());
        let blocks =
            "floor = {size = 16, material = 'stone'}\nice = {size = 16, material = 'live'}";
        files.texts.insert("data/blocks.toml".into(), blocks.into());
        let mut app = App::start(Package::load(files, vec![]).unwrap(), 1).unwrap();
        for _ in 0..150 {
            app.step();
            let [_, y, side] = at(&app, "ball");
            near(y, 0.75, 0.01);
            near(side, z, 0.01);
        }
        near(at(&app, "ball")[0], 4.0, 0.2);
    }
}

#[test]
fn what_slides_fast_does_not_stumble_over_blocks() {
    let mut nodes = "[cells]\nsize = 0.5\nrules = []\n".to_owned();
    for (i, form) in [
        "form = 'box'\nshape.size = [0.6, 0.6, 0.6]",
        "form = 'capsule'\nshape.size = [0.3, 1.8]",
    ]
    .iter()
    .enumerate()
    {
        for speed in [6, 40] {
            let z = i as f64 * 6.0 - f64::from(speed) / 10.0 + 0.6;
            nodes += &format!(
                "[child.slider{i}_{speed}]\nnode.place = [-30, 0.5, {z}]\nbody.kind = 'moving'\nbody.speed = [{speed}, 0, 0]\nbody.friction = 0\nshape.{form}\n"
            );
        }
    }
    let script = "export on_start = |me, msg| me.fill {box: (64, 0.5, 16), at: (0, 0, 0)}, 'floor'";
    let mut app = App::start(package(&nodes, script).unwrap(), 1).unwrap();
    for step in 1..=80 {
        app.step();
        for i in 0..2 {
            for speed in [6.0, 40.0] {
                let [x, y, _] = at(&app, &format!("slider{i}_{speed}"));
                near(y, 0.5, 0.01);
                near(x, -30.0 + speed * f64::from(step) / 60.0, 0.1);
            }
        }
    }
}

#[test]
fn a_hit_is_told_to_both_and_once() {
    let nodes = "
[child.ball]
node.place = [0, 3, 0]
script.file = 'scripts/told.koto'
body.kind = 'moving'
shape.form = 'ball'
shape.size = 0.5
";
    let floor = format!("{FLOOR}script.file = 'scripts/told.koto'\n");
    let mut app = world(&format!("{floor}{nodes}"), "");
    calm(&mut app);
    for name in ["ball", "floor"] {
        assert_eq!(number(&app, name, "hits"), 1.0, "{name}");
        // From 2.5 metres.
        near(
            number(&app, name, "hard"),
            (2.0 * 9.81 * 2.5f64).sqrt(),
            0.4,
        );
    }
    let by = app.tree().get(find(&app, "ball"), "by").cloned();
    assert_eq!(by, Some(Value::Node(find(&app, "floor"))));
}

#[test]
fn what_scripts_push_goes_and_what_is_refused_does_not() {
    let nodes = "
[child.a]
body.kind = 'moving'
body.gravity = 0
body.mass = 2
shape.form = 'ball'
shape.size = 0.5
[child.a.child.jet]
node.place = [0, 0, 1]
[child.b]
node.place = [9, 0, 0]
";
    let mut app = world(nodes, "me.find('a').kick (4, 0, 0)");
    go(&mut app);
    near(three(&app, "a", "body.speed")[0], 2.0, 1e-3);
    let mut app = world(nodes, "me.find('a').push (0, 0, 120)");
    go(&mut app);
    near(three(&app, "a", "body.speed")[2], 1.0, 1e-3);
    app.step();
    near(three(&app, "a", "body.speed")[2], 1.0, 1e-3);
    // Through a node below it, it also turns.
    let mut app = world(nodes, "me.find('jet').kick (4, 0, 0)");
    go(&mut app);
    assert!(three(&app, "a", "body.spin")[1] > 1.0);
    let mut app = world(nodes, "me.find('a').twist (0, 5, 0)");
    go(&mut app);
    assert!(three(&app, "a", "body.spin")[1] > 1.0);

    let mut app = world(nodes, "me.find('a').kick (4, 0, 0)\nrefuse 'no'");
    app.post(root(&app), "go", []);
    app.step();
    assert_eq!(three(&app, "a", "body.speed"), [0.0; 3]);
    let mut app = world(nodes, "me.find('b').push (1, 0, 0)");
    app.post(root(&app), "go", []);
    app.step();
    let log = app.take_log().join("\n");
    assert!(log.contains("b has no body that moves"), "{log}");
}

#[test]
fn a_script_puts_a_body_and_gives_it_speed() {
    let nodes = "
[child.group.child.ball]
node.place = [0, 5, 0]
body.kind = 'moving'
body.gravity = 0
shape.form = 'ball'
shape.size = 0.5
";
    let mut app = world(nodes, "me.find('ball').set 'node.place', (3, 1, 0)");
    app.step();
    go(&mut app);
    assert_eq!(at(&app, "ball"), [3.0, 1.0, 0.0]);
    let mut app = world(nodes, "me.find('ball').set 'body.speed', (0, 6, 0)");
    app.step();
    go(&mut app);
    near(at(&app, "ball")[1], 5.1, 1e-5);
    // All below a node goes along with it.
    let mut app = world(nodes, "me.find('group').set 'node.place', (0, 0, 7)");
    app.step();
    go(&mut app);
    assert_eq!(at(&app, "ball"), [0.0, 5.0, 7.0]);
}

#[test]
fn a_driven_body_carries_and_pushes() {
    let nodes = "
[child.plate]
script.file = 'scripts/plate.koto'
script.step = 60
body.kind = 'driven'
shape.form = 'box'
shape.size = [4, 0.5, 4]
[child.plate.child.crate]
node.place = [0, 0.5, 0]
body.kind = 'moving'
shape.form = 'box'
shape.size = [1, 1, 1]
";
    let mut files = Files::from_folder(&folder("yard")).unwrap();
    let root = format!("[script]\nfile = \"scripts/app.koto\"\n{nodes}");
    files.texts.insert("nodes/app.toml".into(), root);
    let plate = "export on_step = |me, msg|\n  at = me.get('node.place')\n  me.set 'node.place', (at[0] + msg.seconds, at[1], at[2])\n";
    files
        .texts
        .insert("scripts/plate.koto".into(), plate.into());
    let mut app = App::start(Package::load(files, vec![]).unwrap(), 1).unwrap();
    steps(&mut app, 180);
    near(at(&app, "plate")[0], 3.0, 1e-6);
    near(at(&app, "crate")[0], 3.0, 0.2);
    near(at(&app, "crate")[1], 0.5, 0.02);
}

#[test]
fn layers_say_what_touches_what() {
    let nodes = "
[child.ghost]
node.place = [0, 3, 0]
body.kind = 'moving'
body.layer = 'ghost'
body.meets = ['wall']
shape.form = 'ball'
shape.size = 0.5
[child.ball]
node.place = [5, 3, 0]
body.kind = 'moving'
shape.form = 'ball'
shape.size = 0.5
";
    let mut app = world(&format!("{FLOOR}{nodes}"), "");
    steps(&mut app, 120);
    assert!(at(&app, "ghost")[1] < -1.0);
    near(at(&app, "ball")[1], 0.5, 0.02);
}

#[test]
fn the_turret_turns_by_its_motors_and_goes_on_from_a_save() {
    let mut app = yard();
    calm(&mut app);
    app.press(1, "aim", true);
    steps(&mut app, 20);
    let half = app.save();
    let head = |app: &App| {
        let turret = app.tree().find(root(app), "turret").unwrap();
        let head = app.tree().find(turret, "turret").unwrap();
        let barrel = app.tree().find(turret, "barrel").unwrap();
        let get = |id| app.tree().get(id, "joint.at").unwrap().number().unwrap();
        (get(head), get(barrel), app.place(barrel).ahead())
    };
    let turned = head(&app).0;
    // At most 90 degrees a second.
    assert!(turned > 15.0 && turned < 31.0, "{turned}");
    let check = |app: &mut App| {
        steps(app, 200);
        let (turn, up, ahead) = head(app);
        near(turn, 120.0, 0.2);
        near(up, 30.0, 0.2);
        let (up, turn) = (30f64.to_radians(), 120f64.to_radians());
        let wanted = [-turn.sin() * up.cos(), up.sin(), -turn.cos() * up.cos()];
        (0..3).for_each(|i| near(ahead[i], wanted[i], 0.01));
        calm(app);
    };
    check(&mut app);
    let mut again = App::open(open_folder(&folder("yard")).unwrap(), &half).unwrap();
    assert!(again.awake());
    check(&mut again);
}

#[test]
fn a_door_has_limits_and_a_slider_too() {
    let nodes = "
[child.door]
body.kind = 'moving'
body.gravity = 0
shape.form = 'none'
joint.form = 'hinge'
joint.least = -30
joint.most = 45
joint.speed = 200
[child.lift]
node.place = [5, 1, 0]
body.kind = 'moving'
shape.form = 'box'
shape.size = [1, 1, 1]
joint.form = 'slider'
joint.least = -0.5
joint.most = 2
";
    let mut app = world(nodes, "me.find('door').set 'joint.speed', -200");
    steps(&mut app, 60);
    near(number(&app, "door", "joint.at"), 45.0, 1.0);
    near(
        app.place(find(&app, "door")).ahead()[0],
        -(45f64.to_radians().sin()),
        0.02,
    );
    near(number(&app, "lift", "joint.at"), -0.5, 0.02);
    near(at(&app, "lift")[1], 0.5, 0.02);
    go(&mut app);
    steps(&mut app, 60);
    near(number(&app, "door", "joint.at"), -30.0, 1.0);
}

#[test]
fn a_slow_motor_does_not_fall_asleep_on_its_way() {
    let nodes = "
[child.hand]
body.kind = 'moving'
body.gravity = 0
shape.form = 'none'
joint.form = 'hinge'
joint.speed = 3
[child.lift]
node.place = [5, 0, 0]
body.kind = 'moving'
shape.form = 'box'
shape.size = [1, 1, 1]
joint.form = 'slider'
joint.speed = 0.02
joint.goal = 0.2
";
    let mut app = world(nodes, "me.find('hand').set 'joint.speed', 0");
    steps(&mut app, 1200);
    near(number(&app, "hand", "joint.at"), 60.0, 1.0);
    near(number(&app, "lift", "joint.at"), 0.2, 0.01);
    go(&mut app);
    calm(&mut app);
}

#[test]
fn a_weak_motor_can_not_lift_and_a_strong_one_can() {
    let lift = |force: u32| {
        let nodes = format!(
            "[child.lift]\nbody.kind = 'moving'\nbody.mass = 100\nshape.form = 'box'\nshape.size = [1, 1, 1]\njoint.form = 'slider'\njoint.least = 0\njoint.goal = 1\njoint.force = {force}\n"
        );
        let mut app = world(&nodes, "");
        steps(&mut app, 240);
        at(&app, "lift")[1]
    };
    near(lift(900), 0.0, 0.01);
    near(lift(1100), 1.0, 0.03);
}

#[test]
fn a_rope_of_balls_hangs_and_a_joint_breaks_by_weight() {
    let mut nodes = String::new();
    let mut up = "child.link0".to_owned();
    for i in 0..5 {
        nodes += &format!(
            "[{up}]\nnode.place = [0.5, 0, 0]\nbody.kind = 'moving'\nshape.form = 'ball'\nshape.size = 0.1\njoint.form = 'ball'\n"
        );
        up += &format!(".child.link{}", i + 1);
    }
    let mut app = world(&nodes, "");
    // Each turns around its own middle, so what is between them stays as long.
    steps(&mut app, 30);
    near(at(&app, "link0")[0], 0.5, 0.01);

    let hung = |breaks: u32| {
        let nodes = format!(
            "[child.bulb]\nscript.file = 'scripts/told.koto'\nbody.kind = 'moving'\nbody.mass = 10\nshape.form = 'ball'\nshape.size = 0.1\njoint.form = 'fixed'\njoint.breaks = {breaks}\n"
        );
        let mut app = world(&nodes, "");
        steps(&mut app, 60);
        (at(&app, "bulb")[1], number(&app, "bulb", "broke"))
    };
    let (y, force) = hung(110);
    near(y, 0.0, 0.01);
    assert_eq!(force, 0.0);
    let (y, force) = hung(90);
    assert!(y < -1.0 && force > 90.0, "{y} {force}");
}

#[test]
fn a_spring_carries_its_weight() {
    let nodes = "
[child.hook]
node.place = [0, 5, 0]
[child.bulb]
node.place = [0, 4, 0]
body.kind = 'moving'
body.mass = 10
body.drag = 1
shape.form = 'ball'
shape.size = 0.1
joint.form = 'spring'
joint.with = 'hook'
joint.force = 500
";
    let mut app = world(nodes, "");
    calm(&mut app);
    // 98.1 N at 500 N for each metre.
    near(at(&app, "bulb")[1], 4.0 - 98.1 / 500.0, 0.02);
}

#[test]
fn wood_floats_and_stone_sinks() {
    let mut nodes = "
[child.sea]
node.place = [0, -200, 0]
script.file = 'scripts/told.koto'
shape.form = 'box'
shape.size = [40, 200, 40]
area.liquid = 1000
"
    .to_owned();
    for (x, material) in [(0, "wood"), (5, "stone")] {
        nodes += &format!(
            "[child.{material}]\nnode.place = [{x}, 1, 0]\nnode.turn = [5, 0, 8]\nbody.kind = 'moving'\nshape.form = 'box'\nshape.size = [2, 0.5, 1]\nmodel.material = '{material}'\n"
        );
    }
    let mut app = world(&nodes, "");
    steps(&mut app, 600);
    // 55 of 100 parts are under water.
    near(at(&app, "wood")[1], -0.5 * 0.55, 0.05);
    near(app.place(find(&app, "wood")).turn[1][1], 1.0, 0.01);
    assert!(at(&app, "stone")[1] < -5.0);
    let [_, sinks, _] = three(&app, "stone", "body.speed");
    assert!(sinks > -9.0, "{sinks}");
    assert!(number(&app, "sea", "came") >= 2.0);
}

#[test]
fn very_light_things_float_without_shaking() {
    let nodes = "
[area]
liquid = 1000
gravity = [0, -9.81, 0]
[child.foam]
body.kind = 'moving'
body.mass = 1
shape.form = 'box'
shape.size = [1, 1, 1]
";
    let mut app = world(nodes, "");
    let mut fastest = 0.0f64;
    for _ in 0..300 {
        app.step();
        fastest = fastest.max(three(&app, "foam", "body.speed")[1].abs());
    }
    let foam = at(&app, "foam");
    assert!(foam[1] > 1.0 && fastest < 700.0, "{foam:?} {fastest}");
    near(app.place(find(&app, "foam")).turn[1][1], 1.0, 0.05);
}

#[test]
fn areas_have_gravity_and_wind_and_tell_who_comes() {
    let nodes = "
[child.up]
node.place = [0, 0, 0]
script.file = 'scripts/told.koto'
shape.form = 'ball'
shape.size = 2
area.gravity = [0, 5, 0]
[child.calm]
node.place = [20, 0, 0]
shape.form = 'box'
shape.size = [4, 50, 4]
area.gravity = [0, 0, 0]
area.wind = [3, 0, 0]
[child.ball]
script.file = 'scripts/told.koto'
body.kind = 'moving'
shape.form = 'ball'
shape.size = 0.2
[child.leaf]
node.place = [20, 5, 0]
body.kind = 'moving'
body.mass = 0.01
shape.form = 'box'
shape.size = [0.2, 0.02, 0.2]
";
    let mut app = world(nodes, "");
    steps(&mut app, 30);
    near(three(&app, "ball", "body.speed")[1], 2.5, 0.05);
    let wind = three(&app, "leaf", "body.speed");
    assert!(
        wind[0] > 1.0 && wind[0] < 3.0 && wind[1].abs() < 1e-6,
        "{wind:?}"
    );
    steps(&mut app, 90);
    for name in ["ball", "up"] {
        assert!(number(&app, name, "came") >= 1.0 && number(&app, name, "went") >= 1.0);
    }
    // Below the root and without a shape, an area is everywhere.
    let nodes = "[area]\ngravity = [1, 0, 0]\n[child.ball]\nbody.kind = 'moving'\n";
    let mut app = world(nodes, "me.set 'area.gravity', (0, 0, 0)");
    steps(&mut app, 60);
    near(three(&app, "ball", "body.speed")[0], 1.0, 0.01);
    go(&mut app);
    steps(&mut app, 60);
    near(three(&app, "ball", "body.speed")[0], 1.0, 0.03);
}

#[test]
fn what_falls_for_ever_stops_far_away_and_the_rest_goes_on() {
    let nodes = "
[child.lost]
node.place = [100, -29500, 0]
body.kind = 'moving'
body.speed = [0, -1e300, 0]
shape.form = 'ball'
shape.size = 0.5
[child.odd]
node.place = [1e300, 0, 0]
body.kind = 'moving'
shape.form = 'ball'
shape.size = 0.5
[child.ball]
node.place = [0, 3, 0]
body.kind = 'moving'
shape.form = 'ball'
shape.size = 0.5
";
    let script = "me.find('lost').set 'node.place', (9, 2, 0)";
    let mut app = world(&format!("{FLOOR}{nodes}"), script);
    let took = calm(&mut app);
    assert!(took < 2500);
    near(at(&app, "ball")[1], 0.5, 0.01);
    let log = app.take_log().join("\n");
    assert!(log.contains("lost is too far away"), "{log}");
    go(&mut app);
    calm(&mut app);
    near(at(&app, "lost")[1], 0.5, 0.01);
}

#[test]
fn bodies_come_and_go_while_they_touch() {
    let script = "
for i in 0..6
  me.make 'crate', {'node.place': (0, 1 + i, 0)}
me.down().skip(1).take(2).each(|n| n.remove()).consume()";
    let mut app = world(FLOOR, script);
    for _ in 0..12 {
        go(&mut app);
        steps(&mut app, 25);
    }
    calm(&mut app);
    for id in app.tree().down(root(&app)).to_vec() {
        assert!(app.tree().kind(id) != "crate" || app.place(id).at[1] > -0.1);
    }
}

#[test]
fn a_raft_of_blocks_floats_and_turns_and_can_be_built_on() {
    let nodes = "
[area]
gravity = [0, -9.81, 0]
[child.sea]
node.place = [0, -10, 0]
shape.form = 'box'
shape.size = [40, 10, 40]
area.liquid = 1000
[child.raft]
cells.size = 0.5
body.kind = 'moving'
script.file = 'scripts/raft.koto'
";
    let mut files = Files::from_folder(&folder("yard")).unwrap();
    let root_ = format!("[script]\nfile = \"scripts/app.koto\"\n{nodes}");
    files.texts.insert("nodes/app.toml".into(), root_);
    let blocks =
        "[log]\nsize = 16\nmaterial = \"wood\"\n[floor]\nsize = 16\nmaterial = \"stone\"\n";
    files.texts.insert("data/blocks.toml".into(), blocks.into());
    let raft = "export on_start = |me, msg| 0\nexport on_made = |me, msg| me.fill {box: (4, 0.5, 4), at: (0, 0, 0)}, 'log'\nexport on_load = |me, msg| me.put (1.7, 0.7, 0), 'floor'\n";
    files.texts.insert("scripts/raft.koto".into(), raft.into());
    let mut app = App::start(Package::load(files, vec![]).unwrap(), 1).unwrap();
    steps(&mut app, 400);
    near(at(&app, "raft")[1], -0.5 * 0.55, 0.05);
    let raft = find(&app, "raft");
    near(app.place(raft).turn[1][1], 1.0, 0.01);
    app.post(raft, "load", []);
    steps(&mut app, 400);
    // The stone is on its right.
    assert!(app.place(raft).turn[1][0] < -0.02);
}

#[test]
fn the_yard_is_the_same_each_time() {
    let run = || {
        let mut app = yard();
        for action in ["drop", "aim", "lift", "kick", "hole"] {
            app.press(1, action, true);
            app.press(1, action, false);
            steps(&mut app, 40);
        }
        assert_eq!(app.take_log(), Vec::<String>::new());
        app.save()
    };
    assert_eq!(run(), run());
}

#[test]
fn a_material_says_how_much_it_bounces_and_how_hard_it_is() {
    let ball = |name: &str, x: i32, more: &str| {
        format!(
            "[child.{name}]\nnode.place = [{x}, 3, 0]\nscript.file = 'scripts/told.koto'\n\
             body.kind = 'moving'\nshape.form = 'ball'\nshape.size = 0.5\n{more}\n"
        )
    };
    let nodes = [
        FLOOR,
        &ball("springy", 0, "model.material = 'springy'"),
        &ball("pillow", 3, "model.material = 'pillow'"),
        &ball("given", 6, "model.material = 'springy'\nbody.bounce = 0"),
    ];
    let mut app = world(&nodes.concat(), "");
    let mut fell = false;
    let mut high = [0.0f64; 3];
    let names = ["springy", "pillow", "given"];
    for _ in 0..150 {
        app.step();
        let now = names.map(|name| at(&app, name)[1]);
        fell |= now[0] < 0.7;
        if fell {
            for (high, now) in high.iter_mut().zip(now) {
                *high = high.max(now);
            }
        }
    }
    // It leaves with 0.8 of its speed, so 0.64 of the 2.5 metres.
    near(high[0], 0.5 + 0.64 * 2.5, 0.25);
    assert!(high[1] < 0.8 && high[2] < 0.8, "{high:?}");
    // The softer of the two: the floor has 0.7.
    let [springy, pillow, _] = names.map(|name| number(&app, name, "matter"));
    near(springy, 0.4, 1e-6);
    near(pillow, 0.1, 1e-6);
}

#[test]
fn faults_have_places() {
    let faults = |nodes: &str| {
        let made = package(nodes, "").and_then(|p| App::start(p, 1));
        let faults = made.err().unwrap_or_default();
        faults
            .iter()
            .map(Fault::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    };
    let got =
        faults("[body]\nkind = 'loose'\nspeed = 3\n[shape]\nsize = [1, -1, 1]\n[joint]\nat = 5");
    for wanted in [
        "app.toml:4: `body.kind` is fixed, moving, driven, not `loose`",
        "app.toml:5: `body.speed` is a list of three numbers",
        "app.toml:7: `shape.size` is a number, or a list of two or three, each more than 0",
        "app.toml:9: `joint.at` is set by the engine",
    ] {
        assert!(got.contains(wanted), "{wanted}\n---\n{got}");
    }
    let mut app = world("[child.x]\nbody.kind = 'moving'\nshape.form = 'box'\n", "");
    app.step();
    assert!(app.take_log().join("").contains("a box needs `shape.size`"));
}

/// `cargo test --release -p lohko-app --test all physics:: -- --ignored --nocapture`
#[test]
#[ignore = "measures"]
fn how_long_it_takes() {
    for count in [100, 500, 1000, 2000] {
        let script = format!(
            "for i in 0..{count}\n  me.make 'crate', {{'node.place': (i % 10 * 1.1 - 5, 1 + i / 100, i / 10 % 10 * 1.1 - 5)}}"
        );
        let nodes = format!("limit = 1000000\n{FLOOR}");
        let mut app = world(&nodes, &script);
        go(&mut app);
        let mut all = Vec::new();
        for _ in 0..300 {
            let from = std::time::Instant::now();
            app.step();
            all.push(from.elapsed().as_secs_f64() * 1e3);
        }
        let mean = all.iter().sum::<f64>() / all.len() as f64;
        let most = all.iter().copied().fold(0.0, f64::max);
        println!("{count} crates: {mean:.2} ms a step, {most:.1} at most");
    }
}

const ROAD: &str = "[child.road]\npath.closed = true\npath.points = ";

#[test]
fn no_road_is_too_short_and_no_place_too_far() {
    let short = format!("{ROAD}[[0, 0, 0], [0.1, 0, 0]]\n");
    let mut app = world(&short, "me.set 'far', path.nearest((0, 0, 1)).far");
    go(&mut app);
    let far = app.tree().get(root(&app), "far").and_then(Value::number);
    assert!((0.9..1.1).contains(&far.unwrap()), "{far:?}");

    let road = format!("{ROAD}[[0, 0, 0], [10, 0, 0], [10, 0, 10]]\n");
    let mut app = world(&road, "path.at me.find('road'), 1e39");
    app.post(root(&app), "go", []);
    app.step();
    let log = app.take_log().join("\n");
    assert!(log.contains("too far"), "{log}");
}

#[test]
fn rays_share_body_positions_only_until_the_next_step() {
    let nodes = "
[child.frame.child.middle.child.wall]
node.place = [0, 0, -5]
shape.form = 'box'
shape.size = [2, 2, 1]
";
    let mut app = world(
        nodes,
        "
wall = me.find 'wall'
look = || space.ray (0, 0, 0), (0, 0, -1), 50
wall.set 'first', look().far
me.find('frame').set 'node.place', (0, 0, -7)
wall.set 'second', look().far",
    );
    go(&mut app);
    for name in ["first", "second"] {
        assert_eq!(number(&app, "wall", name), 4.5);
    }
    go(&mut app);
    for name in ["first", "second"] {
        assert_eq!(number(&app, "wall", name), 11.5);
    }
}

#[test]
fn what_is_refused_leaves_nothing_in_the_way() {
    let nodes = "
[child.wall]
node.place = [0, 0, -5]
shape.form = 'box'
shape.size = [2, 2, 1]
";
    let script = "
export on_try = |me, msg|
  me.find('wall').set 'node.place', (100, 0, -5)
  space.ray (0, 0.5, 0), (0, 0, -1), 50
  refuse 'no'
export on_look = |me, msg|
  met = space.ray (0, 0.5, 0), (0, 0, -1), 50
  me.set 'far', if met then met.far else -1
";
    let mut app = App::start(package(nodes, script).unwrap(), 1).unwrap();
    steps(&mut app, 3);
    for what in ["try", "look"] {
        app.post(root(&app), what, []);
        app.step();
    }
    let far = app.tree().get(root(&app), "far").and_then(Value::number);
    assert_eq!(far, Some(4.5));
}

#[test]
fn a_joint_with_another_counts_from_there() {
    let nodes = "
[child.a.shape]
form = 'box'
size = [1, 1, 1]
[child.b]
node.place = [0, 0, -5]
[child.b.shape]
form = 'box'
size = [1, 1, 1]
[child.load]
node.place = [2, 0, 0]
body.kind = 'moving'
body.gravity = 0
shape.form = 'ball'
shape.size = 0.3
joint.form = 'fixed'
joint.with = 'a'
";
    let mut app = world(nodes, "me.find('load').set 'joint.with', 'b'");
    steps(&mut app, 5);
    go(&mut app);
    steps(&mut app, 120);
    let [x, _, z] = at(&app, "load");
    assert!((x - 2.0).abs() < 0.01 && z.abs() < 0.01, "{x} {z}");
}

/// The world went on, and a save of it was opened: both must do the same.
fn both(nodes: &str, script: &str, before: usize, after: usize) -> [App; 2] {
    let mut app = world(&format!("{FLOOR}{nodes}"), script);
    steps(&mut app, before);
    go(&mut app);
    let package = app_files(&format!("{FLOOR}{nodes}"), script);
    let mut again = App::open(package, &app.save()).unwrap_or_else(|f| panic!("{f:?}"));
    steps(&mut app, after);
    steps(&mut again, after);
    [app, again]
}

fn app_files(nodes: &str, script: &str) -> Package {
    package(nodes, &format!("export on_go = |me, msg|\n  {script}\n")).unwrap()
}

#[test]
fn a_load_that_is_moved_takes_its_weight_with_it() {
    let nodes = "
[child.table]
body.kind = 'moving'
shape.form = 'box'
shape.size = [1, 1, 1]
[child.table.child.load]
node.place = [0, 2, 0]
shape.form = 'ball'
shape.size = 0.8
";
    let script = "me.find('load').set 'node.place', (3, 2, 0)";
    let up = |app: &App| app.place(find(app, "table")).turn[1][1];
    let [on, again] = both(nodes, script, 60, 120).map(|app| up(&app));
    assert!(on < 0.95 && (on - again).abs() < 0.01, "{on} {again}");
}

#[test]
fn friction_can_be_taken_back() {
    let nodes = "
[child.crate]
body.kind = 'moving'
body.speed = [5, 0, 0]
body.friction = 0
shape.form = 'box'
shape.size = [1, 1, 1]
";
    let script = "me.find('crate').set 'body.friction', null";
    let [on, again] = both(nodes, script, 10, 200).map(|app| at(&app, "crate")[0]);
    assert!(on < 5.0 && (on - again).abs() < 0.1, "{on} {again}");
}

#[test]
fn blocks_too_are_only_there_for_those_that_meet_them() {
    let nodes = "
[child.ground]
cells.size = 0.5
cells.rules = []
[child.ghost]
node.place = [0.2, 3, 0.2]
body.kind = 'moving'
body.meets = ['wall']
body.layer = 'ghost'
shape.form = 'ball'
shape.size = 0.5
";
    let fill = "me.find('ground').fill {box: (8, 0.5, 8), at: (0, 0, 0)}, 'floor'";
    let mut app = world(nodes, fill);
    go(&mut app);
    steps(&mut app, 120);
    assert!(at(&app, "ghost")[1] < -1.0);
}

/// Two boxes on each other, far from the middle of the floor.
const PILE: &str = "
[child.under]
node.place = [10, 0, 0]
shape.form = 'box'
shape.size = [1, 1, 1]
[child.pile]
node.place = [10, 1, 0]
body.kind = 'moving'
shape.form = 'box'
shape.size = [1, 1, 1]
[child.top]
node.place = [10, 2, 0]
body.kind = 'moving'
shape.form = 'box'
shape.size = [1, 1, 1]
";

/// Such a world at rest, then its script, and how many bodies move in the step after it.
fn woken_by(nodes: &str, script: &str) -> (App, usize) {
    let mut app = world(&format!("{FLOOR}{PILE}{nodes}"), script);
    calm(&mut app);
    assert_eq!(app.moving(), 0, "all sleeps at first");
    go(&mut app);
    app.step();
    let moving = app.moving();
    (app, moving)
}

#[test]
fn a_new_thing_wakes_only_what_it_touches() {
    let ball = "'node.place': (-10, 5, 0), 'shape.form': 'ball', 'shape.size': 0.5";
    let (mut app, moving) = woken_by("", &format!("me.make 'crate', {{{ball}}}"));
    assert_eq!(moving, 1, "what is far away sleeps on");
    calm(&mut app);
    // The sizes of a thing that stands far away are no matter of the pile either.
    let far = "
[child.far]
node.place = [-10, 0, 0]
shape.form = 'box'
shape.size = [1, 1, 1]
";
    let (_, moving) = woken_by(far, "me.find('far').set 'shape.size', (2, 2, 2)");
    assert_eq!(moving, 0);
}

/// A land that comes is thousands of changes at once. What sleeps far from it costs little then.
#[test]
fn many_blocks_that_change_look_at_what_sleeps_once() {
    let took = |balls: usize| {
        let mut nodes = format!("limit = 1_000_000\n[cells]\nsize = 0.5\nrules = []\n{FLOOR}");
        for i in 0..balls {
            let (x, z) = (i % 10, i / 10);
            nodes += &format!(
                "[child.ball{i}]\nnode.place = [{x}, 0.5, {z}]\nbody.kind = 'moving'\n\
                 model.name = 'ball'\nmodel.material = 'stone'\n"
            );
        }
        let script = "for i in 0..3000\n  \
                      me.put (100 + i % 50 * 2, (i / 50).floor(), 100.5), 'floor'";
        let mut app = world(&nodes, script);
        calm(&mut app);
        assert_eq!(app.moving(), 0);
        let start = std::time::Instant::now();
        go(&mut app);
        app.step();
        let took = start.elapsed().as_secs_f64();
        assert_eq!(app.take_log(), Vec::<String>::new());
        assert_eq!(app.moving(), 0, "nothing of it is near them");
        assert_eq!(app.shown()["blocks"]["floor"], 3000);
        took
    };
    let least = |balls| (0..3).map(|_| took(balls)).fold(f64::MAX, f64::min);
    let (without, with) = (least(0), least(100));
    assert!(with < without * 4.0, "{with} s, and {without} s without");
}

#[test]
fn what_lies_on_a_thing_that_changes_wakes() {
    for script in [
        "me.find('under').set 'shape.size', (1, 0.5, 1)",
        "me.find('under').set 'shape.form', 'none'",
        "me.find('under').remove()",
    ] {
        let (mut app, moving) = woken_by("", script);
        assert_eq!(moving, 2, "{script}");
        calm(&mut app);
        assert!(
            at(&app, "pile")[1] < 0.6,
            "{script}: {:?}",
            at(&app, "pile")
        );
    }
}

#[test]
fn an_area_that_comes_or_changes_wakes_all() {
    let wind = "
[child.wind]
area.wind = [0, 0, 0]
";
    let (_, moving) = woken_by(wind, "me.find('wind').set 'area.wind', (30, 0, 0)");
    assert_eq!(moving, 2);
    let (_, moving) = woken_by(wind, "me.find('wind').set 'area.gravity', (0, 5, 0)");
    assert_eq!(moving, 2);
    let still = "
[child.still]
area.on = false
area.gravity = [0, 5, 0]
";
    let (_, moving) = woken_by(still, "me.find('still').set 'area.on', true");
    assert_eq!(moving, 2);
}

/// A model of many triangles has several surfaces, and nothing falls between them.
#[test]
fn a_large_model_is_solid_all_over() {
    let nodes = "
[child.dome]
model.name = 'dome'
model.accent = 'stone'
body.kind = 'fixed'
shape.form = 'model'
";
    let script = "
export on_go = |me, msg|
  dome, off, all = me.find('dome'), 0, 0
  for i in 0..8
    for j in 1..6
      way, up = (i + 0.3) / 8 * 6.2831853, j / 6 * 1.5707963
      along = way.cos() * up.cos(), up.sin(), way.sin() * up.cos()
      start = along[0] * 9, along[1] * 9, along[2] * 9
      met = space.ray start, (-along[0], -along[1], -along[2]), 9
      all += 1
      if met == null or (met.far - 6.5).abs() > 0.03
        off += 1
  me.set 'off', off
  me.set 'all', all
  for i in 0..9
    me.make 'marble', {name: 'marble{i}', 'node.place': (i * 0.2 - 0.8, 2.8, 0.1)}
";
    let mut files = Files::from_folder(&folder("yard")).unwrap();
    let mut put = |name: &str, text: String| _ = files.texts.insert(name.into(), text);
    let whole = format!("[script]\nfile = \"scripts/app.koto\"\n{nodes}");
    put("nodes/app.toml", whole);
    put("scripts/app.koto", script.into());
    let model = "export make = |m| m.ball (0, 0, 0), 80, m.accent\n";
    put("models/dome.koto", model.into());
    let marble = "body.kind = 'moving'\nbody.mass = 1\nshape.form = 'ball'\nshape.size = 0.2\n";
    put("nodes/marble.toml", marble.into());
    let package = Package::load(files, vec![]).unwrap_or_else(|f| panic!("{f:?}"));
    let mut app = App::start(package, 1).unwrap_or_else(|f| panic!("{f:?}"));
    let node = root(&app);
    go(&mut app);
    steps(&mut app, 60);
    let count = |name| app.tree().get(node, name).and_then(Value::number);
    assert_eq!([count("all"), count("off")], [Some(40.0), Some(0.0)]);
    for i in 0..9 {
        let [x, y, z] = at(&app, &format!("marble{i}"));
        let far = (x * x + y * y + z * z).sqrt();
        assert!(far > 2.67, "one is in it: {x} {y} {z}");
    }
}
