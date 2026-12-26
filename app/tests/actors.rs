//! What the specification promises of nodes and messages.

use std::path::PathBuf;

use atom_app::{App, Fault, Files, Id, Package, Value, open_folder};

const MANIFEST: &str = "api = 1\nid = \"a\"\nname = \"A\"\nversion = \"1\"\n";

/// An app whose root runs `root`, with kinds that each run a script of their own.
fn package(root: &str, kinds: &[(&str, &str, &str)]) -> Result<Package, Vec<Fault>> {
    let mut texts = vec![("app.toml".to_string(), MANIFEST.to_string())];
    for (name, more, script) in [("app", "", root)].iter().chain(kinds) {
        let kind = format!("{more}\n[script]\nfile = \"scripts/{name}.koto\"\n");
        texts.push((format!("nodes/{name}.toml"), kind));
        texts.push((format!("scripts/{name}.koto"), script.to_string()));
    }
    Package::load(Files::from_texts("a", texts).unwrap(), vec![])
}

fn app(root: &str, kinds: &[(&str, &str, &str)]) -> App {
    App::start(package(root, kinds).unwrap(), 7).unwrap()
}

fn id(app: &App, name: &str) -> Id {
    let tree = app.tree();
    let root = tree.root().unwrap();
    if name == "root" {
        return root;
    }
    tree.find(root, name).unwrap_or_else(|| panic!("no {name}"))
}

fn get(app: &App, name: &str, property: &str) -> Value {
    let id = id(app, name);
    app.tree().get(id, property).cloned().unwrap_or(Value::Null)
}

fn steps(app: &mut App, count: usize) {
    for _ in 0..count {
        app.step();
    }
}

fn send(app: &mut App, name: &str, what: &str) {
    let id = id(app, name);
    app.post(id, what, []);
}

#[test]
fn a_button_changes_the_lamp() {
    let folder = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/apps/lamp"));
    let mut app = App::start(open_folder(&folder).unwrap(), 1).unwrap();
    app.join(1);
    steps(&mut app, 1);
    assert_eq!(get(&app, "lamp", "on"), false.into());
    app.press(2, "toggle", true);
    app.press(1, "toggle", true);
    assert!(app.awake());
    steps(&mut app, 1);
    assert_eq!(get(&app, "lamp", "on"), true.into());
    assert!(!app.awake(), "nothing more to do");
    app.leave(1);
    steps(&mut app, 1);
    assert_eq!(app.tree().find(id(&app, "root"), "person-1"), None);
    assert_eq!(app.take_log(), [""; 0]);
}

const SHIP: (&str, &str, &str) = (
    "ship",
    "[properties]\nmetal = 0",
    "export on_arrived = |me, msg| me.set 'at', msg.place",
);
const SAIL: &str = "
export on_start = |me, msg|
  me.make 'ship', {name: 'ship'}
  me.make 'robot', {name: 'robot', iron: 3}
export on_sail = |me, msg|
  ship = me.find 'ship'
  ship.add 'voyages', 1
  me.make 'robot', {name: 'stowaway'}
  ship.send 'arrived', {place: 'nowhere'}
  me.after 0, 'late'
  chance.roll()
  if ship.get('metal') < 12
    refuse 'Needs 12'
  ship.send 'arrived', {place: msg.place}
export on_late = |me, msg| me.set 'late', true
export on_unload = |me, msg|
  if msg.from.get('iron', 0) < msg.count
    refuse 'You have too few'
  msg.from.add 'iron', -msg.count
  me.find('ship').add 'iron', msg.count
";
const ROBOT: (&str, &str, &str) = (
    "robot",
    "",
    "
export on_go = |me, msg| me.root().send 'sail', {place: 'salt'}
export on_give = |me, msg| me.root().send 'unload', {count: 2}
export on_steal = |me, msg|
  me.set 'tried', true
  me.root().find('ship').set 'metal', 99
export on_refused = |me, msg| me.set 'note', '{msg.of}: {msg.why}'
",
);

