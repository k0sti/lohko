//! Land under an app, from a seed. The cells of its node say only what was changed about it, so
//! all of a huge world fits in a save, and guests make the same land for themselves.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use glam::DVec3;
use lohko_render::stream::lod_size;
use lohko_terrain::{
    changes::{Change, Changes},
    city::{self, City},
    island::island,
    landscape::{Clearing, START},
    materials as natural,
    params::{BANDS, BAR_TOP, Info, Param, Params, TABLE},
    plants::models::Forms,
    spots::Spot,
    terrain::{CHUNK_CELLS, Column, METRE, SEA, SEA_METRES, WORLD_METRES, metres},
    world::Land,
};
use rapier3d::prelude::{FeatureId, Ray, SharedShape};

use crate::{
    blocks::Blocks,
    components::{Owner, Property, owner},
    grid::{AIR, Corner, EMPTY, FAR, Grid},
    host::World,
    models::VOXELS,
    package::Maps,
    solids,
    tree::{Id, Tree},
    value::Value,
};

/// Voxels along the finest cell of the terrain.
const STEP: i32 = VOXELS as i32 / METRE;
/// Budget in triangles for collision meshes. Even an empty chunk takes a little room.
/// A plain surface is about 2,000 triangles, a roof with trees can be much more.
const KEPT: usize = 320_000;
const CHUNK_COST: usize = 64;
/// A ray goes through so many chunks of land at most.
const REACH: usize = 1024;
/// Land is made ahead so far beside the way of someone, and for those who are no higher over it, in
/// metres.
const BESIDE: f64 = 3.0;
const FLIES: f64 = 30.0;
/// How far the surface of a chunk reaches out of it, as a share of its width.
const BULGE: f64 = 1.0 / CHUNK_CELLS as f64;
/// Changes that a picture has not seen yet. If there are more, they count as one.
const NEWS: usize = 256;

/// What land is made of, by the names that scripts use.
pub(crate) const NATURAL: [(&str, u16); 20] = [
    ("asphalt", natural::ASPHALT),
    ("basalt", natural::BASALT),
    ("boulder", natural::BOULDER),
    ("dirt", natural::DIRT),
    ("glass", natural::GLASS),
    ("grass", natural::GRASS),
    ("ice", natural::ICE),
    ("iron", natural::IRON),
    ("lava", natural::LAVA),
    ("leaves", natural::LEAVES),
    ("marking", natural::MARKING),
    ("masonry", natural::MASONRY),
    ("paving", natural::PAVING),
    ("redrock", natural::REDROCK),
    ("roofing", natural::ROOFING),
    ("sand", natural::SAND),
    ("snow", natural::SNOW),
    ("stone", natural::STONE),
    ("water", natural::WATER),
    ("wood", natural::WOOD),
];

/// The name of a material of the land.
pub(crate) fn name(material: u16) -> Option<&'static str> {
    NATURAL
        .iter()
        .find(|(_, m)| *m == material)
        .map(|(n, _)| *n)
}

pub(crate) fn colour(material: u16) -> Option<[u8; 3]> {
    natural::PALETTE.get(usize::from(material)).copied()
}

/// The name of the property for a setting of the terrain, if apps have it.
fn property(info: &Info) -> Option<String> {
    match info.param {
        // The size of its cells says it, or it is about how much is drawn.
        Param::Subdivisions | Param::ObjectRange | Param::ObjectDetail => None,
        Param::Vertical => Some("terrain.overhangs".into()),
        _ => Some(format!("terrain.{}", info.key.replace('-', "_"))),
    }
}

/// How many times a metre is halved for cells of this size, if land can have them.
pub(crate) fn halvings(size: f64) -> Option<u8> {
    [1.0, 0.5, 0.25, 0.125]
        .iter()
        .position(|s| *s == size)
        .map(|n| n as u8)
}

pub(crate) fn is_land(tree: &Tree, id: Id) -> bool {
    tree.get(id, "terrain.seed").is_some()
}

/// Lakes and rivers on a map, which has the sea in a like colour near its shores.
const FRESH: [u8; 3] = [54, 142, 156];

/// The warmth of a climate at which water freezes: colder land is white.
const FREEZES: f64 = 0.3;

/// What a column of chunks costs that a message asks about, in steps of its script. All that it
/// asks about count, also those that are there already, so that every machine stops at the same.
const COLUMN: usize = 100;

/// Can a node with these properties have land?
pub(crate) fn fits<'a>(get: impl Fn(&str) -> Option<&'a Value>) -> Result<(), &'static str> {
    let size = get("cells.size").and_then(Value::number);
    if size.and_then(halvings).is_none() {
        return Err("`terrain` needs a `cells.size` of 0.125, 0.25, 0.5 or 1");
    }
    let turn = get("node.turn").and_then(Value::three).unwrap_or_default();
    let scale = get("node.scale").and_then(Value::number).unwrap_or(1.0);
    let deep = get("terrain.overhangs").and_then(Value::number);
    if get("terrain.map").is_some() && deep.is_some_and(|v| v > 0.0) {
        return Err("land with `terrain.overhangs` can't follow a `terrain.map`");
    }
    if get("terrain.island").is_some() {
        if get("terrain.map").is_some() {
            return Err("land is a `terrain.island` or follows a `terrain.map`, not both");
        }
        if deep.is_some_and(|v| v > 0.0) {
            return Err("land with `terrain.overhangs` can't be a `terrain.island`");
        }
    }
    if turn != [0.0; 3] || scale != 1.0 {
        return Err("a node with `terrain` has no `node.turn` and no `node.scale`");
    }
    Ok(())
}

/// What makes one land another: its seed, which place of it is at the node, its map, and how large
/// an island it is and where, and the settings that can change.
const WHICH: [&str; 7] = [
    "terrain.seed",
    "terrain.at",
    "terrain.map",
    "terrain.island",
    "terrain.island_x",
    "terrain.island_z",
    "terrain.settings",
];
type Which = [Option<Value>; WHICH.len()];

