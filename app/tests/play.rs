//! Tests that an app brings itself, and what it is seen through.

use std::path::PathBuf;

use atom_app::{App, Fault, Package, open_files, play};

fn folder(name: &str) -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/apps")).join(name)
}

fn package(test: Option<&str>) -> Package {
    let (mut app, kits) = open_files(&folder("range")).unwrap();
    if let Some(test) = test {
        app.texts.retain(|path, _| !path.starts_with("tests/"));
        app.texts.insert("tests/one.koto".into(), test.into());
    }
    Package::load(app, kits).unwrap_or_else(|f| panic!("{f:?}"))
}

/// Why each test went wrong, if it did.
fn played(test: &str) -> Vec<Option<String>> {
    let all = play(&package(Some(test)), 1, &mut |_| {});
    let all = all.unwrap_or_else(|f| panic!("{f:?}"));
    all.into_iter().map(|t| t.wrong).collect()
}

#[test]
fn an_app_plays_its_own_tests() {
    let all = play(&package(None), 1, &mut |_| {}).unwrap();
    let wrong: Vec<_> = all.iter().filter_map(|t| t.wrong.as_ref()).collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(all.len() >= 10);
}

#[test]
fn a_test_that_fails_says_where_and_what_was_logged() {
    let all = played(
        "export test_a = |app|
  app.send app.root(), 'nothing'
  assert_eq 1, 2
export test_b = |app| 1
export help = |app| throw 'nobody calls it'",
    );
    let [Some(why), None] = &all[..] else {
        panic!("{all:?}");
    };
    assert!(why.contains("tests/one.koto") && why.contains('3'), "{why}");
}

#[test]
fn a_test_waits_a_day_at_once_while_nothing_happens() {
    let all = played(
        "export test_a = |app|
  for _ in 0..24
    app.wait 3600",
    );
    assert_eq!(all, [None]);
}

#[test]
fn each_test_gets_a_new_app_and_enough_time() {
    let all = played(
        "export test_a = |app|
  app.send app.root(), 'hole', {at: (0, 0, 0)}
  for i in 0..300000
    x = i
  app.wait 2
export test_b = |app|
  app.send app.root(), 'look', {start: (0.1, 5, 0.1), along: (0, -1, 0), far: 9, without: null}
  assert_ne app.root().get('met'), null",
    );
    assert_eq!(all, [None, None]);
}

#[test]
fn a_test_can_look_but_not_touch() {
    let all = played("export test_a = |app| app.root().set 'met', 1");
    assert!(all[0].is_some());
}

#[test]
fn a_file_that_does_not_run_is_told() {
    let all = play(&package(Some("x = nothing_like_it")), 1, &mut |_| {});
    let faults: Vec<String> = all.err().unwrap().iter().map(Fault::to_string).collect();
    assert!(faults[0].contains("tests/one.koto"), "{faults:?}");
}

#[test]
fn a_camera_is_checked() {
    for (line, part) in [
        ("camera.fov = 400", "170"),
        ("camera.part = [0.5, 0, 0.6, 1]", "four numbers"),
        ("camera.lens = 1", "camera.lens"),
    ] {
        let (mut app, kits) = open_files(&folder("range")).unwrap();
        let node = app.texts.get_mut("nodes/person.toml").unwrap();
        *node = node.replace("camera.fov = 70", line);
        let faults = Package::load(app, kits).err();
        let faults = faults.or_else(|| App::start(package(None), 1).err());
        let faults = format!("{:?}", faults.expect(line));
        assert!(faults.contains(part), "{faults}");
    }
}