#[test]
fn a_refusal_takes_all_back_and_tells_the_sender() {
    let mut app = app(SAIL, &[SHIP, ROBOT]);
    steps(&mut app, 1);
    let before = app.tree().clone();
    send(&mut app, "robot", "go");
    steps(&mut app, 3);
    assert_eq!(get(&app, "robot", "note"), "sail: Needs 12".into());
    assert_eq!(get(&app, "ship", "voyages"), Value::Null);
    assert_eq!(get(&app, "ship", "at"), Value::Null);
    assert_eq!(get(&app, "root", "late"), Value::Null);
    assert_eq!(app.tree().len(), before.len());

    let ship = id(&app, "ship");
    app.post(ship, "arrived", [("place".to_string(), "x".into())]);
    steps(&mut app, 1);
    assert_eq!(get(&app, "ship", "at"), "x".into());
    assert_eq!(app.take_log(), [""; 0]);
}

#[test]
fn an_item_moves_whole_and_only_from_above() {
    let mut app = app(SAIL, &[SHIP, ROBOT]);
    steps(&mut app, 1);
    send(&mut app, "robot", "give");
    steps(&mut app, 1);
    assert_eq!(get(&app, "robot", "iron"), 1.into());
    assert_eq!(get(&app, "ship", "iron"), 2.into());
    send(&mut app, "robot", "give");
    steps(&mut app, 1);
    assert_eq!(
        get(&app, "robot", "note"),
        "unload: You have too few".into()
    );
    send(&mut app, "robot", "steal");
    steps(&mut app, 1);
    assert_eq!(get(&app, "ship", "metal"), 0.into());
    assert_eq!(get(&app, "robot", "tried"), Value::Null);
    let log = app.take_log();
    assert_eq!(log.len(), 1);
    let expected = "scripts/robot.koto:6: robot can't change ship: send it a message";
    assert!(log[0].starts_with(expected), "{log:?}");
}

#[test]
fn a_refusal_that_is_caught_is_still_one() {
    let script = "
export on_go = |me, msg|
  me.set 'a', 1
  try
    refuse 'no'
  catch e
    me.set 'b', 1
";
    let mut app = app(script, &[]);
    send(&mut app, "root", "go");
    steps(&mut app, 2);
    assert_eq!(get(&app, "root", "a"), Value::Null);
    assert_eq!(get(&app, "root", "b"), Value::Null);
    assert_eq!(app.take_log(), ["app#0 refused go: no"]);
}

#[test]
fn messages_come_in_the_order_they_were_sent() {
    let root = "
export on_start = |me, msg|
  a = me.make 'a', {name: 'a'}
  b = me.make 'b', {name: 'b'}
  a.send 'go', {to: b}
  b.send 'say', {text: 'one'}
export on_say = |me, msg| me.set 'said', me.get('said', '') + msg.text
";
    let a = "
export on_go = |me, msg|
  msg.to.send 'say', {text: 'two'}
  msg.to.send 'say', {text: 'three'}
";
    let b = "export on_say = |me, msg| me.root().send 'say', {text: msg.text + ' '}";
    let mut app = app(root, &[("a", "", a), ("b", "", b)]);
    steps(&mut app, 1);
    assert_eq!(get(&app, "root", "said"), "one two three ".into());
}

#[test]
fn chains_of_messages_go_on_in_the_next_step() {
    let root = "
export on_start = |me, msg| me.send 'on', {n: 1}
export on_on = |me, msg|
  me.set 'n', msg.n
  if msg.n < 20 then me.send 'on', {n: msg.n + 1}
";
    let mut app = app(root, &[]);
    let mut seen = Vec::new();
    while app.awake() {
        app.step();
        seen.push(get(&app, "root", "n"));
    }
    assert_eq!(seen, [7.into(), 15.into(), Value::Int(20)]);
}

#[test]
fn too_much_work_is_spread_over_steps_and_none_is_lost() {
    let root = "
export on_start = |me, msg|
  for i in 0..40
    me.send 'work'
export on_work = |me, msg|
  for i in 0..2000
    x = i
  me.add 'done', 1
";
    let mut app = app(root, &[]);
    steps(&mut app, 1);
    let Value::Int(first) = get(&app, "root", "done") else {
        panic!()
    };
    assert!((5..39).contains(&first), "{first}");
    let mut count = 1;
    while app.awake() {
        app.step();
        count += 1;
    }
    assert_eq!(get(&app, "root", "done"), 40.into());
    assert!(count < 10, "{count}");
}