/// Is a node still as it was when its land was made?
fn is_same(tree: &Tree, id: Id, was: &Which) -> bool {
    let values = tree.values(id);
    let mut both = WHICH.into_iter().zip(was);
    both.all(|(name, was)| values.and_then(|v| v.get(name)) == was.as_ref())
}

/// The property that a setting in `terrain.settings` stands for.
fn setting(name: &str) -> Option<&'static Property> {
    // The seed is a property that can change by itself. Overhangs decide what else land can have.
    if ["seed", "overhangs"].contains(&name) {
        return None;
    }
    let full = format!("terrain.{name}");
    let known = |info: &Info| property(info).is_some_and(|p| p == full);
    if !matches!(name, "spectrum" | "soft") && !TABLE.iter().any(known) {
        return None;
    }
    match owner(&full) {
        Ok(Owner::Engine(property)) => Some(property),
        _ => None,
    }
}

/// Settings of the land by their names without `terrain.`, if they are.
pub(crate) fn settings(value: &Value) -> Option<&BTreeMap<String, Value>> {
    let Value::Map(all) = value else { return None };
    let fits = |(name, value): (&String, &Value)| {
        setting(name).is_some_and(|property| property.check(value).is_ok())
    };
    all.iter().all(fits).then_some(all)
}

struct Surface {
    shape: Option<SharedShape>,
    used: u64,
    cost: usize,
}

#[derive(Default)]
struct Surfaces {
    chunks: HashMap<[u32; 3], Surface>,
    clock: u64,
    cost: usize,
}

impl Surfaces {
    fn get(&mut self, chunk: [u32; 3], body: bool) -> Option<Option<SharedShape>> {
        let surface = self.chunks.get_mut(&chunk)?;
        self.clock += 1;
        surface.used = self.clock;
        if body && let Some(shape) = &mut surface.shape {
            solids::orient(shape);
        }
        Some(surface.shape.clone())
    }

    /// Discard the least recently needed meshes in batches. A busy patch of ground stays
    /// warm even while another person travels. Physics can still hold its own references.
    fn insert(&mut self, chunk: [u32; 3], shape: Option<SharedShape>, triangles: usize) {
        let cost = CHUNK_COST + triangles;
        if cost > KEPT {
            return;
        }
        if self.cost + cost > KEPT {
            let mut oldest: Vec<_> = self.chunks.iter().map(|(key, s)| (s.used, *key)).collect();
            oldest.sort_unstable();
            for (_, key) in oldest {
                self.cost -= self.chunks.remove(&key).unwrap().cost;
                if self.cost + cost <= KEPT * 3 / 4 {
                    break;
                }
            }
        }
        self.clock += 1;
        self.cost += cost;
        self.chunks.insert(
            chunk,
            Surface {
                shape,
                used: self.clock,
                cost,
            },
        );
    }

    fn retain(&mut self, keep: impl Fn(&[u32; 3]) -> bool) {
        self.chunks.retain(|key, surface| {
            let stays = keep(key);
            if !stays {
                self.cost -= surface.cost;
            }
            stays
        });
    }
}

/// The land of a node, as far as it was made.
pub(crate) struct Lay {
    which: Which,
    #[cfg(target_arch = "wasm32")]
    inputs: (
        BTreeMap<String, Value>,
        Option<std::sync::Arc<lohko_terrain::drawn::Map>>,
    ),
    pub land: Land,
    /// The node, in the finest cells of the terrain.
    origin: [i32; 3],
    /// The surface of the smallest chunks, in metres from the node.
    shapes: Surfaces,
    /// Boxes in voxels that were changed since a picture has asked.
    news: Vec<[Corner; 2]>,
    /// No picture has asked for it yet.
    fresh: bool,
}

/// What the cells of a node say of its land.
pub(crate) struct Dug<'a> {
    grid: Option<&'a Grid>,
    blocks: &'a Blocks,
    origin: [i32; 3],
}

impl Dug<'_> {
    /// A cube of the terrain as a box in voxels. None if the node's cells don't reach there.
    fn bounds(&self, low: [i32; 3], size: i32) -> Option<[Corner; 2]> {
        let edge = |by: i32| {
            std::array::from_fn(|a| {
                let far = i64::from(low[a] + by - self.origin[a]) * i64::from(STEP);
                far.clamp(i64::from(-FAR), i64::from(FAR)) as i32
            })
        };
        let [low, high]: [Corner; 2] = [edge(0), edge(size)];
        (0..3).all(|a| low[a] < high[a]).then_some([low, high])
    }
}

impl Changes for Dug<'_> {
    fn meets(&self, low: [i32; 3], size: i32) -> bool {
        let Some(grid) = self.grid else { return false };
        self.bounds(low, size).is_some_and(|b| grid.has(b))
    }

    fn at(&self, low: [i32; 3], size: i32) -> Option<Change> {
        let [from, to] = self.bounds(low, size)?;
        let middle = std::array::from_fn(|a| from[a] + (to[a] - from[a]) / 2);
        match self.grid?.get(middle, 0)? {
            EMPTY => None,
            AIR => Some(Change::Air),
            number => Some(match self.blocks.natural(number) {
                Some(material) => Change::Of(material),
                None => Change::Taken,
            }),
        }
    }
}

/// Where a ray meets the land: how far, which way the surface looks, and whether the ray comes out
/// of the land there.
pub(crate) type Met = (f64, DVec3, bool);

