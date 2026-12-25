//! What the specification promises of controllers, actions, links and sums.

use std::path::PathBuf;

use atom_app::{App, Fault, Files, Package, Seats, Value};

const ACTIONS: &str = "
[steer]
kind = 'axis'
keys = ['a', 'd']
pad = 'left-stick-x'
touch = 'stick'
[jump]
keys = ['Space']
pad = 'south'
[gas]
pad = 'right-trigger'
";
const PERSON: &str = "
[child.robot]
script.file = 'scripts/robot.koto'
input.person = 1
";
const ROBOT: &str = "
export on_pressed = |me, msg| me.set 'told', '{me.get 'told', ''}+{msg.action}'
export on_released = |me, msg| me.set 'told', '{me.get 'told', ''}-{msg.action}'
export on_read = |me, msg| me.set 'steer', me.action 'steer'
";

fn load(nodes: &str, script: &str, actions: &str) -> Result<Package, Vec<Fault>> {
    let folder = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/apps/yard"));
    let mut files = Files::from_folder(&folder).unwrap();
    let root = format!("[script]\nfile = \"scripts/app.koto\"\n{nodes}");
    let manifest = files.texts["app.toml"].replace("version", "people = [1, 3]\nversion");
    for (path, text) in [
        ("app.toml", manifest.as_str()),
        ("nodes/app.toml", &root),
        ("scripts/app.koto", script),
        ("scripts/robot.koto", ROBOT),
        ("input/actions.toml", actions),
    ] {
        files.texts.insert(path.into(), text.into());
    }
    Package::load(files, vec![])
}

fn world(nodes: &str, script: &str) -> App {
    let package = load(nodes, script, ACTIONS).unwrap_or_else(|f| panic!("{f:?}"));
    let mut app = App::start(package, 1).unwrap_or_else(|f| panic!("{f:?}"));
    app.step();
    assert_eq!(app.take_log(), Vec::<String>::new());
    app
}

fn get(app: &App, name: &str, property: &str) -> Value {
    let tree = app.tree();
    let root = tree.root().unwrap();
    let id = if name.is_empty() {
        root
    } else {
        tree.find(root, name).unwrap()
    };
    tree.get(id, property).cloned().unwrap_or(Value::Null)
}

fn tell(app: &mut App, name: &str, what: &str) {
    let root = app.tree().root().unwrap();
    let to = if name.is_empty() {
        root
    } else {
        app.tree().find(root, name).unwrap()
    };
    app.post(to, what, []);
    app.step();
    assert_eq!(app.take_log(), Vec::<String>::new());
}

fn steer(app: &mut App) -> f64 {
    tell(app, "robot", "read");
    get(app, "robot", "steer").number().unwrap()
}

#[test]
fn keys_and_gamepads_do_the_same_action() {
    let mut app = world(PERSON, "0");
    let keys = app.plug("keys", "keys", Some(1)).unwrap();
    let pad = app.plug("gamepad", "a pad", Some(1)).unwrap();
    app.feel(keys, "KeyA", 1.0);
    assert_eq!(steer(&mut app), -1.0);
    // What is farther counts.
    app.feel(pad, "left-stick-x", 0.575);
    assert_eq!(steer(&mut app), -1.0);
    app.feel(keys, "KeyA", 0.0);
    app.step();
    assert!((steer(&mut app) - 0.5).abs() < 1e-9);
    // A stick never lies quite still.
    app.feel(pad, "left-stick-x", 0.1);
    app.step();
    assert_eq!(steer(&mut app), 0.0);
    app.feel(pad, "south", 1.0);
    app.step();
    app.feel(pad, "south", 0.0);
    app.step();
    assert_eq!(
        get(&app, "robot", "told").text().unwrap(),
        "-steer+steer-steer+jump-jump".trim_start_matches("-steer")
    );
}

#[test]
fn a_fast_finger_counts() {
    let mut app = world(PERSON, "0");
    let keys = app.plug("keys", "", Some(1)).unwrap();
    for _ in 0..2 {
        app.feel(keys, "Space", 1.0);
        app.feel(keys, "Space", 0.0);
    }
    app.feel(keys, "KeyD", 1.0);
    app.feel(keys, "KeyD", 0.0);
    assert_eq!(steer(&mut app), 1.0);
    assert_eq!(steer(&mut app), 0.0);
    let told = get(&app, "robot", "told");
    assert_eq!(told.text().unwrap(), "+jump-jump+jump-jump+steer-steer");
    app.step();
    assert!(!app.awake());
}

#[test]
fn a_device_that_goes_lets_go() {
    let script = "export on_device = |me, msg| me.set 'devices', '{me.get 'devices', ''}{msg.device}{msg.came} '";
    let mut app = world(PERSON, script);
    let pad = app.plug("gamepad", "", Some(1)).unwrap();
    app.feel(pad, "right-trigger", 1.0);
    app.step();
    app.unplug(pad);
    app.step();
    assert_eq!(get(&app, "robot", "told").text().unwrap(), "+gas-gas");
    assert_eq!(get(&app, "", "devices").text().unwrap(), "1true 1false ");
    // Only the person who holds it plays with it.
    let other = app.plug("gamepad", "", Some(2)).unwrap();
    app.feel(other, "right-trigger", 1.0);
    app.step();
    assert_eq!(get(&app, "robot", "told").text().unwrap(), "+gas-gas");
}

