//! What several of these tests need.

use std::path::PathBuf;

use lohko_app::{App, Files, Id, Value};

/// One of the apps in `apps`.
pub fn folder(name: &str) -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/apps")).join(name)
}

/// The files of an app, with some of them written anew.
pub fn changed(app: &str, changes: &[(&str, &str)]) -> Files {
    let mut files = Files::from_folder(&folder(app)).unwrap();
    for (path, text) in changes {
        files.texts.insert(path.to_string(), text.to_string());
    }
    files
}

pub fn root(app: &App) -> Id {
    app.tree().root().unwrap()
}

/// A property of the node with this name, or of the root if it has none.
pub fn get(app: &App, name: &str, property: &str) -> Value {
    let tree = app.tree();
    let root = tree.root().unwrap();
    let id = if name.is_empty() {
        root
    } else {
        tree.find(root, name).unwrap()
    };
    tree.get(id, property).cloned().unwrap_or(Value::Null)
}
