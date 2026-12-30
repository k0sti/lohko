//! Cars on four tyres, and lines through the world.

use std::path::PathBuf;

use lohko_app::{App, Fault, Files, Package, open_files, play};

fn files() -> Files {
    let folder = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/apps/road"));
    open_files(&folder).unwrap().0
}

fn faults(change: impl Fn(&mut Files)) -> Vec<Fault> {
    let mut files = files();
    change(&mut files);
    Package::load(files, Vec::new()).err().unwrap_or_default()
}

fn swap(files: &mut Files, path: &str, old: &str, new: &str) {
    let text = files.texts.get_mut(path).unwrap();
    assert!(text.contains(old), "{old}");
    *text = text.replace(old, new);
}

#[test]
fn cars_drive_as_in_holodeck() {
    let package = Package::load(files(), Vec::new()).unwrap();
    let all = play(&package, 1, &mut |_| {}).unwrap();
    let wrong: Vec<_> = all.iter().filter_map(|t| t.wrong.as_ref()).collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(all.len() >= 8);
}

#[test]
fn faults_of_a_car_are_told_with_their_line() {
    let car = "data/cars/coupe.toml";
    let all = faults(|f| swap(f, car, "mass_kg = 1250", "mass_kg = 0"));
    let named = |f: &Fault| f.file == car && f.line == Some(5) && f.text.contains("positive");
    assert!(all.iter().any(named), "{all:?}");
    let all = faults(|f| swap(f, car, "mass_kg = 1250", "mass_kg = 1250\nwings = 2"));
    let named = |f: &Fault| f.file == car && f.line == Some(6) && f.text.contains("wings");
    assert!(all.iter().any(named), "{all:?}");
}

#[test]
fn a_car_needs_its_module_and_its_sheet() {
    let told = |all: Vec<Fault>, what: &str| {
        assert!(all.iter().any(|f| f.text.contains(what)), "{all:?}");
    };
    let all = faults(|f| swap(f, "app.toml", "modules = [\"cars\"]", ""));
    told(all, "needs `modules");
    let all = faults(|f| swap(f, "nodes/car.toml", "\"coupe\"", "\"van\""));
    told(all, "data/cars/van.toml");
    let all = faults(|f| swap(f, "app.toml", "[\"cars\"]", "[\"boats\"]"));
    told(all, "`boats`");
}

#[test]
fn what_moved_in_a_save_goes_on_without_anyone_pressing_anything() {
    let package = Package::load(files(), Vec::new()).unwrap();
    let mut app = App::start(package.clone(), 1).unwrap();
    let root = app.tree().root().unwrap();
    let with = [
        ("name", "car".into()),
        ("at", [0.0, 5.0, 0.0].into()),
        ("turn", [0.0; 3].into()),
    ];
    app.post(root, "car", with.map(|(k, v)| (k.to_owned(), v)));
    for _ in 0..20 {
        app.step();
    }
    let mut app = App::open(package, &app.save()).unwrap();
    assert!(app.awake());
    let car = app.tree().find(root, "car").unwrap();
    let high = app.place(car).at[1];
    for _ in 0..20 {
        app.step();
    }
    assert!(app.place(car).at[1] < high - 0.5);
}

/// What is made in a step must not keep others asleep.
#[test]
fn what_is_put_into_the_air_as_a_car_is_made_falls_at_once() {
    let mut files = files();
    let nodes = files.texts.get_mut("nodes/app.toml").unwrap();
    *nodes += "\n[child.crate]\nnode.place = [9, 0, 0]\nbody.kind = 'moving'\nshape.form = 'box'\nshape.size = [1, 1, 1]\n";
    let script = files.texts.get_mut("scripts/app.koto").unwrap();
    *script += "\nexport on_lift = |me, msg|\n  me.find('crate').set 'node.place', (9, 5, 0)\n  me.make 'car', {name: 'car'}\n";
    let mut app = App::start(Package::load(files, Vec::new()).unwrap(), 1).unwrap();
    let root = app.tree().root().unwrap();
    for _ in 0..180 {
        app.step();
    }
    app.post(root, "lift", []);
    for _ in 0..20 {
        app.step();
    }
    let found = app.tree().find(root, "crate").unwrap();
    let high = app.place(found).at[1];
    assert!((4.0..4.8).contains(&high), "it is at {high}");
}