#[test]
fn steps_come_as_often_as_asked() {
    let kind = |rate| format!("[script]\n#more\nstep = {rate}\n[properties]\nn = 0");
    let script = "
export on_step = |me, msg|
  me.add 'n', 1
  me.add 'time', msg.seconds
export on_stop = |me, msg| me.set 'script.step', 0
";
    let texts = [("fast", 60), ("slow", 7)].map(|(name, rate)| {
        let kind = kind(rate).replace("#more", &format!("file = \"scripts/{name}.koto\""));
        [
            (format!("nodes/{name}.toml"), kind),
            (format!("scripts/{name}.koto"), script.to_string()),
        ]
    });
    let root = "export on_start = |me, msg|\n  me.make 'fast', {name: 'fast'}\n  me.make 'slow', {name: 'slow'}\n";
    let more = [
        ("app.toml".into(), MANIFEST.to_string()),
        (
            "nodes/app.toml".into(),
            "script.file = \"scripts/app.koto\"".to_string(),
        ),
        ("scripts/app.koto".into(), root.to_string()),
    ];
    let files = Files::from_texts("a", texts.into_iter().flatten().chain(more)).unwrap();
    let mut app = App::start(Package::load(files, vec![]).unwrap(), 1).unwrap();
    steps(&mut app, 61);
    assert_eq!(get(&app, "fast", "n"), 60.into());
    assert_eq!(get(&app, "slow", "n"), 7.into());
    let time = get(&app, "slow", "time").number().unwrap();
    assert!((time - 1.0).abs() < 1e-9);
    send(&mut app, "fast", "stop");
    send(&mut app, "slow", "stop");
    steps(&mut app, 1);
    assert!(!app.awake());
    assert_eq!(app.take_log(), [""; 0]);
}

#[test]
fn a_later_message_comes_on_time() {
    let root = "
export on_start = |me, msg|
  me.after 0.1, 'b', {}
  me.after 0.05, 'a', {}
export on_a = |me, msg| me.set 'a', true
export on_b = |me, msg| me.set 'b', true
";
    let mut app = app(root, &[]);
    steps(&mut app, 1 + 2);
    assert_eq!(get(&app, "root", "a"), Value::Null);
    steps(&mut app, 1);
    assert_eq!(get(&app, "root", "a"), true.into());
    steps(&mut app, 2);
    assert_eq!(get(&app, "root", "b"), Value::Null);
    steps(&mut app, 1);
    assert_eq!(get(&app, "root", "b"), true.into());
}

#[test]
fn what_is_watched_is_told_once() {
    let root = "
export on_start = |me, msg|
  thing = me.make 'thing', {name: 'thing', a: 1}
  thing.watch 'a'
export on_go = |me, msg|
  thing = me.find 'thing'
  thing.set 'a', 2
  thing.set 'a', 3
  thing.set 'other', 3
export on_same = |me, msg|
  thing = me.find 'thing'
  thing.set 'a', 9
  thing.set 'a', 3
export on_changed = |me, msg|
  me.add 'times', 1
  me.set 'text', '{msg.node} {msg.name} {msg.old} {msg.new}'
";
    let thing = ("thing", "", "export on_x = |me, msg| null");
    let mut app = app(root, &[thing]);
    steps(&mut app, 1);
    send(&mut app, "root", "go");
    send(&mut app, "root", "same");
    steps(&mut app, 1);
    assert_eq!(get(&app, "root", "text"), "thing a 1 3".into());
    assert_eq!(get(&app, "root", "times"), 1.into());
}

