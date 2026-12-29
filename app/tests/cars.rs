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

/// Making a car asks for what touches it before the step, and that must not keep others asleep.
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