impl Lay {
    /// `own` gives the properties of its node.
    fn new<'a>(own: impl Fn(&str) -> Option<&'a Value>, maps: Option<&Maps>) -> Self {
        #[cfg(target_arch = "wasm32")]
        let inputs = {
            let names = TABLE.iter().filter_map(property).chain(
                WHICH
                    .into_iter()
                    .chain([
                        "cells.size",
                        "terrain.clearings",
                        "terrain.towns",
                        "terrain.spectrum",
                        "terrain.soft",
                    ])
                    .map(String::from),
            );
            let values = names
                .filter_map(|name| Some((name.clone(), own(&name)?.clone())))
                .collect();
            let map = own("terrain.map")
                .and_then(Value::text)
                .and_then(|name| maps?.get(name))
                .cloned();
            (values, map)
        };
        let mut params = Params::default();
        let settings = own("terrain.settings").and_then(settings);
        // What the settings say goes before what the files do.
        let get = |name: &str| {
            let set = settings.and_then(|s| s.get(name.strip_prefix("terrain.")?));
            set.or_else(|| own(name))
        };
        let number = |name: &str| get(name).and_then(Value::number);
        for info in &TABLE {
            if let Some(value) = property(info).and_then(|name| number(&name)) {
                params.set(info.param, value);
            }
        }
        let bars = get("terrain.spectrum").and_then(spectrum);
        for (band, height) in bars.unwrap_or_default().into_iter().enumerate() {
            params.set_bar(None, band, height);
        }
        let size = number("cells.size").and_then(halvings).unwrap_or(0);
        params.set(Param::Subdivisions, size.into());
        let at = own("terrain.at").and_then(place).unwrap_or(START);
        // Whole metres, so that its cells and those of the node are the same.
        let at = at.map(f64::round);
        let [x, z] = at.map(|v| v as i32 * METRE);
        let clearings = own("terrain.clearings").and_then(clearings);
        let mut clearings = clearings.unwrap_or_default();
        for one in &mut clearings {
            one.middle = [0, 1].map(|a| one.middle[a] + at[a]);
        }
        let towns = own("terrain.towns").and_then(towns);
        let mut towns = towns.unwrap_or_default();
        for one in &mut towns {
            one.middle = [0, 1].map(|a| one.middle[a] + at[a] as i32);
        }
        let mut land = Land::new(&params, Some(&Forms::default())).for_meshes();
        land.soft = get("terrain.soft") != Some(&Value::Flag(false));
        let map = own("terrain.map").and_then(Value::text);
        if let Some(map) = map.and_then(|name| maps?.get(name)) {
            land.terrain.draw(map.clone());
        }
        if let Some(radius) = number("terrain.island") {
            let seed = number("terrain.seed").unwrap_or_default() as u32;
            let off = ["terrain.island_x", "terrain.island_z"];
            let off = off.map(|name| number(name).unwrap_or_default());
            let middle = [0, 1].map(|a| (at[a] + off[a]).round() as i32);
            if let Some(map) = island(seed, middle, radius as i32) {
                land.terrain.draw(map.into());
            }
        }
        Self {
            #[cfg(target_arch = "wasm32")]
            inputs,
            which: WHICH.map(|name| own(name).cloned()),
            land: land.cleared(clearings).settled(towns),
            origin: [x, SEA, z],
            shapes: Surfaces::default(),
            news: Vec::new(),
            fresh: true,
        }
    }

    /// The land from above, north (-z) up, as `side` rows of as many pixels of red, green and blue.
    /// `middle` is in metres from the node, and `wide` the metres along a side. Trees and what
    /// people have built aren't on it.
    pub fn chart(&self, middle: [f64; 2], wide: f64, side: usize) -> Vec<u8> {
        self.chart_rows(middle, wide, side, 0..side)
    }

    /// Some rows of it.
    fn chart_rows(
        &self,
        middle: [f64; 2],
        wide: f64,
        side: usize,
        rows: std::ops::Range<usize>,
    ) -> Vec<u8> {
        let cell = |lod: u8| metres(lod) / f64::from(CHUNK_CELLS);
        let pixel = wide / side as f64;
        let finest = self.land.finest();
        let lod = (0..finest).find(|l| cell(*l) <= pixel).unwrap_or(finest);
        let origin = self.origin();
        let most = WORLD_METRES / cell(lod) - 1.0;
        let along = |axis: usize, n: usize| {
            let from = [origin.x, origin.z][axis] + middle[axis] - wide / 2.0;
            let at = ((from + (n as f64 + 0.5) * pixel) / cell(lod)).clamp(0.0, most) as u32;
            (at / CHUNK_CELLS, (at % CHUNK_CELLS) as i32)
        };
        let mut pixels = Vec::with_capacity(side * rows.len() * 3);
        let mut columns: HashMap<[u32; 2], Column> = HashMap::new();
        for row in rows {
            let (z, j) = along(1, row);
            columns.retain(|at, _| at[1] == z);
            for (x, i) in (0..side).map(|n| along(0, n)) {
                let column = columns
                    .entry([x, z])
                    .or_insert_with(|| Column::new(&self.land.terrain, lod, x, z));
                if column.is_fresh(i, j) {
                    pixels.extend(FRESH);
                    continue;
                }
                // The sun is in the north-west, as on maps.
                let climb = column.surface(i + 1, j + 1) - column.surface(i, j);
                let light = 1.0 + (climb as f32 / column.step as f32 * -0.5).clamp(-0.4, 0.3);
                let (_, colour) = column.ground(i, j);
                pixels.extend(colour.map(|c| (f32::from(c) * light).min(255.0) as u8));
            }
        }
        pixels
    }

    /// How many people live at a place, in metres from the node: see [`Terrain::people`].
    pub fn people(&self, at: [f64; 3]) -> f64 {
        let from = self.origin();
        self.land.terrain.people(from.x + at[0], from.z + at[2])
    }

    /// How high the ground is at or under a place, or over it if that is inside the ground: that of the land
    /// as its seed makes it, to about half a metre. Works out no more than this one place, unlike a ray.
    pub fn ground(&self, at: [f64; 3]) -> f64 {
        let place = self.origin() + DVec3::from(at);
        let floor = self.land.terrain.floor(place.x, place.y, place.z);
        floor - self.origin().y
    }

    /// Degrees at a place, how moist it is there, and its biome.
    pub fn climate(&self, at: [f64; 3]) -> (f64, f64, &'static str) {
        let from = self.origin();
        let (_, mut climate) = self
            .land
            .terrain
            .ground(from.x + at[0], from.z + at[2], 32.0);
        climate.above = at[1] as f32;
        let degrees = 60.0 * (f64::from(climate.warmth()) - FREEZES);
        (degrees, climate.moisture.into(), climate.biome.key())
    }

    /// Where things can stand within so many metres of a place, the nearest first. All in metres
    /// from the node.
    pub fn spots(&self, at: [f64; 3], within: f64) -> Vec<(String, Spot)> {
        let from = self.origin();
        let middle = [from.x + at[0], from.z + at[2]];
        let [low, high] = [-within, within].map(|v| middle.map(|m| m + v));
        let mut found = self.land.terrain.spots(low, high);
        let far = |s: &Spot| {
            let off = [0, 1, 2].map(|a| s.at[a] - at[a]);
            off.iter().map(|v| v * v).sum::<f64>()
        };
        for (_, spot) in &mut found {
            spot.at[0] -= from.x;
            spot.at[2] -= from.z;
        }
        found.retain(|(_, s)| far(s) <= within * within);
        found.sort_by(|a, b| far(&a.1).total_cmp(&far(&b.1)).then_with(|| a.0.cmp(&b.0)));
        found
    }

    /// Is it another one than when this was last asked?
    pub fn is_fresh(&mut self) -> bool {
        std::mem::take(&mut self.fresh)
    }

    /// The node, in metres from the corner of the terrain.
    pub fn origin(&self) -> DVec3 {
        DVec3::from(self.origin.map(|v| f64::from(v) / f64::from(METRE)))
    }

    /// Metres along the smallest chunk.
    fn wide(&self) -> f64 {
        lod_size(WORLD_METRES, self.land.finest())
    }

    /// What the seed has put into the cell with this voxel. Water fills nothing.
    pub fn natural(&mut self, at: Corner) -> Option<u16> {
        let origin = self.origin;
        let cell = std::array::from_fn(|a| origin[a] + at[a].div_euclid(STEP));
        self.land.holds(cell)
    }

    /// Metres over the sea by nature, and the kind of land.
    pub fn nature(&self, at: [f64; 2]) -> Option<(f64, &'static str)> {
        let origin = self.origin();
        let [x, z] = [at[0] + origin.x, at[1] + origin.z];
        let inside = [x, z].iter().all(|v| (0.0..WORLD_METRES).contains(v));
        let (height, climate) = inside.then(|| self.land.terrain.ground(x, z, 1.0))?;
        Some((height - SEA_METRES, climate.biome.key()))
    }

    /// How high the water is by nature at a place, in metres over the sea, if there is any: the sea, a
    /// lake or a river.
    pub fn natural_water(&self, at: [f64; 2]) -> Option<f64> {
        let origin = self.origin();
        let [x, z] = [at[0] + origin.x, at[1] + origin.z];
        let inside = [x, z].iter().all(|v| (0.0..WORLD_METRES).contains(v));
        let (height, climate) = inside.then(|| self.land.terrain.ground(x, z, 1.0))?;
        let height = height - SEA_METRES;
        let fresh = climate.fresh.map(f64::from).filter(|top| *top > height);
        fresh.or((height < 0.0).then_some(0.0))
    }

    /// Is there water over what is solid? What someone has built at the surface of the sea keeps it
    /// away from what is below, and so it is in lakes and rivers.
    pub fn water(&mut self, at: DVec3, dug: &Dug) -> Option<f64> {
        let [top, low] = self.water_at([at.x, at.z], dug)?;
        (low..top).contains(&at.y).then_some(top)
    }

    /// How high the water is at a place seen from above, and how far down it goes.
    pub fn water_at(&mut self, at: [f64; 2], dug: &Dug) -> Option<[f64; 2]> {
        let origin = self.origin();
        let [x, z] =
            [at[0] + origin.x, at[1] + origin.z].map(|v| (v * f64::from(METRE)).floor() as i32);
        let water = self.land.water_at([at[0] + origin.x, at[1] + origin.z])?;
        let top = (water[0] * f64::from(METRE)).ceil() as i32;
        if dug.at([x, top - 1, z], 1) == Some(Change::Taken) {
            return None;
        }
        Some(water.map(|y| y - SEA_METRES))
    }

    /// The chunks whose surface touches a box, in metres from the node.
    pub fn chunks(&self, low: [f64; 3], high: [f64; 3]) -> Vec<[u32; 3]> {
        let (origin, wide) = (self.origin(), self.wide());
        let most = f64::from((1u32 << self.land.finest()) - 1);
        let [from, to] = [(low, -BULGE), (high, BULGE)].map(|(v, more)| {
            let at = (DVec3::from(v) + origin) / wide + more;
            at.to_array().map(|v| v.floor().clamp(0.0, most) as u32)
        });
        let side = |a: usize| from[a]..=to[a];
        side(0)
            .flat_map(|x| side(1).flat_map(move |y| side(2).map(move |z| [x, y, z])))
            .collect()
    }

    /// The columns of chunks over and under a box, in metres from the node.
    pub fn columns(&self, low: [f64; 3], high: [f64; 3]) -> Vec<[u32; 2]> {
        let (origin, wide) = (self.origin(), self.wide());
        let most = f64::from((1u32 << self.land.finest()) - 1);
        let [from, to] = [low, high].map(|v| {
            let at = (DVec3::from(v) + origin) / wide;
            [at.x, at.z].map(|v| v.floor().clamp(0.0, most) as u32)
        });
        let side = |a: usize| from[a]..=to[a];
        side(0).flat_map(|x| side(1).map(move |z| [x, z])).collect()
    }

    /// The chunks whose surface can be another one after a change in a box, in voxels.
    pub fn around(&self, bounds: [Corner; 2]) -> Vec<[u32; 3]> {
        let [low, high] = self.metres(bounds);
        let more = 2.0 * self.wide() / f64::from(CHUNK_CELLS);
        self.chunks((low - more).to_array(), (high + more).to_array())
    }

    /// What stops things in a chunk, in metres from the node.
    pub fn solid(&mut self, chunk: [u32; 3], dug: &Dug) -> Option<SharedShape> {
        self.surface(chunk, dug, true)
    }

    fn surface(&mut self, chunk: [u32; 3], dug: &Dug, body: bool) -> Option<SharedShape> {
        if let Some(shape) = self.shapes.get(chunk, body) {
            return shape;
        }
        let wide = self.wide();
        let low = DVec3::from(chunk.map(f64::from)) * wide - self.origin();
        let mesh = self
            .land
            .near((self.land.finest(), chunk), false, Some(dug));
        let points: Vec<DVec3> = mesh
            .iter()
            .flat_map(|m| m.surface().iter().flat_map(|p| p.triangles()))
            .flatten()
            .map(|p| low + DVec3::from(p.map(f64::from)) * wide)
            .collect();
        let shape = (!points.is_empty()).then(|| solids::ground(&points, body));
        self.shapes.insert(chunk, shape.clone(), points.len() / 3);
        shape
    }

    /// Makes the first chunk that isn't made yet of the ground along a way, in metres from the node.
    /// False if all are there.
    pub fn make_along(&mut self, [from, to]: [DVec3; 2], dug: &Dug) -> bool {
        let (far, wide) = (from.distance(to), self.wide());
        // Not for those who stand, nor all the way for what is too fast to follow.
        if !(1.0..500.0).contains(&far) {
            return false;
        }
        let count = (far / wide * 2.0).ceil();
        for n in 0..=count as usize {
            let at = from.lerp(to, n as f64 / count);
            let Some((height, _)) = self.nature([at.x, at.z]) else {
                return false;
            };
            // Whoever flies needs none.
            if at.y > height + FLIES {
                continue;
            }
            let box_at = |more: f64| [at.x + more, height + more, at.z + more];
            let chunks = self.chunks(box_at(-BESIDE), box_at(BESIDE));
            let new = chunks
                .into_iter()
                .find(|c| !self.shapes.chunks.contains_key(c));
            if let Some(chunk) = new {
                self.solid(chunk, dug);
                return true;
            }
        }
        false
    }

    /// The first of the land that a ray meets, in metres from the node. Also the columns of chunks
    /// that were looked at.
    pub fn ray(
        &mut self,
        (from, along, far): (DVec3, DVec3, f64),
        dug: &Dug,
    ) -> (Option<Met>, BTreeSet<[u32; 2]>) {
        let wide = self.wide();
        let start = (from + self.origin()) / wide;
        let most = i64::from(1u32 << self.land.finest());
        let mut chunk = start.to_array().map(|v| v.floor() as i64);
        // One that goes exactly along the edge of a triangle can slip through. Then another one
        // beside it counts.
        let aside = DVec3::splat((from.abs().max_element() * 1e-6).max(5e-4));
        let rays = [DVec3::ZERO, aside]
            .map(|by| Ray::new(solids::vector(from + by), solids::vector(along)));
        let mut best: Option<Met> = None;
        let mut tried = BTreeSet::new();
        let mut began = 0.0;
        let mut columns = BTreeSet::new();
        for _ in 0..REACH {
            let next = |a: usize| {
                if along[a].abs() < 1e-12 {
                    return f64::INFINITY;
                }
                let edge = chunk[a] + i64::from(along[a] > 0.0);
                (edge as f64 - start[a]) / along[a]
            };
            let ends = [0, 1, 2].map(next);
            let a = (0..3)
                .min_by(|a, b| ends[*a].total_cmp(&ends[*b]))
                .unwrap_or(0);
            let end = ends[a].min(far / wide);
            // The surface of a chunk is smooth, and so can reach into the one beside it.
            let ways = [began, end].map(|far| start + along * far);
            let low = (ways[0].min(ways[1]) - BULGE).to_array();
            let high = (ways[0].max(ways[1]) + BULGE).to_array();
            let side = |a: usize| low[a].floor() as i64..=high[a].floor() as i64;
            for at in
                side(0).flat_map(|x| side(1).flat_map(move |y| side(2).map(move |z| [x, y, z])))
            {
                let inside = at.iter().all(|c| (0..most).contains(c));
                if !inside || !tried.insert(at) {
                    continue;
                }
                let at = at.map(|c| c as u32);
                columns.insert([at[0], at[2]]);
                let Some(shape) = self.surface(at, dug, false) else {
                    continue;
                };
                let hit = rays
                    .iter()
                    .find_map(|ray| shape.cast_local_ray_and_get_normal(ray, far as f32, false));
                let Some(hit) = hit else { continue };
                let there = f64::from(hit.time_of_impact);
                if best.is_none_or(|(far, ..)| there < far) {
                    let out = DVec3::from(hit.normal.to_array().map(f64::from));
                    // It has no inside, but a ray from below still looks at its lower side.
                    let out = if out.dot(along) > 0.0 { -out } else { out };
                    // The library counts the back of a triangle as its second face.
                    let within = hit.feature == FeatureId::Face(1);
                    best = Some((there, out, within));
                }
            }
            if best.is_some_and(|(far, ..)| far <= end * wide) || ends[a] * wide > far {
                return (best, columns);
            }
            chunk[a] += if along[a] > 0.0 { 1 } else { -1 };
            began = end;
        }
        (best, columns)
    }

    /// Cells in a box have changed.
    fn change(&mut self, bounds: [Corner; 2]) {
        self.forget(bounds);
        self.news.push(bounds);
        if self.news.len() > NEWS {
            let all = std::mem::take(&mut self.news).into_iter();
            self.news.extend(all.reduce(|a, b| {
                let low = std::array::from_fn(|i| a[0][i].min(b[0][i]));
                [low, std::array::from_fn(|i| a[1][i].max(b[1][i]))]
            }));
        }
    }

    fn forget(&mut self, bounds: [Corner; 2]) {
        let [low, high] = self.metres(bounds);
        let (origin, wide) = (self.origin(), self.wide());
        // The cells beside a chunk count for its edge.
        let more = 2.0 * wide / f64::from(CHUNK_CELLS);
        self.shapes.retain(|chunk| {
            let from = DVec3::from(chunk.map(f64::from)) * wide - origin;
            let apart = from.cmpgt(high + more) | (from + wide).cmplt(low - more);
            apart.any()
        });
    }

    /// A box in voxels, in metres from the node.
    fn metres(&self, bounds: [Corner; 2]) -> [DVec3; 2] {
        bounds.map(|c| DVec3::from(c.map(f64::from)) / VOXELS)
    }

    /// The boxes that were changed since this was last asked, in metres from the corner of the
    /// terrain.
    pub fn news(&mut self) -> Vec<[DVec3; 2]> {
        let origin = self.origin();
        let news = std::mem::take(&mut self.news).into_iter();
        news.map(|b| self.metres(b).map(|v| v + origin)).collect()
    }
}

