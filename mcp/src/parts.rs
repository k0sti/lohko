//! Structures from words: the parts of a `build`, and the blocks that they are.

use std::collections::BTreeMap;

use lohko_app::{App, Brick, Layer, Swatch, Value};
use serde_json::Value as Json;

use crate::{
    shapes::{self, Form, Style, Voxel},
    things::{self, MOST_THINGS, Put},
    tools::{knows, three},
    world::World,
};

pub const VOXELS: f64 = 32.0;
/// In one call.
pub const MOST_BLOCKS: usize = 100_000;
const MOST_PARTS: usize = 2_000;
const MOST_FAULTS: usize = 10;
/// A block of 1 m. Larger ones only come when asked for.
const METRE: u8 = 5;

pub fn metres(level: u8) -> f64 {
    f64::from(1u32 << level) / VOXELS
}

fn sizes(levels: &[u8]) -> String {
    let all: Vec<String> = levels.iter().map(|l| metres(*l).to_string()).collect();
    all.join(", ")
}

/// The blocks of all parts, in order: later ones count where they meet. And the things among them.
/// Every part is right, or nothing comes of it.
pub fn read(
    world: &World,
    layer: &Layer,
    parts: &Json,
    from: [f64; 3],
) -> Result<(Vec<Brick>, Vec<Put>), String> {
    let app = &world.app;
    let parts = parts.as_array().ok_or("`parts` must be a list")?;
    if parts.is_empty() || parts.len() > MOST_PARTS {
        return Err(format!("a build has 1 to {MOST_PARTS} parts"));
    }
    let swatches = app.swatches(layer);
    let (mut all, mut things, mut faults) = (Vec::new(), Vec::new(), Vec::new());
    for (i, part) in parts.iter().enumerate() {
        if part.get("shape").and_then(Json::as_str) == Some("thing") {
            match things::part(world, part, from) {
                Ok(_) if things.len() == MOST_THINGS => {
                    faults.push(format!(
                        "part {}: a build has at most {MOST_THINGS} things",
                        i + 1
                    ));
                }
                Ok(thing) => things.push(thing),
                Err(text) => faults.push(format!("part {}: {text}", i + 1)),
            }
            if faults.len() == MOST_FAULTS {
                break;
            }
            continue;
        }
        let left = MOST_BLOCKS - all.len();
        match one(app, layer, &swatches, part, from, left) {
            Ok(bricks) => all.extend(bricks),
            Err(text) => faults.push(format!("part {}: {text}", i + 1)),
        }
        if faults.len() == MOST_FAULTS {
            break;
        }
    }
    if !faults.is_empty() {
        return Err(format!("Nothing was built.\n{}", faults.join("\n")));
    }
    Ok((all, things))
}

fn value_of(json: &Json) -> Option<Value> {
    Some(match json {
        Json::Bool(flag) => Value::Flag(*flag),
        Json::Number(n) if n.is_i64() => Value::Int(n.as_i64()?),
        Json::Number(n) => Value::Float(n.as_f64()?),
        Json::String(text) => Value::Text(text.clone()),
        _ => return None,
    })
}

