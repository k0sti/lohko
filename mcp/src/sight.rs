//! What an AI sees, in words: around a place, from above, and what it looks up.

use std::collections::{BTreeMap, HashMap};

use lohko_app::{App, Brick, Id, Layer, Met};

use crate::{
    parts::{VOXELS, metres},
    studio, things,
    tools::Asked,
    world::{Box3, Scene, place},
};

/// How far up and down blocks can be.
const DEEP: f64 = 16_000.0;
/// No tree is higher over the ground, and nobody digs deeper in one look.
const TREES: f64 = 60.0;
const DUG: f64 = 200.0;
/// The widest map on which what grows is seen. Larger ones would take long.
const NEAR: f64 = 64.0;
/// Blocks on one way down.
const MOST_DOWN: usize = 200;
const MOST_ROWS: usize = 40;
/// Letters along a side of a map.
const MOST_LETTERS: f64 = 48.0;
const MOST_NEAR: usize = 200_000;
/// Places of land that are looked at along a side.
const SAMPLES: i32 = 32;

/// A name of the world, on one line and not long, so that it can't pass for something else.
pub fn plain(text: &str) -> String {
    short(text, 60)
}

/// The same for longer texts.
pub fn short(text: &str, most: usize) -> String {
    let text = text.chars().filter(|c| !c.is_control() && *c != '"');
    text.take(most).collect()
}

pub fn round(v: f64) -> f64 {
    let v = (v * 100.0).round() / 100.0;
    if v == 0.0 { 0.0 } else { v }
}

/// Where something is from a place, as `12 m north-east`.
pub fn way([x, z]: [f64; 2]) -> String {
    let far = x.hypot(z);
    if far < 0.5 {
        return "here".into();
    }
    const WAYS: [&str; 8] = [
        "north",
        "north-east",
        "east",
        "south-east",
        "south",
        "south-west",
        "west",
        "north-west",
    ];
    let turn = x.atan2(-z).to_degrees().rem_euclid(360.0);
    let way = WAYS[(turn / 45.0).round() as usize % 8];
    format!("{} m {way}", far.round())
}

/// By which an admin can name a thing.
fn number_of(id: Id) -> String {
    serde_json::to_string(&id).unwrap_or_default()
}

struct Eye<'a> {
    world: &'a Scene<'a>,
    layer: Layer,
}

impl<'a> Eye<'a> {
    fn new(world: &'a Scene<'a>) -> Result<Self, String> {
        let layer = world.layer()?;
        Ok(Self { world, layer })
    }

    /// What is met first on the way down from a height, in metres of the layer.
    fn down(&self, [x, z]: [f64; 2], from: f64, far: f64) -> Option<Met> {
        let app = self.world.app;
        let frame = app.place(self.layer.id);
        let along = frame.way([0.0, -1.0, 0.0]);
        let layers = std::slice::from_ref(&self.layer);
        app.meet(layers, frame.put([x, from, z]), along, far * frame.scale)
    }

    fn nature(&self, at: [f64; 2]) -> Option<(f64, &'static str)> {
        self.world.app.nature(self.layer.id, at)
    }

    /// How high the water is there, if there is any.
    fn water(&self, at: [f64; 2]) -> Option<f64> {
        self.world.app.water(self.layer.id, at)
    }

    /// The highest block at a place.
    fn roof(&self, [x, z]: [f64; 2]) -> Option<Brick> {
        let [x, z] = [x, z].map(|v| (v * VOXELS).floor() as i32);
        let deep = (DEEP * VOXELS) as i32;
        let bounds = [[x, -deep, z], [x + 1, deep, z + 1]];
        let all = self.world.app.bricks(self.layer.id, bounds, MOST_NEAR)?;
        all.into_iter().max_by_key(|b| b.at[1] + (1 << b.level))
    }

    /// What one sees from above: a block, the ground, or what grows on it.
    fn top(&self, at: [f64; 2]) -> Option<Met> {
        let roof = self.roof(at);
        let roof = roof.map(|b| f64::from(b.at[1] + (1 << b.level)) / VOXELS + 0.1);
        let land = self.nature(at).map(|(y, _)| y + TREES);
        let from = roof.into_iter().chain(land).reduce(f64::max)?;
        self.down(at, from, from.abs() + TREES + DUG)
    }