/// Land is made solid where something moves, and what is far away is dropped when there is much of
/// it. What sleeps on the land that stays has nothing to do with that.
#[test]
fn land_that_is_dropped_wakes_nothing() {
    let mut files = files();
    swap(
        &mut files,
        "app.toml",
        "[\"cars\"]",
        "[\"cars\", \"terrain\"]",
    );
    let nodes = files.texts.get_mut("nodes/app.toml").unwrap();
    *nodes += "\n[cells]\nsize = 0.5\n[terrain]\nseed = 6\ntrees = 0\n";
    let script = files.texts.get_mut("scripts/app.koto").unwrap();
    *script += "
height = |x, z|
  met = space.ray (x, 900, z), (0, -1, 0), 2000
  met.place[1]
crate = {'body.kind': 'moving', 'shape.form': 'box', 'shape.size': (1, 1, 1)}
over = |x, z, far| (x - 500, height(x - 500, z) + far, z)
export on_lay = |me, msg|
  me.make 'car', {name: 'car', 'node.place': over(0, 0, 2)}
  for i in 0..5
    lies = me.make 'crate', crate
    lies.set 'node.place', over(i * 3, 20, 0.6)
  me.make 'crate', crate + {name: 'goer', 'node.place': over(0, 60, 1)}
export on_goes = |me, msg|
  me.find('goer').set 'node.place', over(msg.x, 60, 0.6)
";
    files.texts.insert("nodes/crate.toml".into(), String::new());
    let package = Package::load(files, Vec::new()).unwrap_or_else(|f| panic!("{f:?}"));
    let mut app = App::start(package, 1).unwrap();
    let root = app.tree().root().unwrap();
    app.post(root, "lay", []);
    // Some slide down a slope first.
    for _ in 0..1800 {
        app.step();
    }
    assert_eq!(app.take_log(), Vec::<String>::new());
    assert_eq!(app.moving(), 0, "all sleeps at first");
    for i in 0..900i64 {
        app.post(root, "goes", [("x".to_owned(), (i * 12).into())]);
        app.step();
        // The step after, in which nothing new has to be made.
        app.step();
        assert!(app.moving() <= 1, "{} move at {i}", app.moving());
    }
    assert_eq!(app.take_log(), Vec::<String>::new());
}

/// Where cars are, what is made on something else is held by it also when that has fallen asleep.
#[test]
fn what_is_made_on_a_table_stays_on_it() {
    let mut files = files();
    let script = files.texts.get_mut("scripts/app.koto").unwrap();
    *script += "
thing = {'body.kind': 'moving', 'shape.form': 'box'}
export on_lay = |me, msg|
  me.make 'car', {name: 'car', 'node.place': (0, 2, 0)}
export on_table = |me, msg|
  me.make 'crate', thing + {name: 'table', 'node.place': (20, 0.52, 0), 'shape.size': (2, 1, 2)}
  me.make 'crate', thing + {name: 'lamp', 'node.place': (20, 1.265, 0), 'shape.size': (0.5, 0.5, 0.5)}
export on_push = |me, msg|
  me.find('lamp').set 'body.speed', (0.5, 0, 0)
";
    files.texts.insert("nodes/crate.toml".into(), String::new());
    let package = Package::load(files, Vec::new()).unwrap_or_else(|f| panic!("{f:?}"));
    let mut app = App::start(package, 1).unwrap();
    let root = app.tree().root().unwrap();
    app.post(root, "lay", []);
    app.step();
    app.post(root, "table", []);
    for _ in 0..600 {
        app.step();
    }
    assert_eq!(app.take_log(), Vec::<String>::new());
    assert_eq!(app.moving(), 0, "all sleeps");
    let lamp = app.tree().find(root, "lamp").unwrap();
    let was = app.place(lamp).at;
    app.post(root, "push", []);
    for _ in 0..120 {
        app.step();
    }
    let now = app.place(lamp).at;
    assert!((now[1] - was[1]).abs() < 0.02, "{was:?} {now:?}");
    assert!(now[0] > was[0], "{was:?} {now:?}");
}
