//! Structures from words: what a model is told of the world, and what is built of its answer.

use std::collections::{BTreeMap, HashMap, HashSet};

use lohko_app::{App, Brick, Layer, Swatch, Value};
use serde_json::Value as Json;

use crate::{
    clip::{Clip, States},
    levels,
    shapes::{self, Form, Style, Voxel},
};

/// Units to each side of 0.
const FAR: i64 = 256;
const MOST_PARTS: usize = 2000;
const MOST_NAMED: usize = 250;

/// What the model must know.
pub fn about(swatches: &[Swatch], unit: u8, room: Option<Voxel>, moves: bool) -> String {
    let mut blocks = String::new();
    for swatch in swatches.iter().take(MOST_NAMED) {
        let [r, g, b] = swatch.colour;
        blocks += &format!("- `{}`: #{r:02x}{g:02x}{b:02x}", swatch.id);
        if swatch.clear > 0.0 {
            blocks += ", see-through";
        }
        if swatch.glows {
            blocks += ", glows";
        }
        if swatch.model {
            blocks += ", a thing with its own shape";
        }
        for (name, values) in &swatch.states {
            let all: Vec<String> = values.iter().take(16).map(crate::text_of).collect();
            blocks += &format!(", state `{name}`: {}", all.join(" | "));
        }
        blocks += "\n";
    }
    let room = match room {
        Some([x, y, z]) => format!(
            "It must fit in a space of {x} x {y} x {z} units (x, y, z), so all coordinates are \
             from 0 up to these numbers. Use the space well."
        ),
        None => "Choose a size that suits it, most often 5 to 40 units to a side.".into(),
    };
    let moves = if moves {
        "\nThe person may ask you to change what you built before. Then give the whole structure \
         again, with the changes."
    } else {
        ""
    };
    format!(
        "You build structures in a world of blocks, for an editor. You answer with one JSON object \
         and nothing else, without a code fence.\n\n\
         {{\"name\": \"Short name\", \"parts\": [...]}}\n\n\
         A part is one of these:\n\
         {{\"shape\": \"box\", \"from\": [x, y, z], \"to\": [x, y, z], \"block\": \"id\", \"style\": \"filled\"}}\n\
         {{\"shape\": \"line\", \"from\": [x, y, z], \"to\": [x, y, z], \"block\": \"id\"}}\n\
         {{\"shape\": \"blocks\", \"at\": [[x, y, z], ...], \"block\": \"id\"}}\n\n\
         `shape` is box, ball, cylinder, cone or pyramid, which fill the space between the two \
         corners, or line or blocks. Both corners are in it: from [0, 0, 0] to [2, 0, 0] is three \
         blocks. Cylinders, cones and pyramids stand upright. `style` is filled, hollow (all \
         sides), walls (sides without floor and ceiling) or edges. A part can have \
         \"states\": {{\"name\": value}} for blocks that have states.\n\n\
         Later parts replace earlier ones where they meet. The block `empty` takes away: use it \
         for doors, windows and rooms. Coordinates are whole numbers. One unit is {}. y is up, x \
         is east and z is south, so the front of a building is towards +z. The ground is just \
         below y = 0. {room}{moves}\n\n\
         Build it as a good builder would: with clear proportions, a plinth or a base, details \
         where the eye goes, a roof with eaves, several materials that go together, and things \
         that are attached and not floating. People are about {:.0} units tall, and must fit \
         through doors.\n\n\
         The blocks there are:\n{blocks}",
        levels::name(unit),
        (1.8 / levels::metres(unit)).ceil(),
    )
}