    /// The ground itself, below all blocks and all that grows.
    fn ground(&self, at: [f64; 2]) -> Option<f64> {
        let mut from = self.nature(at)?.0 + 0.5;
        for _ in 0..MOST_DOWN {
            let met = self.down(at, from, DUG)?;
            match met.brick {
                None => return Some(met.at[1] / VOXELS),
                Some(brick) => from = f64::from(brick.at[1]) / VOXELS - 1e-4,
            }
        }
        None
    }

    /// The height and the kind of what one sees from above, and if it is a block. From afar it is
    /// the kind of land, without what grows there.
    fn above(&self, at: [f64; 2], near: bool) -> Option<(f64, bool, String)> {
        let land = self.nature(at);
        let top = self.water(at);
        let water = |y: f64| top.is_some_and(|top| y < top);
        if near {
            let met = self.top(at)?;
            let y = met.at[1] / VOXELS;
            if water(y) && met.brick.is_none() {
                return Some((y, false, "water".into()));
            }
            return Some((y, met.brick.is_some(), self.kind(&met)));
        }
        let roof = self
            .roof(at)
            .filter(|b| b.at[1] as f64 / VOXELS > land.map_or(-DEEP, |l| l.0 - 1.0));
        if let Some(brick) = roof {
            let y = f64::from(brick.at[1] + (1 << brick.level)) / VOXELS;
            return Some((y, true, self.block(brick)));
        }
        let (y, kind) = land?;
        let kind = if water(y) { "water" } else { kind };
        Some((y, false, kind.into()))
    }

    fn block(&self, brick: Brick) -> String {
        let named = self.world.app.named(brick.number);
        named.map_or_else(|| "?".into(), |(id, _)| plain(&id))
    }

    /// What the ground is of, a little below its surface.
    fn kind(&self, met: &Met) -> String {
        if let Some(brick) = met.brick {
            return self.block(brick);
        }
        self.kind_at(met.voxel)
    }

    fn kind_at(&self, voxel: [i32; 3]) -> String {
        // Its surface is smooth, and may be a little over the first cell that is full.
        let down = |n: i32| {
            let [x, y, z] = voxel.map(|v| (f64::from(v) + 0.5) / VOXELS);
            let at = [x, y - f64::from(n) * metres(self.layer.level), z];
            self.world.app.material(self.layer.id, at)
        };
        let kind = (0..4).find_map(down);
        plain(&kind.unwrap_or_else(|| "ground".into()))
    }

    /// Where one looks if nothing is said: at the last build.
    fn spot(&self, asked: &Asked, name: &str) -> Result<[f64; 2], String> {
        let last = self.world.builds.iter().rfind(|b| b.stands);
        let middle = last.map(|b| {
            let [low, high] = b.bounds;
            [0, 2].map(|a| f64::from(low[a] + high[a]) / 2.0 / VOXELS)
        });
        let usual = middle.or(self.world.here);
        Ok(asked.spot(name)?.or(usual).unwrap_or_default())
    }

    fn builds(&self) -> impl Iterator<Item = String> {
        self.world.builds.iter().map(|b| {
            let [low, high] = b.bounds;
            let how = if b.stands { "" } else { ", not there now" };
            let (low, high) = (place(low), place(high));
            let things = match b.things {
                0 => String::new(),
                n => format!("{n} things and "),
            };
            format!(
                "build {}, \"{}\": {things}{} blocks, from {low} to {high}{how}",
                b.number, b.name, b.count
            )
        })
    }

    /// Things of the world around a place, with how far they are. Not what the world itself is.
    fn things(&self, [x, z]: [f64; 2], within: f64) -> Vec<(f64, String)> {
        let app = self.world.app;
        let frame = app.place(self.layer.id);
        let tree = app.tree();
        let mut all = Vec::new();
        for id in tree.ids() {
            let shown = tree.get(id, "node.shown") != Some(&lohko_app::Value::Flag(false));
            let is_thing =
                tree.get(id, "model.name").is_some() || tree.get(id, "body.kind").is_some();
            if id == self.layer.id || !shown || !is_thing {
                continue;
            }
            let at = frame.seen(app.place(id).at);
            let by = [at[0] - x, at[2] - z];
            let far = by[0].hypot(by[1]);
            if far > within {
                continue;
            }
            let name = tree.get(id, "node.name").and_then(|v| v.text());
            let name = name.map_or(String::new(), |n| format!(" \"{}\"", plain(n)));
            let [x, y, z] = at.map(round);
            let kind = plain(tree.kind(id));
            let number = match self.world.is_joined {
                true => format!("{} ", number_of(id)),
                false => String::new(),
            };
            all.push((
                far,
                format!("{number}{kind}{name}: [{x}, {y}, {z}], {}", way(by)),
            ));
        }
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all
    }
}