/// Regions without trees, in metres from the node: `[x, z, radius]` for a round one, or
/// `[x, z, half its width, half its depth]`.
pub(crate) fn clearings(value: &Value) -> Option<Vec<Clearing>> {
    let Value::List(list) = value else {
        return None;
    };
    let one = |value: &Value| {
        let Value::List(numbers) = value else {
            return None;
        };
        let numbers: Option<Vec<f64>> = numbers.iter().map(Value::number).collect();
        let (middle, half, round) = match numbers?.as_slice() {
            [x, z, radius] => ([*x, *z], [*radius; 2], true),
            [x, z, wide, deep] => ([*x, *z], [*wide, *deep], false),
            _ => return None,
        };
        let far = |v: &f64| v.abs() <= WORLD_METRES;
        let fits = middle.iter().all(far) && half.iter().all(|v| *v > 0.0 && far(v));
        fits.then_some(Clearing {
            middle,
            half,
            round,
        })
    };
    list.iter().map(one).collect()
}

/// So many metres around a place one can ask for spots at once.
pub const MOST_AROUND: f64 = 120.0;
/// The steps that a script pays for it, beside those for what is found.
pub const SPOTS: usize = 2000;

/// Cities, in whole metres from the node: `[x, z, radius, height of the streets, seed]`, and if
/// they are to be built by it, how many people live there, 1 to 100.
/// How high the waves of the ground are, from the shortest.
pub(crate) fn spectrum(value: &Value) -> Option<Vec<f64>> {
    let Value::List(list) = value else {
        return None;
    };
    let height = |v: &Value| v.number().filter(|n| (0.0..=BAR_TOP).contains(n));
    let heights: Vec<f64> = list.iter().map(height).collect::<Option<_>>()?;
    (heights.len() <= BANDS).then_some(heights)
}