#[test]
fn nodes_are_made_moved_and_removed() {
    let root = "
export on_start = |me, msg|
  ship = me.make 'ship', {name: 'ship', 'node.place': (10, 0, 0), 'node.turn': (0, 90, 0)}
  box = me.make 'box', {name: 'box', 'node.place': (10, 0, -2)}
  box.move_to ship
  me.set 'at', box.place()
  me.set 'own', box.get 'node.place'
  me.set 'ahead', ship.ahead()
  me.set 'up', box.up() == ship and ship.up() == me and me.up() == null
  me.set 'down', (size me.down())
  me.set 'kept', box
  me.set 'scale', box.get 'node.scale'
export on_drop = |me, msg|
  me.find('ship').remove()
  me.set 'gone', me.get('kept') == null
  me.set 'none', me.find('box') == null
export on_end = |me, msg| me.remove()
";
    let made = "export on_made = |me, msg| me.set 'made', me.get('name')";
    let mut app = app(root, &[("ship", "", made), ("box", "", made)]);
    steps(&mut app, 1);
    let near = |app: &App, name: &str, want: [f64; 3]| {
        let got = get(app, "root", name).three().unwrap();
        assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-9));
    };
    near(&app, "at", [10.0, 0.0, -2.0]);
    near(&app, "own", [2.0, 0.0, 0.0]);
    near(&app, "ahead", [-1.0, 0.0, 0.0]);
    assert_eq!(get(&app, "root", "up"), true.into());
    assert_eq!(get(&app, "root", "down"), 1.into());
    assert_eq!(get(&app, "box", "made"), "box".into());
    send(&mut app, "root", "drop");
    send(&mut app, "root", "end");
    steps(&mut app, 1);
    assert_eq!(get(&app, "root", "gone"), true.into());
    assert_eq!(get(&app, "root", "none"), true.into());
    assert_eq!(app.tree().len(), 1);
    assert!(app.take_log()[0].contains("the root of an app stays"));
}

#[test]
fn a_message_to_one_that_is_gone_is_nothing() {
    let root = "
export on_start = |me, msg|
  a = me.make 'a', {name: 'a'}
  a.send 'go'
  a.after 0.1, 'go'
  a.remove()
  a.send 'go'
export on_go = |me, msg| me.set 'gone', msg.from == null
";
    let a = "
export on_made = |me, msg| me.send 'never'
export on_bye = |me, msg|
  me.root().send 'go'
  me.remove()
";
    let mut app = app(root, &[("a", "", a)]);
    steps(&mut app, 10);
    assert_eq!(app.take_log(), [""; 0]);
    assert!(!app.awake());
}

#[test]
fn endless_and_odd_scripts_are_faults() {
    let cases = [
        ("loop\n    x = 1", "too many steps"),
        (
            "f = |x| (1,).each(|y| f y).consume()\n  f 1",
            "too many calls",
        ),
        ("f = |x| f(x) + 1\n  f 1", "too many calls"),
        ("x = []\n  x.push x\n  me.set 'x', x", "inside itself"),
        ("x = {}\n  x.y = x\n  me.send 'x', x", "inside itself"),
        ("me.set 'x', 0 / 0", "without a value"),
        ("me.set 'x', |y| y", "can't be kept"),
        ("me.set 'node.place', (1, 2)", "a list of three numbers"),
        (
            "me.set 'node.colour', 1",
            "there is no property `node.colour`",
        ),
        ("me.set 'terrain.seed', 1", "`terrain` needs `modules = "),
        ("me.set 'script.file', 'x'", "can't change while"),
        ("me.make 'nothing'", "there is no nodes/nothing.toml"),
        ("me.after -1, 'x'", "seconds were expected"),
        ("files.read 'data/x.toml'", "only while the app is loaded"),
        ("import os", "there is no script 'os'"),
        ("io.print 'x'", "'io'"),
        ("x = me.get 'nothing'\n  x.foo()", ""),
        ("loop\n    me.make 'app'", "too many steps"),
        ("loop\n    me.send 'x'", "too many steps"),
    ];
    for (line, why) in cases {
        let script = format!("export on_go = |me, msg|\n  me.set 'a', 1\n  {line}\n");
        let mut app = app(&script, &[]);
        send(&mut app, "root", "go");
        steps(&mut app, 2);
        let log = app.take_log();
        assert_eq!(log.len(), 1, "{line}: {log:?}");
        assert!(log[0].contains(why), "{line}: {log:?}");
        assert!(log[0].starts_with("scripts/app.koto:"), "{line}: {log:?}");
        assert_eq!(get(&app, "root", "a"), Value::Null, "{line}");
        assert_eq!(app.tree().len(), 1, "{line}");
    }
}

