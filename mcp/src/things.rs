//! Things that aren't blocks: finished models on a shelf, which `just studio-model` fills. One that is
//! placed becomes a kind of node in the folder of the world, so that the player and the editor have
//! it too.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use serde_json::Value as Json;

use crate::{
    look::SIDES,
    parts::VOXELS,
    sight,
    tools::{knows, three},
    world::{Box3, World},
};

/// In one call.
pub const MOST_THINGS: usize = 200;
/// Of one file.
const MOST_BYTES: u64 = 64 << 10;

/// One on the shelf.
pub struct Thing {
    pub name: String,
    /// What it was made from.
    pub words: String,
    /// How much larger its voxels are than those of blocks.
    scale: f64,
    /// Its lowest and highest corner, in metres. It stands on y = 0, and its front looks south.
    pub low: [f64; 3],
    pub high: [f64; 3],
    folder: PathBuf,
}

/// A thing at a place, in metres of the layer.
pub struct Put {
    pub name: String,
    pub at: [f64; 3],
    /// Of its node, in degrees around y.
    pub turn: f64,
    pub bounds: Box3,
}

/// The names of kinds, and of files.
pub fn is_name(name: &str) -> bool {
    let known = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.len() <= 60
        && name.chars().all(known)
}

pub fn read(file: &Path) -> Result<String, String> {
    let fault = |e: std::io::Error| format!("{}: {e}", file.display());
    // Links are not followed: they could lead to any file of the person.
    let about = fs::symlink_metadata(file).map_err(fault)?;
    if !about.is_file() || about.len() > MOST_BYTES {
        return Err(format!("{} is no file of at most 64 KiB", file.display()));
    }
    fs::read_to_string(file).map_err(fault)
}

fn thing(folder: PathBuf, name: &str) -> Result<Thing, String> {
    let about: toml::Table = read(&folder.join("about.toml"))?
        .parse()
        .map_err(|e| format!("`{name}` has a broken about.toml: {e}"))?;
    let node: Json = serde_json::from_str(&read(&folder.join("node.json"))?)
        .map_err(|e| format!("`{name}` has a broken node.json: {e}"))?;
    let scale = node.get("node.scale").map_or(Some(1.0), Json::as_f64);
    let scale = scale.filter(|s| (0.01..=100.0).contains(s));
    let cells = about.get("cells").and_then(|c| c.as_table());
    let number = |v: &toml::Value| v.as_float().or(v.as_integer().map(|i| i as f64));
    let metres = cells.and_then(|c| number(c.get("metres")?));
    let corner = |key: &str| -> Option<[f64; 3]> {
        let all = cells?.get(key)?.as_array()?.iter().map(number);
        let all: [f64; 3] = all.collect::<Option<Vec<_>>>()?.try_into().ok()?;
        Some(all.map(|v| v * metres.unwrap_or_default()))
    };
    let words = about.get("words").and_then(|w| w.get("text")?.as_str());
    let known = || Some((scale?, metres?, corner("low")?, corner("high")?));
    let (scale, _, low, high) =
        known().ok_or_else(|| format!("`{name}` doesn't say how large it is"))?;
    let all = low.iter().chain(&high);
    if !all.clone().all(|v| v.abs() <= 1000.0) || (0..3).any(|a| low[a] >= high[a]) {
        return Err(format!("`{name}` has no size that can be true"));
    }
    let thing = Thing {
        name: name.to_owned(),
        words: sight::short(words.unwrap_or(""), 200),
        scale,
        low,
        high,
        folder,
    };
    // Nothing that has no shape.
    thing.files()?;
    Ok(thing)
}

/// All on a shelf, by their names. What is broken or half made is left out.
pub fn all(shelf: Option<&Path>) -> Vec<Thing> {
    let folders = shelf
        .and_then(|s| fs::read_dir(s).ok())
        .into_iter()
        .flatten();
    let mut all: Vec<Thing> = folders
        .flatten()
        .filter(|f| f.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|f| {
            let name = f.file_name().into_string().ok().filter(|n| is_name(n))?;
            thing(f.path(), &name).ok()
        })
        .collect();
    all.sort_by(|a, b| a.name.cmp(&b.name));
    all
}

fn one(shelf: Option<&Path>, name: &str) -> Result<Thing, String> {
    let folder = shelf.map(|s| s.join(name)).filter(|f| {
        // As above, no links.
        is_name(name) && fs::symlink_metadata(f).is_ok_and(|f| f.is_dir())
    });
    let folder = folder.ok_or_else(|| {
        format!(
            "there is no thing `{}` on the shelf. `find` things lists them",
            sight::plain(name)
        )
    })?;
    thing(folder, name)
}