pub(crate) fn towns(value: &Value) -> Option<Vec<City>> {
    let Value::List(list) = value else {
        return None;
    };
    let one = |value: &Value| {
        let Value::List(numbers) = value else {
            return None;
        };
        let whole = |v: &Value| match v {
            Value::Int(n) if n.abs() <= WORLD_METRES as i64 => Some(*n as i32),
            _ => None,
        };
        let numbers: Option<Vec<i32>> = numbers.iter().map(whole).collect();
        let mut numbers = numbers?;
        if numbers.len() == 5 {
            numbers.push(0);
        }
        let [x, z, radius, level, seed, people] = numbers.try_into().ok()?;
        let least = if people > 0 {
            city::VILLAGES[0]
        } else {
            city::SMALLEST
        };
        let fits = (least..=city::LARGEST).contains(&radius)
            && (0..=100).contains(&people)
            && (1..=2000).contains(&level)
            && seed >= 0;
        fits.then_some(City {
            people: people as u8,
            drawn: None,
            middle: [x, z],
            level,
            radius,
            // A small one takes less of the land around it.
            slope: (radius / 3).min(city::SLOPE),
            seed: seed as u32,
        })
    };
    list.iter().map(one).collect()
}

/// Two numbers, as `[x, z]`.
pub(crate) fn place(value: &Value) -> Option<[f64; 2]> {
    let Value::List(list) = value else {
        return None;
    };
    let far = |v: &f64| (0.0..=WORLD_METRES).contains(v);
    match list.as_slice() {
        [x, z] => Some([x.number().filter(far)?, z.number().filter(far)?]),
        _ => None,
    }
}