/// The lowest and the highest ground under a box by nature, in metres.
pub fn ground_under(world: &Scene, [low, high]: Box3) -> Option<[f64; 2]> {
    let eye = Eye::new(world).ok()?;
    let mut found: Option<[f64; 2]> = None;
    for i in 0..25 {
        let share = [i % 5, i / 5].map(|n| (f64::from(n) + 0.5) / 5.0);
        let at = |a: usize, share: f64| {
            (f64::from(low[a]) + f64::from(high[a] - low[a]) * share) / VOXELS
        };
        let Some((y, _)) = eye.nature([at(0, share[0]), at(2, share[1])]) else {
            continue;
        };
        let y = round(y);
        found = Some(found.map_or([y, y], |[a, b]| [a.min(y), b.max(y)]));
    }
    found
}

/// The lowest ground under a rectangle, given by two corners, in metres. Blocks aren't ground.
pub fn lowest(world: &Scene, [low, high]: [[f64; 2]; 2]) -> Result<Option<f64>, String> {
    let eye = Eye::new(world)?;
    let spots = (0..25).map(|i| {
        let share = [i % 5, i / 5].map(|n| f64::from(n) / 4.0);
        std::array::from_fn(|a| low[a] + (high[a] - low[a]) * share[a])
    });
    Ok(spots.filter_map(|at| eye.ground(at)).reduce(f64::min))
}

pub fn around(world: &Scene, asked: &Asked) -> Result<String, String> {
    let eye = Eye::new(world)?;
    let [x, z] = eye.spot(asked, "at")?;
    let radius = asked.within("radius", [1.0, 16.0, 64.0])?;
    let mut text = format!(
        "\"{}\", {radius} m around x = {}, z = {}.",
        plain(world.name),
        round(x),
        round(z)
    );
    match eye.top([x, z]) {
        Some(met) => {
            let y = round(met.at[1] / VOXELS);
            text += &format!(" Highest there: {}, y = {y}.", eye.kind(&met));
        }
        None => text += " There is nothing below the sky there.",
    }

    let steps = [-1.0, -0.5, 0.0, 0.5, 1.0].map(|s| s * radius);
    let mut rows = Vec::new();
    let mut any = false;
    for south in steps {
        let row = steps.map(|east| {
            let y = eye.ground([x + east, z + south]);
            any |= y.is_some();
            y.map_or("none".into(), |y| format!("{y:.1}"))
        });
        rows.push(format!("z {:.1}: {}", z + south, row.join("  ")));
    }
    if any {
        let columns = steps.map(|s| format!("{:.1}", x + s)).join(", ");
        text += &format!(
            "\n\nHeight of the ground (y), at x = {columns}:\n{}",
            rows.join("\n")
        );
    } else {
        text += "\n\nThere is no ground here, only what is built.";
    }

    // Blocks, by kind, from the nearest.
    let low = [x - radius, -DEEP, z - radius].map(|v| (v * VOXELS).floor() as i32);
    let high = [x + radius, DEEP, z + radius].map(|v| (v * VOXELS).ceil() as i32);
    match world.app.bricks(eye.layer.id, [low, high], MOST_NEAR) {
        None => text += "\n\nToo many blocks to list them: take a smaller radius, or a map.",
        Some(bricks) => {
            struct Kind {
                count: usize,
                near: f64,
                by: [f64; 2],
                bounds: Box3,
            }
            let mut kinds: BTreeMap<String, Kind> = BTreeMap::new();
            for brick in bricks {
                let half = metres(brick.level) / 2.0;
                let middle = brick.at.map(|v| f64::from(v) / VOXELS + half);
                let by = [middle[0] - x, middle[2] - z];
                let near = by[0].hypot(by[1]);
                if near > radius {
                    continue;
                }
                let end = brick.at.map(|v| v + (1 << brick.level));
                let kind = kinds.entry(eye.block(brick)).or_insert(Kind {
                    count: 0,
                    near: f64::MAX,
                    by,
                    bounds: [brick.at, end],
                });
                kind.count += 1;
                let [low, high] = &mut kind.bounds;
                *low = std::array::from_fn(|a| low[a].min(brick.at[a]));
                *high = std::array::from_fn(|a| high[a].max(end[a]));
                if near < kind.near {
                    (kind.near, kind.by) = (near, by);
                }
            }
            let mut kinds: Vec<_> = kinds.into_iter().collect();
            kinds.sort_by(|a, b| a.1.near.total_cmp(&b.1.near));
            text += match kinds.is_empty() {
                true => "\n\nNo blocks stand here.",
                false => "\n\nBlocks:",
            };
            for (name, kind) in kinds.iter().take(MOST_ROWS / 2) {
                text += &format!(
                    "\n- {name}: {}, from {} to {}, nearest {}",
                    kind.count,
                    place(kind.bounds[0]),
                    place(kind.bounds[1]),
                    way(kind.by)
                );
            }
        }
    }
    let things = eye.things([x, z], radius);
    if !things.is_empty() {
        text += "\n\nThings:";
        for (_, thing) in things.iter().take(MOST_ROWS / 4) {
            text += &format!("\n- {thing}");
        }
    }
    let builds: Vec<String> = eye.builds().collect();
    if !builds.is_empty() {
        text += "\n\nYour builds, the last one first:";
        for build in builds.iter().rev().take(MOST_ROWS / 8) {
            text += &format!("\n- {build}");
        }
    }
    Ok(text)
}

