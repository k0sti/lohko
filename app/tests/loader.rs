use std::{fs, path::PathBuf};

use atom_app::{Fault, Files, Package, Value, open_folder};

fn apps(name: &str) -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/apps")).join(name)
}

fn files(folder: &str, texts: &[(&str, &str)]) -> Files {
    let texts = texts.iter().map(|(p, t)| (p.to_string(), t.to_string()));
    Files::from_texts(folder, texts).unwrap()
}

const APP: &str = "api = 1\nid = \"a\"\nname = \"A\"\nversion = \"1\"\n";

fn faults(result: Result<Package, Vec<Fault>>) -> Vec<String> {
    let Err(faults) = result else {
        panic!("it has faults");
    };
    faults.iter().map(Fault::to_string).collect()
}

#[test]
fn an_app_is_read() {
    let package = open_folder(&apps("lamp")).unwrap();
    assert_eq!(package.manifest.id, "lamp");
    assert_eq!(package.manifest.people, [1, 2]);
    assert_eq!(package.manifest.root, "app");
    assert_eq!(package.actions[0].hint, "Lamp on or off");
    let lamp = &package.kinds["app"].below[0];
    assert_eq!(lamp.name, "app/lamp");
    assert_eq!(lamp.properties["on"], Value::Flag(false));
    assert_eq!(lamp.properties["node.name"], "lamp".into());
}

#[test]
fn all_faults_come_at_once_with_their_lines() {
    let got = faults(open_folder(&apps("broken")));
    let expected = [
        "app.toml: `version` is missing",
        "app.toml: the kit `not-there` was not found beside the app",
        "app.toml:1: this version of the engine knows only `api = 1`",
        "app.toml:2: `id` has small letters, digits and hyphens, and at most 64 of them",
        "app.toml:3: `name` is text",
        "app.toml:4: there is no key `colour`",
        "app.toml:5: `people` is the fewest and the most, as [1, 4]",
        "app.toml:7: there is no module `warp` in this version of the engine",
        "nodes/app.toml:1: `place` belongs under a component or under [properties]",
        "nodes/app.toml:4: `node.place` is a list of three numbers, not a list",
        "nodes/app.toml:5: there is no property `node.colour`",
        "nodes/app.toml:7: `camera` is not built yet in this version of the engine",
        "nodes/app.toml:10: there is no component `wings`",
        "nodes/app.toml:14: there is no script `scripts/none.koto`",
        "nodes/app.toml:15: `script.step` is a number from 0 to 60, not 100",
        "nodes/app.toml:18: `node.name` belongs to the engine",
        "nodes/app.toml:21: `node.shown` is true or false, not text",
    ];
    for text in expected {
        assert!(got.iter().any(|g| g == text), "{text}\nin {got:#?}");
    }
    for file in [
        "nodes/torn.toml:1",
        "scripts/torn.koto:2",
        "data/torn.json:3",
    ] {
        assert!(
            got.iter().any(|g| g.starts_with(file)),
            "{file}\nin {got:#?}"
        );
    }
    assert_eq!(got.len(), expected.len() + 3, "{got:#?}");
}

#[test]
fn kits_are_found_and_the_app_goes_before_them() {
    let package = open_folder(&apps("needs")).unwrap();
    assert!(package.manifest.uses == ["test-kit"]);
    let app = |uses: &str| {
        let text = format!("{APP}uses = [{uses}]");
        files("a", &[("app.toml", &text), ("nodes/app.toml", "")])
    };
    let kit = |folder: &str, id: &str| {
        let text = APP.replace("\"a\"", &format!("\"{id}\""));
        files(folder, &[("share.toml", &text), ("data/x.toml", "")])
    };
    let got = faults(Package::load(
        app("'k'"),
        vec![kit("one", "k"), kit("two", "k")],
    ));
    assert_eq!(got, ["app.toml: there are two kits with the id `k`"]);
    let both = vec![kit("one", "k"), kit("two", "l")];
    let got = faults(Package::load(app("'k', 'l'"), both.clone()));
    assert_eq!(
        got,
        ["l/data/x.toml: is in `k` too, and only one can be used"]
    );
    let mut own = app("'k', 'l'");
    own.texts.insert("data/x.toml".into(), "a = 1".into());
    Package::load(own, both).unwrap();
}

