//! The apps that live in Kota and not here: they play their own tests, and nothing of theirs is
//! in the engine. `LOHKO_APPS` is their folder. Without it these tests are left out, and say so.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use lohko_app::{Package, open_files, play};

fn apps() -> Option<PathBuf> {
    let folder = std::env::var_os("LOHKO_APPS").map(PathBuf::from);
    if folder.is_none() {
        eprintln!("left out: LOHKO_APPS is not set");
    }
    folder
}

fn inside(folder: &Path) -> Vec<PathBuf> {
    let all = fs::read_dir(folder).unwrap_or_else(|e| panic!("{}: {e}", folder.display()));
    let mut all: Vec<_> = all.map(|f| f.unwrap().path()).collect();
    all.sort();
    all
}

#[test]
fn all_apps_play_their_own_tests() {
    let Some(folder) = apps() else { return };
    let mut count = 0;
    for app in inside(&folder) {
        if !app.join("app.toml").exists() {
            continue;
        }
        let (own, kits) = open_files(&app).unwrap();
        let package = Package::load(own, kits).unwrap_or_else(|f| panic!("{f:#?}"));
        let all = play(&package, 1, &mut |_| {}).unwrap_or_else(|f| panic!("{f:#?}"));
        let wrong: Vec<_> = (all.iter())
            .filter_map(|t| Some((&t.name, t.wrong.as_ref()?)))
            .collect();
        assert!(wrong.is_empty(), "{}: {wrong:#?}", app.display());
        count += all.len();
    }
    assert!(count > 0, "no app has tests");
}

/// The engine's own words that happen to be ids in these apps too: groups of the files, a
/// component, a shape, joints, a colour of the style, a pattern of the materials, a number of a
/// shader, and what a test in `tree.rs` calls its nodes.
const COMMON: &[&str] = &[
    "ball",
    "brick",
    "camera",
    "hinge",
    "lamp",
    "lens",
    "materials",
    "of",
    "parts",
    "radio",
    "screen",
    "start",
];

fn rust(folder: &Path, to: &mut Vec<PathBuf>) {
    for path in inside(folder) {
        if path.is_dir() {
            rust(&path, to);
        } else if path.extension().is_some_and(|e| e == "rs") {
            to.push(path);
        }
    }
}

/// All keys of tables whose values are tables: these are the ids of things.
fn ids(value: &serde_json::Value, to: &mut BTreeSet<String>) {
    if let Some(map) = value.as_object() {
        for (key, inner) in map {
            if inner.is_object() {
                to.insert(key.clone());
            }
            ids(inner, to);
        }
    }
}

#[test]
fn the_engine_knows_nothing_of_the_apps() {
    let Some(folder) = apps() else { return };
    let mut all = BTreeSet::new();
    for path in ["atom-crafting/data/tree.json", "home-ship/data/world.json"] {
        let text = fs::read_to_string(folder.join(path)).unwrap();
        ids(&serde_json::from_str(&text).unwrap(), &mut all);
    }
    assert!(all.len() > 100, "{all:?}");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    for part in [
        "app/src",
        "models/src",
        "render/src",
        "sound/src",
        "player/src",
    ] {
        rust(&root.join(part), &mut files);
    }
    let mut found = Vec::new();
    for file in files {
        for (row, line) in fs::read_to_string(&file).unwrap().lines().enumerate() {
            // The terrain has names of its own for what land is made of.
            if file.ends_with("app/src/land.rs") && line.contains(", natural::") {
                continue;
            }
            for word in line.split('"').skip(1).step_by(2) {
                if all.contains(word) && !COMMON.contains(&word) {
                    found.push(format!("{}:{}: {word}", file.display(), row + 1));
                }
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}