pub fn map(world: &Scene, asked: &Asked) -> Result<String, String> {
    let eye = Eye::new(world)?;
    let [x, z] = eye.spot(asked, "at")?;
    let wide = asked.within("wide", [4.0, 32.0, 1000.0])?;
    let cut = asked.number("cut")?;
    let mut step = metres(eye.layer.level).max(0.25);
    while wide / step > MOST_LETTERS {
        step *= 2.0;
    }
    let count = (wide / step).ceil() as i32;
    // On the edges of blocks, so that each letter is in the middle of one.
    let [west, north] = [x, z].map(|v| ((v - wide / 2.0) / step).round() * step);
    let middle = |i: i32, from: f64| from + (f64::from(i) + 0.5) * step;

    let mut letters: HashMap<(bool, String), char> = HashMap::new();
    let mut legend = Vec::new();
    // Capitals are blocks, and small letters are the ground.
    let mut letter = |is_block: bool, name: String| {
        let first = if is_block { b'A' } else { b'a' };
        let used = letters.keys().filter(|(b, _)| *b == is_block).count() as u8;
        *letters
            .entry((is_block, name))
            .or_insert_with_key(|(_, name)| {
                let own = name.bytes().find(u8::is_ascii_alphabetic);
                let own = own.map(|b| {
                    if is_block {
                        b.to_ascii_uppercase()
                    } else {
                        b.to_ascii_lowercase()
                    }
                });
                let taken = |l: u8| {
                    legend
                        .iter()
                        .any(|(t, _): &(char, String)| *t == char::from(l))
                };
                let free = own
                    .into_iter()
                    .chain(first..first + 26)
                    .find(|l| !taken(*l));
                let sign = free.filter(|_| used < 26).map_or('?', char::from);
                legend.push((sign, name.clone()));
                sign
            })
    };
    let mut rows = Vec::new();
    let mut heights: Option<[f64; 2]> = None;
    for j in 0..count {
        let at_z = middle(j, north);
        let mut row = String::new();
        for i in 0..count {
            let at_x = middle(i, west);
            let sign = match cut {
                Some(y) => {
                    let voxel = [at_x, y, at_z].map(|v| (v * VOXELS + 1e-6).floor() as i32);
                    match world.app.brick_at(eye.layer.id, voxel) {
                        Some(brick) => letter(true, eye.block(brick)),
                        None if world.app.filled(eye.layer.id, voxel) => {
                            letter(false, eye.kind_at(voxel))
                        }
                        None => '.',
                    }
                }
                None => match eye.above([at_x, at_z], wide <= NEAR) {
                    Some((y, is_block, kind)) => {
                        let y = round(y);
                        heights = Some(heights.map_or([y, y], |[a, b]| [a.min(y), b.max(y)]));
                        letter(is_block, kind)
                    }
                    None => '.',
                },
            };
            row.push(sign);
        }
        rows.push(format!("{row}  z {}", round(at_z)));
    }
    let mut text = match cut {
        Some(y) => format!("A plan at y = {y}. A dot is air."),
        None => "From above. A dot is nothing.".into(),
    };
    text += &format!(
        " Each letter is {step} m wide. The first is at x = {}, the last at x = {}. North is up.\n",
        round(middle(0, west)),
        round(middle(count - 1, west))
    );
    let legend: Vec<String> = legend.iter().map(|(l, n)| format!("{l} {n}")).collect();
    if !legend.is_empty() {
        text += &format!(
            "Capitals are blocks, small letters the ground: {}.\n",
            legend.join(", ")
        );
    }
    text += &format!("\n{}\n", rows.join("\n"));
    if wide > NEAR && cut.is_none() && eye.layer.land {
        text += "\nWhat grows there is seen on maps of up to 64 m.\n";
    }
    if let Some([low, high]) = heights {
        text += &format!("\nWhat one sees is from y = {low} to {high}. Heights (y) of it:\n");
        for j in 0..7 {
            let share = |i: i32, from: f64| from + wide * (f64::from(i) + 0.5) / 7.0;
            let at_z = share(j, north);
            let row: Vec<String> = (0..7)
                .map(|i| eye.above([share(i, west), at_z], wide <= NEAR))
                .map(|seen| seen.map_or("none".into(), |(y, ..)| format!("{y:.1}")))
                .collect();
            text += &format!("{}  z {}\n", row.join("  "), round(at_z));
        }
    }
    Ok(text)
}