#[test]
fn an_app_toml_of_kota_is_told_apart() {
    let text = "[app]\ntype = \"world\"\napi = \"kota:app@0.1.0\"\n";
    let got = faults(Package::load(files("a", &[("app.toml", text)]), vec![]));
    assert_eq!(got.len(), 1);
    assert!(got[0].contains("Kota"), "{got:?}");
    let got = faults(Package::load(files("a", &[]), vec![]));
    assert_eq!(got, ["app.toml: is not there"]);
}

#[test]
fn properties_with_dots_are_the_same_however_written() {
    let kind = "[properties]\nhull.metal = 3\n\"hull.wood\" = 4\nempty = {}\n";
    let texts = [("app.toml", APP), ("nodes/app.toml", kind)];
    let package = Package::load(files("a", &texts), vec![]).unwrap();
    let properties = &package.kinds["app"].properties;
    assert_eq!(properties["hull.metal"], 3.into());
    assert_eq!(properties["hull.wood"], 4.into());
    assert_eq!(properties["empty"], Value::Map(Default::default()));
}

#[test]
fn files_have_limits() {
    let big = "#".repeat((64 << 10) + 1);
    let texts = [("data/x.toml".to_string(), big)];
    let got = Files::from_texts("a", texts).unwrap_err();
    assert_eq!(got[0].file, "data/x.toml");
    let many = (0..129).map(|i| (format!("data/{i}.toml"), String::new()));
    assert!(Files::from_texts("a", many).is_err());
    let others = [
        ("README.md", "x"),
        ("secret/x.toml", "x"),
        ("data/.x.toml", "x"),
        ("data/x.png", "x"),
    ];
    assert!(files("a", &others).texts.is_empty());
}

#[cfg(unix)]
#[test]
fn links_are_not_followed() {
    let folder = std::env::temp_dir().join(format!("atom-app-links-{}", std::process::id()));
    fs::create_dir_all(folder.join("nodes")).unwrap();
    fs::create_dir_all(folder.join("data")).unwrap();
    fs::write(folder.join("app.toml"), APP).unwrap();
    fs::write(folder.join("nodes/app.toml"), "").unwrap();
    std::os::unix::fs::symlink(apps("kit/data/words.toml"), folder.join("data/x.toml")).unwrap();
    std::os::unix::fs::symlink(apps("kit/scripts"), folder.join("scripts")).unwrap();
    let found = Files::from_folder(&folder).unwrap();
    fs::remove_dir_all(&folder).unwrap();
    let names: Vec<_> = found.texts.keys().collect();
    assert_eq!(names, ["app.toml", "nodes/app.toml"]);
}

#[test]
fn faults_that_would_pass_in_silence_or_end_the_engine() {
    let brackets = format!("x = {}1{}", "(".repeat(20_000), ")".repeat(20_000));
    let nots = format!("x = {}true", "not ".repeat(15_000));
    let nested = format!("[properties]\nx = {}1{}", "[".repeat(40), "]".repeat(40));
    let good = "[script]\nfile = \"scripts/app.koto\"";
    let cases = [
        ("on_start = |me, msg| 1", good, "write `export on_start"),
        (
            brackets.as_str(),
            good,
            "scripts/app.koto:1: too much is within",
        ),
        (
            nots.as_str(),
            good,
            "scripts/app.koto:1: too much is within",
        ),
        (
            "x = 1",
            "[script]\nstep = 1",
            "nodes/app.toml:1: `script` needs a `file`",
        ),
        (
            "x = 1",
            nested.as_str(),
            "nodes/app.toml:2: the value has too many",
        ),
    ];
    for (script, node, why) in cases {
        let texts = [
            (
                "app.toml",
                "api = 1\nid = \"a\"\nname = \"A\"\nversion = \"1\"",
            ),
            ("nodes/app.toml", node),
            ("scripts/app.koto", script),
        ];
        let got = faults(Package::load(files("a", &texts), vec![]));
        assert!(got.iter().any(|g| g.contains(why)), "{why}: {got:?}");
    }
}

#[test]
fn a_kit_that_is_not_used_does_not_matter() {
    let app = files(
        "a",
        &[
            (
                "app.toml",
                "api = 1\nid = \"a\"\nname = \"A\"\nversion = \"1\"",
            ),
            ("nodes/app.toml", ""),
        ],
    );
    let other = files("other", &[("share.toml", "id = \"other\"")]);
    Package::load(app, vec![other]).unwrap();
}