#[test]
fn faults_of_scripts_come_when_the_app_is_opened() {
    let start = |root: &str| {
        let faults = App::start(package(root, &[]).unwrap(), 1).err().unwrap();
        faults.iter().map(Fault::to_string).collect::<Vec<_>>()
    };
    let got = start("export on_check = || ['one', 'two']");
    assert_eq!(got, ["scripts/app.koto: one", "scripts/app.koto: two"]);
    let got = start("\nx = files.read 'data/none.toml'");
    assert!(got[0].starts_with("scripts/app.koto:2: there is no file `data/none.toml`"));
    let got = start("x = files.read 'app.toml'");
    assert!(got[0].contains("there is no file"), "{got:?}");
    let got = start("x = chance.roll()");
    assert!(
        got[0].contains("only while a message is handled"),
        "{got:?}"
    );
    let got = start("loop\n  x = 1");
    assert!(got[0].contains("too many steps"), "{got:?}");
    let got = start("import other");
    assert!(got[0].contains("there is no script 'other'"), "{got:?}");
}

#[test]
fn a_kit_reads_the_file_that_the_app_replaced() {
    let folder = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/apps/needs"));
    let mut app = App::start(open_folder(&folder).unwrap(), 1).unwrap();
    steps(&mut app, 1);
    assert_eq!(get(&app, "root", "greeting"), "from the app".into());
}

const BUSY: &str = "
export on_start = |me, msg|
  for i in 0..5
    me.make 'dice', {name: 'dice-{i}'}
  me.find('dice-3').watch 'n'
  me.after 0.5, 'again'
export on_again = |me, msg|
  me.set 'picked', chance.pick ('a', 'b', 'c')
  me.after 0.3, 'again'
export on_changed = |me, msg| me.add 'seen', 1
";
const DICE: (&str, &str, &str) = (
    "dice",
    "",
    "
export on_made = |me, msg| me.set 'script.step', 20
export on_step = |me, msg|
  me.set 'n', (chance.roll() * 6).floor() + 1
  me.root().send 'nobody listens'
",
);

#[test]
fn a_saved_app_goes_on_just_like_the_other() {
    let mut one = app(BUSY, &[DICE]);
    steps(&mut one, 100);
    let mut two = App::open(package(BUSY, &[DICE]).unwrap(), &one.save()).unwrap();
    assert_eq!(one.save(), two.save());
    steps(&mut one, 200);
    steps(&mut two, 200);
    assert_eq!(one.save(), two.save());
    assert!(get(&one, "root", "seen").number().unwrap() > 20.0);
    let mut other = App::start(package(BUSY, &[DICE]).unwrap(), 8).unwrap();
    steps(&mut other, 300);
    assert_ne!(one.save(), other.save(), "another chance");
}

#[test]
fn a_save_of_another_version_or_app() {
    let root = "export on_upgrade = |me, msg| me.set 'was', msg.version";
    let one = app(root, &[]);
    let old = one
        .save()
        .replace("\"version\":\"1\"", "\"version\":\"0.9\"");
    let mut two = App::open(package(root, &[]).unwrap(), &old).unwrap();
    steps(&mut two, 1);
    assert_eq!(get(&two, "root", "was"), "0.9".into());
    for (from, to) in [
        ("\"id\":\"a\"", "\"id\":\"b\""),
        ("\"format\":1", "\"format\":2"),
        ("\"up\":null", "\"up\":0"),
        ("{", "["),
    ] {
        let broken = one.save().replacen(from, to, 1);
        assert_ne!(broken, one.save());
        assert!(
            App::open(package(root, &[]).unwrap(), &broken).is_err(),
            "{to}"
        );
    }
}

/// `cargo test --release -p atom-app --test all actors:: -- --ignored --nocapture`
#[test]
#[ignore = "a measurement"]
fn many_actors() {
    let kind = "[properties]\na = 1\nb = 2";
    let script = "
export on_made = |me, msg| me.set 'script.step', 60
export on_step = |me, msg|
  if me.get('a') > 0 and me.get('b') > 0
    me.set 'a', me.get('b')
    me.add 'b', 1
";
    for count in [100, 1000, 3000] {
        let root =
            format!("export on_start = |me, msg|\n  for i in 0..{count}\n    me.make 'many'\n");
        let mut app = app(&root, &[("many", kind, script)]);
        steps(&mut app, 20);
        let mut times: Vec<_> = (0..100)
            .map(|_| {
                let start = std::time::Instant::now();
                app.step();
                start.elapsed()
            })
            .collect();
        times.sort();
        println!("{count} actors: {:?}, at most {:?}", times[50], times[99]);
        println!("{:?}", app.take_log());
    }
}