fn one(
    app: &App,
    layer: &Layer,
    swatches: &[Swatch],
    part: &Json,
    origin: [f64; 3],
    most: usize,
) -> Result<Vec<Brick>, String> {
    let text = |name: &str| part.get(name).and_then(Json::as_str);
    let shape = text("shape").ok_or("it needs a `shape`")?;
    let own: &[&str] = match shape {
        "blocks" => &["shape", "block", "size", "states", "at"],
        "line" => &["shape", "block", "size", "states", "from", "to"],
        _ => &["shape", "block", "size", "states", "from", "to", "style"],
    };
    knows(part, own).map_err(|e| format!("`{shape}`: {e}"))?;
    let block = text("block").ok_or("it needs a `block`")?;
    let place = |json: &Json| -> Result<[f64; 3], String> {
        let at = three(json)?;
        Ok(std::array::from_fn(|a| (at[a] + origin[a]) * VOXELS))
    };
    let corner = |name: &str| {
        let json = part.get(name).ok_or(format!("it needs `{name}`"))?;
        place(json).map_err(|e| format!("`{name}`: {e}"))
    };
    let points = match shape {
        "blocks" => {
            let all = part.get("at").and_then(Json::as_array);
            let all = all.ok_or("`blocks` needs `at`, a list of places")?;
            all.iter().map(place).collect::<Result<Vec<_>, _>>()?
        }
        _ => vec![corner("from")?, corner("to")?],
    };

    let empty = ["empty", "air"].contains(&block);
    let swatch = swatches.iter().find(|s| s.id == block);
    let swatch = swatch.or_else(|| swatches.iter().find(|s| s.name == block));
    let levels: Vec<u8> = match swatch {
        _ if empty => (layer.level..=METRE.max(layer.level)).collect(),
        Some(swatch) => swatch.levels.clone(),
        None => return Err(format!("there is no block `{block}`. `find` lists them")),
    };
    let level = match part.get("size") {
        Some(size) => {
            let size = size.as_f64().ok_or("`size` is a number, in metres")?;
            let level = levels.iter().find(|l| metres(**l) == size).copied();
            let there = || format!("`{block}` comes in sizes {} m", sizes(&levels));
            level.ok_or_else(there)?
        }
        None => {
            // The largest whose edges are where the corners are, so that walls can be thin.
            let fits = |level: &&u8| {
                let size = f64::from(1u32 << **level);
                let on = |v: &f64| (v / size - (v / size).round()).abs() < 1e-6;
                **level <= METRE && points.iter().flatten().all(on)
            };
            let one = levels.iter().filter(fits).max();
            *one.or(levels.iter().min()).ok_or("it has no size")?
        }
    };
    let mut states = BTreeMap::new();
    if let Some(json) = part.get("states") {
        for (name, value) in json.as_object().ok_or("`states` is an object")? {
            let value = value_of(value).ok_or(format!("the state `{name}` has no such value"))?;
            states.insert(name.clone(), value);
        }
    }
    let number = match swatch {
        _ if empty => 0,
        Some(swatch) => app
            .number(layer, &swatch.id, level, &states)
            .ok_or_else(|| format!("`{block}` has no such states"))?,
        None => unreachable!("it was found"),
    };

    let size = f64::from(1u32 << level);
    // The cell that a point is in.
    let cell = |at: &[f64; 3]| at.map(|v| ((v / size).floor() as i32) << level);
    let many =
        || format!("a build has at most {MOST_BLOCKS} blocks. Use larger ones, or two calls");
    let cells: Vec<Voxel> = match shape {
        "blocks" => points.iter().map(cell).collect(),
        "line" => shapes::line(cell(&points[0]), cell(&points[1]), level),
        _ => {
            let form = Form::ALL.iter().find(|(_, n)| *n == shape);
            let (form, _) = form.ok_or_else(|| format!("there is no shape `{shape}`"))?;
            let style = part.get("style").map_or(Some("filled"), Json::as_str);
            let style = Style::ALL.iter().find(|(_, n)| Some(*n) == style);
            let (style, _) = style.ok_or("`style` is filled, hollow, walls or edges")?;
            let round = |v: f64| ((v / size).round() as i32) << level;
            let [a, b] = [points[0], points[1]].map(|p| p.map(round));
            let low: Voxel = std::array::from_fn(|i| a[i].min(b[i]));
            let high = std::array::from_fn(|i| a[i].max(b[i]).max(low[i] + (1 << level)));
            shapes::cells(*form, *style, [low, high], level, most).ok_or_else(many)?
        }
    };
    if cells.len() > most {
        return Err(many());
    }
    let brick = |at| Brick { level, at, number };
    Ok(cells.into_iter().map(brick).collect())
}