/// How the land of an app would be with another seed and settings, from above, drawn some rows at a
/// time so that a page can go on meanwhile.
pub struct Draft {
    lay: Lay,
    middle: [f64; 2],
    wide: f64,
    side: usize,
    row: usize,
}

impl Draft {
    /// Red, green, blue and 255 for each pixel of the next rows, or nothing when all are done.
    pub fn next(&mut self, rows: usize) -> Vec<u8> {
        let to = (self.row + rows).min(self.side);
        let from = std::mem::replace(&mut self.row, to);
        let all = self
            .lay
            .chart_rows(self.middle, self.wide, self.side, from..to);
        let (pixels, _) = all.as_chunks::<3>();
        pixels
            .iter()
            .flat_map(|&[r, g, b]| [r, g, b, 255])
            .collect()
    }
}

impl World {
    /// The first land with this seed and these settings in place of its own: `middle` is in metres
    /// from its node, and `wide` the metres along a side of `side` pixels.
    pub(crate) fn draft(
        &self,
        seed: Value,
        settings: Value,
        middle: [f64; 2],
        (wide, side): (f64, usize),
    ) -> Result<Draft, String> {
        let id = self.first_land().ok_or("the app has no land")?;
        for (name, value) in [("terrain.seed", &seed), ("terrain.settings", &settings)] {
            if let Owner::Engine(property) = owner(name)? {
                property.check(value)?;
            }
        }
        if !(16..=2048).contains(&side) || !(1.0..=WORLD_METRES).contains(&wide) {
            return Err("a picture of land has 16 to 2048 pixels to a side".into());
        }
        let own = |name: &str| match name {
            "terrain.seed" => Some(&seed),
            "terrain.settings" => Some(&settings),
            _ => self.tree.get(id, name),
        };
        let lay = Lay::new(own, self.package.as_ref().map(|p| &p.maps));
        let row = 0;
        Ok(Draft {
            lay,
            middle,
            wide,
            side,
            row,
        })
    }