fn three(value: Option<&Json>) -> Option<[i64; 3]> {
    let list = value?.as_array()?;
    let [x, y, z] = list.as_slice() else {
        return None;
    };
    let whole = |v: &Json| {
        let n = v.as_f64()?.round() as i64;
        (-FAR..=FAR).contains(&n).then_some(n)
    };
    Some([whole(x)?, whole(y)?, whole(z)?])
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

/// The structure in an answer, its name, and how many of its parts could not be built.
pub fn read(
    app: &App,
    layer: &Layer,
    swatches: &[Swatch],
    unit: u8,
    answer: &str,
    most: usize,
) -> Result<(String, Clip, usize), String> {
    // It may say something before and after it all the same.
    let ends = answer.find('{').zip(answer.rfind('}'));
    let text = ends.and_then(|(from, to)| answer.get(from..=to));
    let text = text.ok_or("the answer has no structure in it")?;
    let all: Json = serde_json::from_str(text)
        .map_err(|e| format!("the answer is not whole: {e}. Try something smaller"))?;
    let name = all
        .get("name")
        .and_then(Json::as_str)
        .unwrap_or("Structure");
    let parts = all.get("parts").and_then(Json::as_array);
    let parts = parts.ok_or("the answer has no parts")?;
    if parts.len() > MOST_PARTS {
        return Err("the answer has too many parts".into());
    }
    // By their cells of the smallest size, so that later ones count.
    let mut built: HashMap<(u8, Voxel), u16> = HashMap::new();
    let mut wrong = 0;
    for part in parts {
        let done = one(app, layer, swatches, unit, part, most);
        let Some((level, number, cells)) = done else {
            wrong += 1;
            continue;
        };
        // Blocks of other sizes that these touch give way.
        let mut taken: HashMap<u8, HashSet<Voxel>> = HashMap::new();
        built.retain(|(own, low), _| {
            if *own == level {
                return true;
            }
            let size = level.max(*own);
            let taken = taken.entry(size).or_insert_with(|| {
                let at = |at: &Voxel| shapes::corner(*at, size);
                cells.iter().map(at).collect()
            });
            !taken.contains(&shapes::corner(*low, size))
        });
        for at in cells {
            match number {
                0 => _ = built.remove(&(level, at)),
                number => _ = built.insert((level, at), number),
            }
        }
        if built.len() > most {
            return Err("the structure is too large".into());
        }
    }
    let bricks = built
        .into_iter()
        .map(|((level, at), number)| Brick { level, at, number });
    let mut bricks: Vec<Brick> = bricks.collect();
    bricks.sort_unstable();
    let (clip, _) = Clip::of(bricks).ok_or("there is nothing in the structure")?;
    Ok((name.chars().take(60).collect(), clip, wrong))
}

fn one(
    app: &App,
    layer: &Layer,
    swatches: &[Swatch],
    unit: u8,
    part: &Json,
    most: usize,
) -> Option<(u8, u16, Vec<Voxel>)> {
    let block = part.get("block")?.as_str()?;
    let (level, number) = if ["empty", "air"].contains(&block) {
        (unit, 0)
    } else {
        let named = |s: &&Swatch| s.id == block || s.name == block;
        let swatch = swatches.iter().find(named)?;
        let level = levels::fitting(&swatch.levels, unit)?;
        let states = part.get("states").and_then(Json::as_object);
        let states: States = states
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| Some((k.clone(), value_of(v)?)))
            .collect();
        let whole = app.number(layer, &swatch.id, level, &states);
        // Rather without its states than not at all.
        let plain = || app.number(layer, &swatch.id, level, &BTreeMap::new());
        (level, whole.or_else(plain)?)
    };
    let to_voxels = |v: [i64; 3]| v.map(|v| (v as i32) << unit);
    let small = |at: Voxel| {
        let end = at.map(|v| v + (1 << unit.max(level)));
        shapes::cells(Form::Box, Style::Filled, [at, end], level, most)
    };
    let shape = part.get("shape")?.as_str()?;
    if shape == "blocks" {
        let mut all = Vec::new();
        for at in part.get("at")?.as_array()? {
            all.extend(small(shapes::corner(to_voxels(three(Some(at))?), level))?);
        }
        return Some((level, number, all));
    }
    let (a, b) = (three(part.get("from"))?, three(part.get("to"))?);
    if shape == "line" {
        let mut all = Vec::new();
        for at in shapes::line(to_voxels(a), to_voxels(b), unit) {
            all.extend(small(shapes::corner(at, level))?);
        }
        return Some((level, number, all));
    }
    let form = Form::ALL.iter().find(|(_, n)| n.to_lowercase() == shape)?.0;
    let style = part.get("style").and_then(Json::as_str).unwrap_or("filled");
    let style = Style::ALL.iter().find(|(_, n)| n.to_lowercase() == style);
    let style = style.map_or(Style::Filled, |s| s.0);
    let low = std::array::from_fn(|i| a[i].min(b[i]));
    let high = std::array::from_fn(|i| a[i].max(b[i]) + 1);
    let low = shapes::corner(to_voxels(low), level);
    let end = 1 << level;
    let high = to_voxels(high).map(|v| shapes::corner([v + end - 1; 3], level)[0]);
    let all = shapes::cells(form, style, [low, high], level, most)?;
    Some((level, number, all))
}