pub fn find(world: &Scene, asked: &Asked) -> Result<String, String> {
    let eye = Eye::new(world)?;
    let what = asked.text("what")?.ok_or("it needs `what`")?;
    let text = asked.text("text")?.unwrap_or("").to_lowercase();
    let has = |name: &str| name.to_lowercase().contains(&text);
    let mut rows = Vec::new();
    match what {
        "blocks" => {
            let mut all = world.app.swatches(&eye.layer);
            // Those of the palette are too many to tell of all unasked.
            let more = App::palette().filter(|name| !text.is_empty() && has(name));
            for swatch in more.filter_map(|name| world.app.swatch(&eye.layer, name)) {
                if all.iter().all(|s| s.id != swatch.id) {
                    all.push(swatch);
                }
            }
            let blocks: Vec<&str> = all.iter().map(|s| s.id.as_str()).collect();
            for swatch in &all {
                // The bare material of a block that is there is no other choice.
                if swatch
                    .id
                    .strip_prefix('#')
                    .is_some_and(|m| blocks.contains(&m))
                {
                    continue;
                }
                if !has(&swatch.id) && !has(&swatch.name) && !swatch.tags.iter().any(|t| has(t)) {
                    continue;
                }
                let [r, g, b] = swatch.colour;
                let sizes: Vec<String> = swatch
                    .levels
                    .iter()
                    .map(|l| metres(*l).to_string())
                    .collect();
                let mut row = format!(
                    "{}: #{r:02x}{g:02x}{b:02x}, {} m",
                    plain(&swatch.id),
                    sizes.join(" or ")
                );
                if swatch.clear > 0.0 {
                    row += ", see-through";
                }
                if swatch.glows {
                    row += ", glows";
                }
                if swatch.model {
                    row += ", a thing with its own shape";
                }
                if !swatch.solid {
                    row += ", one can walk through it";
                }
                for (name, values) in &swatch.states {
                    let all: Vec<String> = values.iter().take(8).map(value).collect();
                    row += &format!(", state `{}`: {}", plain(name), all.join(" | "));
                }
                rows.push(row);
            }
        }
        "pictures" => rows.extend(studio::list(world.shelf).into_iter().filter(|p| has(p))),
        "builds" => rows.extend(eye.builds().filter(|b| has(b))),
        "kinds" if world.is_joined => {
            // Menus, sounds and the like are kinds too.
            let all = &world.app.package().kinds;
            let is_seen = |kind: &String| {
                let own = all.get(kind).map(|k| &k.properties);
                own.is_some_and(|own| own.contains_key("model.name"))
            };
            let kinds = world.app.kinds().into_iter();
            rows.extend(kinds.filter(|k| is_seen(k) && has(k)).map(|k| plain(&k)));
        }
        "things" => {
            let near = eye.spot(asked, "near")?;
            let within = asked.within("within", [8.0, 100.0, 1000.0])?;
            let all = eye.things(near, within).into_iter().map(|(_, t)| t);
            rows.extend(all.filter(|t| has(t)).map(|t| format!("in the world: {t}")));
            for thing in things::all(world.shelf) {
                if has(&thing.name) || has(&thing.words) {
                    rows.push(format!("on the shelf, to build with: {}", thing.about()));
                }
            }
        }
        "land" => rows = land(&eye, asked, &text)?,
        _ if world.is_joined => {
            return Err("`what` is blocks, land, things, kinds or builds".into());
        }
        _ => return Err("`what` is blocks, land, things, pictures or builds".into()),
    }
    if rows.is_empty() {
        return Ok(format!("Nothing like that was found among {what}."));
    }
    let most = if what == "blocks" { 250 } else { MOST_ROWS };
    let more = rows.len().saturating_sub(most);
    rows.truncate(most);
    let mut more = if more > 0 {
        format!("\nThere are {more} more: ask with `text`.")
    } else {
        String::new()
    };
    if what == "blocks" && text.is_empty() && has_palette(world, &eye.layer) {
        more += "\nThere are also materials that all worlds have, such as `wood-brown-dark`, \
                 `metal-red` or `glass-glow-warm`. Ask with `text` for a kind or a colour.";
    }
    Ok(format!("- {}{more}", rows.join("\n- ")))
}