    /// Does something with the land of a node, if it has one.
    pub fn land<T>(&self, id: Id, f: impl FnOnce(&mut Lay, &Dug) -> T) -> Option<T> {
        if !is_land(&self.tree, id) {
            return None;
        }
        let mut lands = self.lands.borrow_mut();
        let new = lands
            .get(&id)
            .is_none_or(|lay| !is_same(&self.tree, id, &lay.which));
        if new {
            lands.retain(|id, _| is_land(&self.tree, *id));
            let maps = self.package.as_ref().map(|p| &p.maps);
            self.grids.borrow_mut().retain(|_, grid| grid.layer != id);
            lands.insert(id, Lay::new(|name| self.tree.get(id, name), maps));
        }
        let lay = lands.get_mut(&id).expect("it was made");
        let dug = Dug {
            grid: self.fields.get(&id).map(|f| &f.state.grid),
            blocks: &self.blocks,
            origin: lay.origin,
        };
        Some(f(lay, &dug))
    }

    /// The steps that a script pays for what it asks about the land, if it has not asked in the same
    /// message before.
    pub fn asks(&self, id: Id, columns: impl IntoIterator<Item = [u32; 2]>) -> usize {
        let Some(doing) = &self.doing else { return 0 };
        let mut known = doing.columns.borrow_mut();
        let new = columns.into_iter().filter(|c| known.insert((id, *c)));
        new.count() * COLUMN
    }

    /// The same for a box, in metres from the node.
    pub fn asks_in(&self, id: Id, low: [f64; 3], high: [f64; 3]) -> usize {
        let columns = self.land(id, |lay, _| lay.columns(low, high));
        self.asks(id, columns.unwrap_or_default())
    }

    /// Where something that is so tall can stand over a place that is in the ground or in a block:
    /// the lower end of the first free cells, in metres from the node. None if it is not in one.
    pub fn free_over(&self, id: Id, at: Corner, tall: f64) -> Option<f64> {
        let level = self.land_level(id)?;
        let grid = self.fields.get(&id).map(|f| &f.state.grid);
        self.land(id, |lay, _| {
            let mut is_full = |at: Corner| match grid.and_then(|g| g.get(at, 0)) {
                None | Some(EMPTY) => lay.natural(at).is_some(),
                Some(AIR) => false,
                Some(number) => self.blocks.shown(number).is_some_and(|s| s.solid),
            };
            if !is_full(at) {
                return None;
            }
            let size = 1 << level;
            let needs = (tall * VOXELS / f64::from(size)).ceil().max(1.0) as i32;
            let (x, z) = (at[0], at[2]);
            let (mut y, mut free) = (at[1].div_euclid(size) * size, 0);
            while free < needs {
                y += size;
                if y >= FAR {
                    return None;
                }
                free = if is_full([x, y, z]) { 0 } else { free + 1 };
            }
            Some(f64::from(y - (needs - 1) * size) / VOXELS)
        })?
    }

    /// The land that is drawn: there can be several, but only the first is seen.
    pub fn first_land(&self) -> Option<Id> {
        let has = self
            .package
            .as_ref()
            .is_some_and(|p| p.manifest.has("terrain"));
        let mut ids = self.tree.ids().filter(|_| has);
        ids.find(|id| is_land(&self.tree, *id))
    }

    /// Cells of a node have changed in a box, or are again what they were.
    pub fn cells_changed(&self, id: Id, bounds: [Corner; 2]) {
        self.grids
            .borrow_mut()
            .retain(|_, grid| grid.layer != id || !grid.overlaps(bounds));
        if let Some(lay) = self.lands.borrow_mut().get_mut(&id) {
            lay.change(bounds);
        }
    }