/// Where a world has the materials that came with a thing.
pub fn materials(name: &str) -> String {
    format!("data/materials/{name}.toml")
}

impl Thing {
    /// What the world needs of it: files by their paths, and their texts.
    pub fn files(&self) -> Result<BTreeMap<String, String>, String> {
        let name = &self.name;
        let kind = format!(
            "# From the shelf of the MCP server.\n[model]\nname = \"{name}\"\n\n[node]\nscale = {:?}\n\n\
             [body]\nkind = \"fixed\"\n",
            self.scale
        );
        let mut all = BTreeMap::from([
            (format!("nodes/{name}.toml"), kind),
            (
                format!("models/{name}.koto"),
                read(&self.folder.join("model.koto"))?,
            ),
        ]);
        // One that is made of the palette alone has no materials of its own.
        let own = self.folder.join("materials.toml");
        if fs::symlink_metadata(&own).is_ok() {
            all.insert(materials(name), read(&own)?);
        }
        Ok(all)
    }

    /// Its name, size and words, for an AI.
    pub fn about(&self) -> String {
        let [wide, high, deep] = self.size().map(sight::round);
        let Self { name, words, .. } = self;
        format!("`{name}`, {wide} m wide, {high} m high, {deep} m deep: \"{words}\"")
    }

    fn size(&self) -> [f64; 3] {
        std::array::from_fn(|a| self.high[a] - self.low[a])
    }
}

pub fn find(shelf: Option<&Path>, name: &str) -> Result<Thing, String> {
    one(shelf, name)
}

/// A part of a `build` that is a thing.
pub fn part(world: &World, part: &Json, origin: [f64; 3]) -> Result<Put, String> {
    knows(part, &["shape", "thing", "at", "front"]).map_err(|e| format!("`thing`: {e}"))?;
    let text = |key: &str| {
        part.get(key)
            .map(|v| v.as_str().ok_or(format!("`{key}` is a text")))
    };
    let name = text("thing")
        .transpose()?
        .ok_or("it needs `thing`, a name")?;
    let thing = one(world.shelf(), name)?;
    let front = text("front").transpose()?.unwrap_or("south");
    let side = SIDES.iter().find(|(n, _)| *n == front);
    let [x, z] = side
        .ok_or("`front` is a side, such as east or south-west")?
        .1;
    // From south over east.
    let turn = x.atan2(z);

    let (s, c) = turn.sin_cos();
    let corners = [thing.low[0], thing.high[0]]
        .into_iter()
        .flat_map(|x| [thing.low[2], thing.high[2]].map(|z| [x * c + z * s, z * c - x * s]));
    let corners: Vec<[f64; 2]> = corners.collect();
    let ends = |a: usize| {
        let all = corners.iter().map(|c| c[a]);
        [
            all.clone().fold(f64::MAX, f64::min),
            all.fold(f64::MIN, f64::max),
        ]
    };
    let [wide, deep] = [ends(0), ends(1)];

    let at = part.get("at").ok_or("it needs `at`")?;
    let at = match at.as_array().map(Vec::as_slice) {
        Some([x, z]) => {
            let [x, _, z] = three(&serde_json::json!([x, 0, z]))?;
            let [x, z] = [x + origin[0], z + origin[2]];
            let under = [[x + wide[0], z + deep[0]], [x + wide[1], z + deep[1]]];
            let y = sight::lowest(world, under)?;
            [
                x,
                y.ok_or("there is no ground there: give `at` as [x, y, z]")?,
                z,
            ]
        }
        _ => {
            let at = three(at)?;
            std::array::from_fn(|a| at[a] + origin[a])
        }
    };
    let low = [at[0] + wide[0], at[1] + thing.low[1], at[2] + deep[0]];
    let high = [at[0] + wide[1], at[1] + thing.high[1], at[2] + deep[1]];
    Ok(Put {
        name: thing.name,
        at,
        // The front of a model is +z in its file, and -z of its node.
        turn: (turn.to_degrees().round() + 360.0) % 360.0 - 180.0,
        bounds: [
            low.map(|v| (v * VOXELS + 1e-6).floor() as i32),
            high.map(|v| (v * VOXELS - 1e-6).ceil() as i32),
        ],
    })
}