/// Can one build with the palette? A world with very many blocks has no room for it.
fn has_palette(world: &Scene, layer: &Layer) -> bool {
    App::palette().any(|name| world.app.swatch(layer, name).is_some())
}

fn value(value: &lohko_app::Value) -> String {
    use lohko_app::Value;
    match value {
        Value::Flag(flag) => flag.to_string(),
        Value::Int(n) => n.to_string(),
        Value::Float(n) => n.to_string(),
        Value::Text(text) => format!("\"{}\"", plain(text)),
        _ => "?".into(),
    }
}

/// Places over the sea where the ground is level and free, best first: how level, and how near.
fn land(eye: &Eye, asked: &Asked, text: &str) -> Result<Vec<String>, String> {
    const MOST: usize = 6;
    const MOST_TRIED: usize = 24;
    let [x, z] = eye.spot(asked, "near")?;
    let within = asked.within("within", [8.0, 100.0, 1000.0])?;
    let wide = asked.within("wide", [1.0, 10.0, 64.0])?;
    let above = asked.number("above")?.unwrap_or(f64::MIN);
    let below = asked.number("below")?.unwrap_or(f64::MAX);
    let step = 2.0 * within / f64::from(SAMPLES);
    let mut all = Vec::new();
    for j in 0..=SAMPLES {
        for i in 0..=SAMPLES {
            let by = [i, j].map(|n| f64::from(n) * step - within);
            let far = by[0].hypot(by[1]);
            if far > within {
                continue;
            }
            let at = [x + by[0], z + by[1]];
            let Some((y, kind)) = eye.nature(at) else {
                continue;
            };
            if y <= above.max(0.0) || y >= below || !kind.contains(text) || eye.water(at).is_some()
            {
                continue;
            }
            let (mut low, mut high) = (y, y);
            for n in (0..9).filter(|n| *n != 4) {
                let by = [n % 3 - 1, n / 3 - 1].map(|v| f64::from(v) * wide / 2.0);
                let at = [at[0] + by[0], at[1] + by[1]];
                let dry = eye.nature(at).filter(|_| eye.water(at).is_none());
                let y = dry.map_or(-DEEP, |n| n.0);
                (low, high) = (low.min(y), high.max(y));
            }
            if low > 0.0 {
                all.push((high - low, far, at, [low, high], kind, by));
            }
        }
    }
    // Half a metre more of a slope is as bad as a third of the way.
    let bad = |slope: f64, far: f64| slope * 2.0 + far / within * 3.0;
    all.sort_by(|a, b| bad(a.0, a.1).total_cmp(&bad(b.0, b.1)));
    let mut rows: Vec<String> = Vec::new();
    let (mut taken, mut tried): (Vec<[f64; 2]>, usize) = (Vec::new(), 0);
    for (_, _, at, [low, high], kind, by) in all {
        // Not the same place again and again.
        if taken
            .iter()
            .any(|t| (t[0] - at[0]).hypot(t[1] - at[1]) < wide.max(within / 8.0))
        {
            continue;
        }
        // Only now, as this has to make the land there: nothing built and no tree in the way.
        let free = (0..25).all(|n| {
            let by = [n % 5 - 2, n / 5 - 2].map(|v| f64::from(v) * wide / 4.0);
            let met = eye.top([at[0] + by[0], at[1] + by[1]]);
            met.is_some_and(|m| m.brick.is_none() && m.at[1] / VOXELS < high + 1.5)
        });
        tried += 1;
        if tried > MOST_TRIED {
            break;
        }
        if !free {
            continue;
        }
        taken.push(at);
        rows.push(format!(
            "x = {}, z = {}: {kind}, y = {} to {} over {wide} m, {}",
            round(at[0]),
            round(at[1]),
            round(low),
            round(high),
            way(by)
        ));
        if rows.len() == MOST {
            break;
        }
    }
    Ok(rows)
}
