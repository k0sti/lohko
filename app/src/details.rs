//! The rules for the details of materials, from data/details.toml.

use std::collections::BTreeMap;

use lohko_models::{
    Axis,
    detail::{Chances, DEEPEST, Kind, LARGEST, Rule},
};

use crate::{blocks::Row, files::Fault, value::Value};

/// Of one rule.
const MOST_KINDS: usize = 64;

pub(crate) fn read(rows: Vec<Row>, all: &mut BTreeMap<String, Rule>, faults: &mut Vec<Fault>) {
    for row in rows {
        let odd = |(line, text): (Option<u32>, String)| Fault {
            file: row.file.clone(),
            line: line.or(row.line),
            text: format!("{}: {text}", row.name),
        };
        if all.contains_key(&row.name) {
            faults.push(odd((None, "there are two details with this name".into())));
            continue;
        }
        match rule(&row) {
            Ok(rule) => _ = all.insert(row.name.clone(), rule),
            Err(found) => faults.push(odd(found)),
        }
    }
}

fn rule(row: &Row) -> Result<Rule, (Option<u32>, String)> {
    let line = |key: &str| row.keys.get(key).and_then(|(line, _)| *line);
    let own = |key: &str| ["first", "along"].contains(&key);
    let mut names: Vec<&str> = row.keys.keys().map(String::as_str).collect();
    names.retain(|key| !own(key));
    let first = row.keys.get("first").and_then(|(_, v)| v.text());
    let Some(first) = first.and_then(|f| names.iter().position(|n| *n == f)) else {
        let text = "`first` names the kind that a block begins as";
        return Err((line("first"), text.into()));
    };
    names.swap(0, first);
    if names.len() > MOST_KINDS {
        return Err((None, format!("a detail can have {MOST_KINDS} kinds")));
    }
    let along = match row.keys.get("along").map(|(_, v)| v.text()) {
        None => None,
        Some(Some("x")) => Some(Axis::X),
        Some(Some("y")) => Some(Axis::Y),
        Some(Some("z")) => Some(Axis::Z),
        Some(_) => return Err((line("along"), "`along` is x, y or z".into())),
    };
    let kinds = names.iter().map(|name| {
        kind(&row.keys[*name].1, &names).map_err(|text| (line(name), format!("{name}: {text}")))
    });
    Ok(Rule {
        kinds: kinds.collect::<Result<_, _>>()?,
        along,
        from: LARGEST,
    })
}

fn kind(value: &Value, names: &[&str]) -> Result<Kind, String> {
    let Value::Map(map) = value else {
        return Err("a kind is a table, as { shade = 1, becomes = { rock = 1 } }".into());
    };
    let find = |name: &str| {
        let at = names.iter().position(|n| *n == name);
        at.ok_or_else(|| format!("there is no kind `{name}`"))
    };
    let chances = |value: &Value, key: &str| -> Result<Chances, String> {
        let expected = || format!("`{key}` is a table of whole numbers from 0 to 1000, not all 0");
        let Value::Map(map) = value else {
            return Err(expected());
        };
        let mut all = Vec::new();
        for (name, weight) in map {
            match weight {
                Value::Int(n) if (0..=1000).contains(n) => all.push((*n as u32, find(name)?)),
                _ => return Err(expected()),
            }
        }
        if all.iter().all(|(weight, _)| *weight == 0) {
            return Err(expected());
        }
        Ok(all)
    };
    let mut kind = Kind {
        shade: 1,
        ..Kind::default()
    };
    let (mut until, mut then) = (None, None);
    for (key, value) in map {
        match (key.as_str(), value) {
            ("shade", Value::Int(n)) if (0..4).contains(n) => kind.shade = *n as u8,
            ("shade", _) => return Err("`shade` is from 0, the lightest, to 3".into()),
            ("deep", Value::Int(n)) if (0..=DEEPEST.into()).contains(n) => kind.deep = *n as u8,
            ("deep", _) => return Err(format!("`deep` is from 0 to {DEEPEST} units")),
            ("becomes", value) => kind.becomes = chances(value, key)?,
            ("edge", value) => kind.edge = chances(value, key)?,
            ("parts", Value::List(list)) if list.len() == 8 => {
                let mut parts = [0; 8];
                for (to, value) in parts.iter_mut().zip(list) {
                    *to = find(value.text().ok_or("`parts` are names of kinds")?)?;
                }
                kind.parts = Some(parts);
            }
            ("parts", _) => return Err("`parts` is a list of eight".into()),
            ("frame", Value::Flag(flag)) => kind.frame = *flag,
            ("frame", _) => return Err("`frame` is true or false".into()),
            ("until", Value::Int(n)) if (1..=128).contains(n) && n.count_ones() == 1 => {
                until = Some(*n as i32);
            }
            ("until", _) => return Err("`until` is a power of two from 1 to 128, in units".into()),
            ("then", Value::Text(name)) => then = Some(find(name)?),
            _ => return Err(format!("`{key}` is not known here")),
        }
    }
    kind.until = match (until, then) {
        (Some(until), Some(then)) => Some((until, then)),
        (None, None) => None,
        _ => return Err("`until` and `then` go together".into()),
    };
    if kind.parts.is_some() && !(kind.becomes.is_empty() && kind.edge.is_empty()) {
        return Err("has `parts`, or `becomes` and `edge`, not both".into());
    }
    Ok(kind)
}
