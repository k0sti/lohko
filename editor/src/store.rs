//! Structures and worlds in the folders of the person.

use std::{
    fs,
    path::{Path, PathBuf},
};

use lohko_app::{App, Brick, Layer, Value};
use serde_json::{Value as Json, json};

use crate::clip::{Clip, States};

const FORMAT: u32 = 1;
/// How a structure begins as text.
pub const BEGINS: &str = "{\"lohko-structure\"";

/// Something to write a file name with, from what a person has written.
pub fn plain(name: &str) -> String {
    let fits = |c: char| {
        if c.is_alphanumeric() || " -_".contains(c) {
            c
        } else {
            '-'
        }
    };
    let name: String = name.trim().chars().take(60).map(fits).collect();
    let name = name.trim_matches([' ', '-']).to_owned();
    if name.is_empty() {
        "Unnamed".into()
    } else {
        name
    }
}

/// The JSON files in a folder, the newest first, by their names.
pub fn list(folder: &Path) -> Vec<(String, PathBuf)> {
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    let files = files.map(|f| f.path());
    let mut all: Vec<_> = files
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .filter_map(|path| {
            let name = path.file_stem()?.to_str()?.to_owned();
            let when = fs::metadata(&path).and_then(|m| m.modified()).ok()?;
            Some((when, name, path))
        })
        .collect();
    all.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    all.into_iter()
        .map(|(_, name, path)| (name, path))
        .collect()
}

fn json_of(value: &Value) -> Option<Json> {
    Some(match value {
        Value::Flag(flag) => json!(flag),
        Value::Int(n) => json!(n),
        Value::Float(n) => json!(n),
        Value::Text(text) => json!(text),
        _ => return None,
    })
}

fn value_of(json: &Json) -> Option<Value> {
    Some(match json {
        Json::Bool(flag) => Value::Flag(*flag),
        Json::Number(n) => match n.as_i64() {
            Some(n) => Value::Int(n),
            None => Value::Float(n.as_f64()?),
        },
        Json::String(text) => Value::Text(text.clone()),
        _ => return None,
    })
}

/// A structure as text, with the names of its blocks, so that other versions and other apps that
/// have them can use it.
pub fn write(app: &App, clip: &Clip) -> String {
    let mut kinds: Vec<(u16, u8)> = clip.bricks.iter().map(|b| (b.number, b.level)).collect();
    kinds.sort_unstable();
    kinds.dedup();
    let named = kinds.iter().map(|(number, level)| {
        let (id, states) = app.named(*number).unwrap_or_default();
        let states = states
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), json_of(v)?)));
        let states: serde_json::Map<String, Json> = states.collect();
        json!({ "block": id, "level": level, "states": states })
    });
    let bricks = clip.bricks.iter().map(|b| {
        let kind = kinds.binary_search(&(b.number, b.level)).unwrap_or(0);
        json!([kind, b.at[0], b.at[1], b.at[2]])
    });
    json!({
        "lohko-structure": FORMAT,
        "size": clip.size,
        "blocks": named.collect::<Vec<_>>(),
        "at": bricks.collect::<Vec<_>>(),
    })
    .to_string()
}

/// Also how many blocks are left out, as the app doesn't have them.
pub fn read(app: &App, layer: &Layer, text: &str, most: usize) -> Result<(Clip, usize), String> {
    let all: Json = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if all.get("lohko-structure").and_then(Json::as_u64) != Some(u64::from(FORMAT)) {
        return Err("this is no structure of this version".into());
    }
    let list = |name: &str| {
        all.get(name)
            .and_then(Json::as_array)
            .ok_or("it is not whole")
    };
    let kinds = list("blocks")?.iter().map(|kind| {
        let id = kind.get("block")?.as_str()?;
        let level = u8::try_from(kind.get("level")?.as_u64()?).ok()?;
        let states = kind.get("states").and_then(Json::as_object);
        let states: States = states
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| Some((k.clone(), value_of(v)?)))
            .collect();
        let number = app.number(layer, id, level, &states)?;
        Some((level, number))
    });
    let kinds: Vec<Option<(u8, u16)>> = kinds.collect();
    let (mut bricks, mut missing) = (Vec::new(), 0);
    for row in list("at")? {
        let row: Option<Vec<i64>> = row
            .as_array()
            .and_then(|r| r.iter().map(Json::as_i64).collect());
        let Some([kind, x, y, z]) = row.as_deref() else {
            return Err("it is not whole".into());
        };
        let at = [*x, *y, *z];
        if at.iter().any(|v| !(0..1 << 20).contains(v)) || bricks.len() >= most {
            return Err("it is too large".into());
        }
        let kind = usize::try_from(*kind).ok().and_then(|k| kinds.get(k));
        match kind.copied().flatten() {
            Some((level, number)) => bricks.push(Brick {
                level,
                at: at.map(|v| v as i32),
                number,
            }),
            None => missing += 1,
        }
    }
    let (clip, _) = Clip::of(bricks).ok_or("this app has none of its blocks")?;
    Ok((clip, missing))
}

/// Never half of it.
pub fn keep(file: &Path, text: &str) -> Result<(), String> {
    let say = |e: std::io::Error| format!("{}: {e}", file.display());
    fs::create_dir_all(file.parent().ok_or("it has no folder")?).map_err(say)?;
    let new = file.with_extension("new");
    fs::write(&new, text).map_err(say)?;
    fs::rename(&new, file).map_err(say)
}
