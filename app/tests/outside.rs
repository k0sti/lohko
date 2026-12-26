//! Files of the person's own: only what they allow, and never past the folder.
#![cfg(not(target_arch = "wasm32"))]

use std::{fs, path::PathBuf};

use lohko_app::{Answer, App, Docs, Files, Package, Wish, open_folder, play};

fn checklist() -> Package {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/apps/checklist");
    open_folder(folder.as_ref()).unwrap()
}

/// A folder of its own for each test.
fn folder(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("lohko-docs-{}-{name}", std::process::id()));
    fs::create_dir_all(path.join("Lists")).unwrap();
    path
}

fn read(docs: &Docs, path: &str) -> Answer {
    docs.fulfil(&Wish::Read { path: path.into() })
}

#[test]
fn the_checklist_plays_its_tests() {
    let all = play(&checklist(), 1, &mut |_| {}).unwrap();
    let wrong: Vec<_> = all.iter().filter_map(|t| t.wrong.as_ref()).collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!(all.len(), 5);
}

#[test]
fn the_checklist_keeps_a_real_file() {
    let path = folder("real");
    let file = path.join("Lists/checklist.md");
    fs::write(&file, "- [ ] Bread\n").unwrap();
    let docs = Docs::new(&path).unwrap();
    let mut app = App::start(checklist(), 1).unwrap();
    let root = app.tree().root().unwrap();
    let go = |app: &mut App| {
        for _ in 0..10 {
            app.step();
            docs.tend(app);
        }
    };
    app.allow("Lists", true);
    go(&mut app);
    app.post(root, "new", [("title".into(), "Tea".into())]);
    go(&mut app);
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "- [ ] Bread\n- [ ] Tea\n"
    );
    // Opened from a save, it has to be allowed again.
    let mut app = App::open(checklist(), &app.save()).unwrap();
    app.post(root, "new", [("title".into(), "Jam".into())]);
    go(&mut app);
    assert!(!fs::read_to_string(&file).unwrap().contains("Jam"));
    fs::remove_dir_all(&path).unwrap();
}

#[test]
fn nothing_outside_the_folder_can_be_reached() {
    let path = folder("inside");
    let other = folder("other");
    fs::write(other.join("secret.md"), "secret").unwrap();
    std::os::unix::fs::symlink(&other, path.join("Lists/link")).unwrap();
    std::os::unix::fs::symlink(other.join("secret.md"), path.join("Lists/one.md")).unwrap();
    let docs = Docs::new(&path).unwrap();
    for at in [
        "Lists/link/secret.md",
        "Lists/one.md",
        "../x",
        "Lists/../../x",
        "/etc/passwd",
        "Lists/.hidden",
        "Lists\\x",
        "",
    ] {
        assert!(matches!(read(&docs, at), Answer::Refused(_)), "{at}");
    }
    let list = docs.fulfil(&Wish::List {
        folder: "Lists".into(),
    });
    assert_eq!(list, Answer::Listed { names: vec![] });
    fs::remove_dir_all(&path).unwrap();
    fs::remove_dir_all(&other).unwrap();
}

#[test]
fn a_file_is_written_only_over_the_version_that_was_read() {
    let path = folder("version");
    let docs = Docs::new(&path).unwrap();
    let write = |text: &str, version: Option<String>| {
        let (path, text) = ("Lists/deep/a.md".into(), text.into());
        docs.fulfil(&Wish::Write {
            path,
            text,
            version,
        })
    };
    let Answer::Written { version: first } = write("one", None) else {
        panic!("a new file");
    };
    assert!(matches!(write("two", None), Answer::Refused(_)));
    assert!(matches!(
        write("two", Some(first.clone())),
        Answer::Written { .. }
    ));
    assert!(matches!(write("three", Some(first)), Answer::Refused(_)));
    let Answer::Read { text, .. } = read(&docs, "Lists/deep/a.md") else {
        panic!("it can be read");
    };
    assert_eq!(text.as_deref(), Some("two"));
    fs::remove_dir_all(&path).unwrap();
}

#[test]
fn scripts_can_ask_only_for_what_app_toml_names() {
    let script = "export on_go = |me, msg|\n  docs.read msg.path\nexport on_refused = |me, msg|\n  me.set 'why', msg.why";
    let mut files = Files::from_texts("a", []).unwrap();
    let mut add = |path: &str, text: &str| files.texts.insert(path.into(), text.into());
    add(
        "app.toml",
        "api = 1\nid = 'a'\nname = 'A'\nversion = '1'\n[asks]\nread = ['Lists']",
    );
    add("nodes/app.toml", "[script]\nfile = 'scripts/app.koto'");
    add("scripts/app.koto", script);
    let mut app = App::start(Package::load(files, vec![]).unwrap(), 1).unwrap();
    let root = app.tree().root().unwrap();
    let mut go = |path: &str| {
        app.post(root, "go", [("path".into(), path.into())]);
        app.step();
        app.step();
        assert!(app.take_wishes().is_empty(), "{path}");
        let why = app.tree().get(root, "why").map(|w| format!("{w:?}"));
        (app.take_log().join("\n"), why.unwrap_or_default())
    };
    assert!(go("Pictures/a.png").0.contains("doesn't ask for"));
    assert!(go("Listsx/a").0.contains("doesn't ask for"));
    assert!(go("Lists/../b").0.contains("not a path"));
    assert!(go("Lists/a").1.contains("has not allowed `Lists`"));
}

#[test]
fn the_guide_robot_plays_its_tests() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/apps/guide");
    let all = play(&open_folder(folder.as_ref()).unwrap(), 1, &mut |_| {}).unwrap();
    let wrong: Vec<_> = all.iter().filter_map(|t| t.wrong.as_ref()).collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!(all.len(), 7);
}