    /// A message was refused: what was looked at while it was handled is not so.
    pub fn cells_restored(&self, id: Id) {
        self.grids.borrow_mut().retain(|_, grid| grid.layer != id);
        if let Some(lay) = self.lands.borrow_mut().get_mut(&id) {
            for bounds in lay.news.clone() {
                lay.forget(bounds);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        App, Files, Package,
        components::{Owner, owner},
    };

    #[test]
    fn who_is_put_far_away_needs_no_land_on_the_way() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/apps/quarry");
        let mut files = Files::from_folder(folder.as_ref()).unwrap();
        let script = files.texts.get_mut("scripts/app.koto").unwrap();
        script.push_str(
            "
export on_go = |me, msg|
  me.make 'ball', {name: 'far', 'node.place': (0, 100, 0)}
export on_away = |me, msg|
  me.find('far').set 'node.place', (300, 100, 300)
",
        );
        let mut app = App::start(Package::load(files, vec![]).unwrap(), 1).unwrap();
        app.step();
        let root = app.tree().root().unwrap();
        let mut made = |what: &str| {
            app.post(root, what, []);
            (0..3).for_each(|_| drop(app.step()));
            assert_eq!(app.take_log(), Vec::<String>::new());
            app.world.borrow().lands.borrow()[&root].shapes.chunks.len()
        };
        let before = made("go");
        let after = made("away");
        assert!(after - before < 50, "{before} {after}");
    }

    // Run each one in its own process. PACE_WORLD points at a built app with land and a walker.
    #[cfg(target_os = "linux")]
    fn travel(walking: bool) {
        let folder = std::env::var("PACE_WORLD").expect("path to an app with land");
        let package = crate::open_folder(folder.as_ref()).unwrap();
        let mut app = App::start(package, 1).unwrap();
        app.join(1);
        let warmup = if walking { 1200 } else { 180 };
        for _ in 0..warmup {
            app.step();
        }
        let land = app.world().first_land().unwrap();
        let route = (0..=1000).chain((0..1000).rev());
        let trips = if walking { 5 } else { 2 };
        for i in route.cycle().take(trips * 2001) {
            let at = app
                .world()
                .land(land, |lay, dug| {
                    let x = f64::from(i) * if walking { 2.0 } else { lay.wide() };
                    let z = 80.0;
                    let height = lay.nature([x, z]).unwrap().0;
                    if !walking {
                        let from = DVec3::new(x, height + 12.0, z);
                        let _ = lay.ray((from, -DVec3::Y, 32.0), dug);
                    }
                    if i % 100 == 0 {
                        let status = std::fs::read_to_string("/proc/self/status").unwrap();
                        let rss = status
                            .lines()
                            .find(|line| line.starts_with("VmRSS"))
                            .unwrap();
                        eprintln!("{i} {} chunks {rss}", lay.shapes.chunks.len());
                        assert!(lay.shapes.cost <= KEPT);
                    }
                    [x, height + 1.5, z]
                })
                .unwrap();
            if walking {
                {
                    let mut world = app.world.borrow_mut();
                    let tree = &mut world.tree;
                    let people = tree.with("input.person");
                    let person = *people
                        .iter()
                        .find(|id| tree.get(**id, "body.kind").is_some())
                        .unwrap();
                    tree.set(person, "node.place", Some(at.into()));
                    tree.set(person, "body.speed", Some([0.0; 3].into()));
                }
                app.step();
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "measures memory with PACE_WORLD"]
    fn travel_with_rays() {
        travel(false);
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "measures memory with PACE_WORLD"]
    fn travel_with_a_player() {
        travel(true);
    }

    #[test]
    fn ground_first_seen_by_a_ray_is_the_same_when_a_body_arrives() {
        let points = [
            DVec3::ZERO,
            DVec3::Z,
            DVec3::X,
            DVec3::X,
            DVec3::Z,
            DVec3::X + DVec3::Z,
        ];
        let key = [1, 2, 3];
        let mut cache = Surfaces::default();
        cache.insert(key, Some(solids::ground(&points, false)), 2);
        let ray = Ray::new([0.25, 1.0, 0.25].into(), [0.0, -1.0, 0.0].into());
        let hit = |s: &SharedShape| {
            let hit = s.cast_local_ray_and_get_normal(&ray, 2.0, false).unwrap();
            (hit.time_of_impact, hit.normal, hit.feature)
        };
        let light = cache.get(key, false).unwrap().unwrap();
        assert!(light.as_trimesh().unwrap().pseudo_normals().is_none());
        let full = cache.get(key, true).unwrap().unwrap();
        let direct = solids::ground(&points, true);
        let mesh = full.as_trimesh().unwrap();
        assert!(mesh.pseudo_normals().is_some());
        assert_eq!(mesh.flags(), direct.as_trimesh().unwrap().flags());
        assert_eq!(hit(&light), hit(&direct));
        assert_eq!(hit(&full), hit(&direct));
    }

    #[test]
    fn travelling_drops_old_surfaces_and_keeps_each_busy_place() {
        let mut cache = Surfaces::default();
        let home = [0; 3];
        let ball = SharedShape::ball(1.0);
        cache.insert(home, Some(ball.clone()), 2000);
        for x in 1..1000 {
            assert!(cache.get(home, true).unwrap().is_some());
            cache.insert([x, 0, 0], Some(ball.clone()), 2000);
            cache.insert([x, 1, 0], None, 0);
            assert!(cache.cost <= KEPT);
        }
        assert!(cache.get([1, 0, 0], false).is_none());
        assert!(cache.get([999, 1, 0], false).unwrap().is_none());
        cache.retain(|key| *key == home);
        assert_eq!(cache.cost, 2000 + CHUNK_COST);
        cache.retain(|_| false);
        assert_eq!(cache.cost, 0);
    }

    #[test]
    fn soft_land_is_the_default_and_settings_override_the_file() {
        let mut values = BTreeMap::new();
        let soft =
            |values: &BTreeMap<String, Value>| Lay::new(|name| values.get(name), None).land.soft;
        assert!(soft(&values));
        values.insert("terrain.soft".into(), false.into());
        assert!(!soft(&values));
        let changed = |v| Value::Map(BTreeMap::from([("soft".into(), v)]));
        assert!(settings(&changed(1.into())).is_none());
        values.insert("terrain.settings".into(), changed(true.into()));
        assert!(soft(&values));
    }

    #[test]
    fn settings_are_those_of_the_terrain() {
        let mut count = 0;
        for info in &TABLE {
            let Some(name) = property(info) else { continue };
            let Ok(Owner::Engine(known)) = owner(&name) else {
                panic!("{name}");
            };
            let fits = |v: f64| known.check(&Value::Float(v)).is_ok();
            assert!(fits(info.min) && fits(info.max), "{name}");
            assert!(!fits(info.min - 0.01) && !fits(info.max + 0.01), "{name}");
            let first = known.first().and_then(|v| v.number());
            // Without a seed there is no land.
            let wanted = (name != "terrain.seed").then_some(info.default);
            assert_eq!(first, wanted, "{name}");
            count += 1;
        }
        assert_eq!(count, TABLE.len() - 3);
    }
}

#[cfg(target_arch = "wasm32")]
impl Lay {
    pub fn recipe(&self) -> Vec<u8> {
        let (values, map) = &self.inputs;
        postcard::to_stdvec(&(values, map.as_ref().map(|m| m.write()))).unwrap()
    }

    pub fn from_recipe(bytes: &[u8]) -> Option<Land> {
        let (values, bytes): (BTreeMap<String, Value>, Option<Vec<u8>>) =
            postcard::from_bytes(bytes).ok()?;
        let mut maps = Maps::new();
        if let Some(bytes) = bytes {
            let name = values.get("terrain.map")?.text()?;
            maps.insert(
                name.to_owned(),
                lohko_terrain::drawn::Map::read(&bytes)?.into(),
            );
        }
        Some(Self::new(|name| values.get(name), Some(&maps)).land)
    }
}