const BOT: &str = "
export on_start = |me, msg|
  bot = input.virtual 'bot'
  input.give bot, 1
  bot.stick 'left', 1, 0
  bot.press 'south'
export on_list = |me, msg|
  all = input.devices()
  me.set 'kind', all[0].kind
  me.set 'held', input.read(all[0].device).south
export on_oops = |me, msg|
  input.virtual('bot').press 'south', 0
  input.virtual 'second'
  refuse 'no'
export on_real = |me, msg|
  input.rumble 1, 0.5, 2, 0.2
  me.set 'text', '{koto.size input.devices()}'
";

#[test]
fn a_virtual_controller_plays_like_a_real_one() {
    let mut app = world(PERSON, BOT);
    app.step();
    assert_eq!(steer(&mut app), 1.0);
    assert_eq!(get(&app, "robot", "told").text().unwrap(), "+steer+jump");
    tell(&mut app, "", "list");
    assert_eq!(get(&app, "", "kind").text(), Some("virtual"));
    assert_eq!(get(&app, "", "held").number(), Some(1.0));
    // A refused message presses nothing.
    let root = app.tree().root().unwrap();
    app.post(root, "oops", []);
    app.step();
    app.step();
    app.take_log();
    tell(&mut app, "", "real");
    assert_eq!(get(&app, "", "text").text(), Some("1"));
    assert_eq!(get(&app, "robot", "told").text().unwrap(), "+steer+jump");
    assert_eq!(app.take_rumbles(), [(1, [0.5, 1.0], 0.2)]);
}

#[test]
fn a_save_keeps_what_scripts_press_and_lets_go_of_the_rest() {
    let mut app = world(PERSON, BOT);
    let pad = app.plug("gamepad", "", Some(1)).unwrap();
    app.feel(pad, "right-trigger", 1.0);
    app.step();
    let saved = app.save();
    let mut app = App::open(load(PERSON, BOT, ACTIONS).unwrap(), &saved).unwrap();
    app.step();
    assert_eq!(
        get(&app, "robot", "told").text().unwrap(),
        "+steer+jump+gas-gas"
    );
    assert_eq!(steer(&mut app), 1.0);
}

#[test]
fn properties_follow_actions_and_sums() {
    let nodes = "
[child.car]
input.person = 1
links = { turn = 'steer', 'body.gravity' = 'gas' }
[child.car.bind]
'node.scale' = 'mix(1, 3, abs(turn))'
[child.car.child.engine]
bind = { pitch = '0.5 + node.scale / 2' }
";
    let mut app = world(nodes, "0");
    assert_eq!(get(&app, "engine", "pitch").number(), Some(1.0));
    assert!(!app.awake());
    let pad = app.plug("gamepad", "", Some(1)).unwrap();
    app.feel(pad, "left-stick-x", -1.0);
    app.step();
    assert_eq!(get(&app, "car", "turn").number(), Some(-1.0));
    assert_eq!(get(&app, "engine", "pitch").number(), Some(2.0));
}

#[test]
fn each_further_gamepad_brings_a_person() {
    let script = "
export on_join = |me, msg| me.set 'here', '{me.get 'here', ''}+{msg.person}'
export on_leave = |me, msg| me.set 'here', '{me.get 'here', ''}-{msg.person}'";
    let mut app = world("", script);
    let mut seats = Seats::default();
    let keys = seats.sit(&mut app, "keys", "").unwrap();
    let pads = [0; 5].map(|_| seats.sit(&mut app, "gamepad", "").unwrap());
    let who = [keys, pads[0], pads[1], pads[2], pads[3]].map(|d| app.person_of(d).unwrap());
    // There can be three. More of them play as the first one.
    assert_eq!(who, [1, 1, 2, 3, 1]);
    seats.rise(&mut app, pads[1]);
    seats.rise(&mut app, pads[0]);
    app.step();
    assert_eq!(get(&app, "", "here").text(), Some("+1+2+3-2"));
}

#[test]
fn faults_have_places() {
    let odd = "[jump]\nkeys = ['space bar']\npad = 'a'\n[go]\nkind = 'axis'\nkeys = ['w']\ntouch = 'nose'";
    let faults = load(PERSON, "0", odd).err().unwrap();
    let all: String = faults.iter().map(|f| format!("{f}\n")).collect();
    for line in ["toml:2: ", "toml:3: ", "toml:6: ", "toml:7: "] {
        assert!(all.contains(line), "{line} in\n{all}");
    }
    let nodes =
        "[child.a.links]\n'node.place' = 'steer'\n[child.b.bind]\nx = '1 +'\n'model.part' = '1'";
    let faults = load(nodes, "0", ACTIONS).err().unwrap();
    assert_eq!(
        faults.iter().map(|f| f.line).collect::<Vec<_>>(),
        [Some(4), Some(6), Some(7)]
    );
    // Nothing would ever press this.
    let faults = load("[child.a.links]\nx = 'fly'", "0", ACTIONS);
    let faults = faults
        .and_then(|p| App::start(p, 1).map(|_| ()))
        .err()
        .unwrap();
    assert!(faults[0].text.contains("fly"), "{faults:?}");
}