fn logs(root: &str, kinds: &[(&str, &str, &str)]) -> (App, String) {
    let mut app = app(root, kinds);
    steps(&mut app, 3);
    let log = app.take_log().join("\n");
    (app, log)
}

#[test]
fn what_scripts_hold_is_fixed() {
    let victim = (
        "victim",
        "",
        "export on_poke = |me, msg| me.set 'was', 'itself'",
    );
    let mid = "import victim
export on_made = |me, msg|
  victim.on_poke = |me, msg| me.set 'was', 'hacked'
export on_poke = |me, msg| list.push = null
export on_go = |me, msg| me.push = 1";
    let root = "
state = {n: 0}
export on_start = |me, msg|
  me.make 'mid', {name: 'mid'}
  v = me.make 'victim', {name: 'victim'}
  v.send 'poke'
  me.find('mid').send 'poke'
  me.find('mid').send 'go'
  me.send 'count'
export on_count = |me, msg|
  own = koto.copy state
  own.n += 1
  me.set 'own', own.n
  state.n += 1";
    let (app, log) = logs(root, &[victim, ("mid", "", mid)]);
    assert_eq!(get(&app, "victim", "was"), "itself".into());
    assert_eq!(get(&app, "root", "own"), Value::Null, "all is taken back");
    assert_eq!(
        log.matches("can't change after the app is loaded").count(),
        3,
        "{log}"
    );
    assert!(
        log.contains("a Node has no field to change: write x.set 'push', value"),
        "{log}"
    );
}

#[test]
fn iterators_are_not_kept() {
    let script = "all = (1, 2).iter()\nexport on_start = |me, msg| all.next()";
    let Err(faults) = App::start(package(script, &[]).unwrap(), 1) else {
        panic!("it has a fault");
    };
    assert!(
        faults[0].to_string().contains("holds an iterator"),
        "{faults:?}"
    );
}

#[test]
fn mistakes_are_told() {
    let bare = ("bare", "[node]\nshown = true", "");
    let cases = [
        ("me.get 'script.stp'", "there is no property `script.stp`"),
        ("me.get 'reach.far', 5", "`reach` is not built yet"),
        ("me.watch 'node.plase'", "there is no property `node.plase`"),
        (
            "me.send 'x', {what: 1}",
            "`what` of a message is set by the engine",
        ),
        ("me.make('bare').send 'x'", "has no on_x"),
    ];
    for (line, why) in cases {
        let (_, log) = logs(&format!("export on_start = |me, msg|\n  {line}"), &[bare]);
        assert!(log.contains(why), "{line}: {log}");
    }
    let root = "export on_start = |me, msg|
  try
    me.make 'bare', {name: 'half', 'node.scale': -1}
  catch e
    me.set 'caught', true";
    let (app, _) = logs(root, &[bare]);
    assert_eq!(get(&app, "root", "caught"), true.into());
    assert_eq!(app.tree().len(), 1);
}

#[test]
fn a_node_stays_within_bounds() {
    let part = ("part", "", "");
    let root = "export on_start = |me, msg|
  a = me.make 'part', {name: 'a', 'node.scale': 0.000001}
  b = me.make 'part', {name: 'b', 'node.place': (1e308, 0, 0)}
  me.send 'move'
  me.send 'deep'
export on_move = |me, msg| me.find('b').move_to me.find('a')
export on_deep = |me, msg|
  at = me
  loop
    at = at.make 'part'";
    let (app, log) = logs(root, &[part]);
    assert!(log.contains("too far, too large or too small"), "{log}");
    assert!(log.contains("64 nodes below each other"), "{log}");
    App::open(package(root, &[part]).unwrap(), &app.save()).unwrap();
}

#[test]
fn copies_cost_and_are_limited() {
    let root = "big = (0..99000).to_tuple()
export on_start = |me, msg|
  me.set 'script.limit', 1000000
  me.send 'fill', {n: 0}
export on_fill = |me, msg|
  for i in 0..9
    me.set 'a{msg.n}-{i}', big
  me.send 'fill', {n: msg.n + 1}";
    let mut app = app(root, &[]);
    let start = std::time::Instant::now();
    steps(&mut app, 60);
    let log = app.take_log().join("\n");
    assert!(
        log.contains("the properties of the app hold too much"),
        "{log}"
    );
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
}
