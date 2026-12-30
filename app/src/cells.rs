//! The blocks of a node with `cells`: what scripts do to them, and the rounds in which rules
//! change them. A round looks at the blocks as they were, and then changes all at once.

use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    sync::Arc,
};

use serde::{Deserialize, Serialize};

use crate::{
    blocks::{Around, Blocks, MIXED, Plan, Set, States, WHOLE},
    clips::Playing,
    grid::{self, AIR, Corner, EMPTY, FAR, Grid, Within},
    host::{Message, World, chance},
    land::is_land,
    models::{VOXELS, Voxels},
    tree::Id,
    value::Value,
};

/// In one shape.
pub(crate) const MOST_CELLS: f64 = 1e6;
pub(crate) const TOO_MANY: &str = "a shape can have 1000000 blocks, not more";
/// Cells of land that are looked at one by one.
const MOST_DUG: f64 = 1e5;
/// That wait for rules.
const MOST_WAITING: usize = 2_000_000;
/// How many cells rules look at in a step. After more than that they rest.
const PACE: usize = 20_000;

/// A cell: its level and its lowest corner, in voxels.
pub(crate) type Place = (u8, Corner);

/// The clip of a block that has just changed its state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Moving {
    pub since: i64,
    pub clip: String,
    /// It runs from its end to its beginning.
    pub back: bool,
}

/// What a refused message takes back. A copy costs little.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct State {
    pub grid: Grid,
    #[serde(with = "pairs")]
    nodes: Arc<BTreeMap<Place, Id>>,
    #[serde(with = "pairs")]
    pub moving: Arc<BTreeMap<Place, Moving>>,
    /// Another one after each change, for those who keep a picture of it.
    #[serde(skip)]
    pub stamp: u64,
}

/// JSON has only text as keys.
mod pairs {
    use super::*;
    use serde::{Deserializer, Serializer};

    pub fn serialize<S: Serializer, T: Serialize>(
        map: &Arc<BTreeMap<Place, T>>,
        to: S,
    ) -> Result<S::Ok, S::Error> {
        to.collect_seq(map.iter())
    }

    pub fn deserialize<'a, D: Deserializer<'a>, T: Deserialize<'a>>(
        from: D,
    ) -> Result<Arc<BTreeMap<Place, T>>, D::Error> {
        let all = Vec::<(Place, T)>::deserialize(from)?;
        Ok(Arc::new(all.into_iter().collect()))
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Field {
    pub state: State,
    /// The cells that rules must look at, by how often those rules hold.
    waiting: BTreeMap<u32, Vec<Place>>,
    /// Steps in which rules held.
    clock: u64,
    /// Steps to wait after much work.
    rest: u32,
    /// Too much has changed at once, and no rule holds any more.
    stopped: bool,
}

/// In voxels.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Shape {
    Box([f64; 3], [f64; 3]),
    Ball([f64; 3], f64),
}

impl Field {
    /// Adds the numbers that it has.
    pub fn numbers(&self, to: &mut BTreeSet<u16>) {
        let grid = &self.state.grid;
        grid.each(grid.bounds(), 0, &mut |_, _, n| _ = to.insert(n));
    }
}

impl Shape {
    fn cell((level, at): Place) -> Self {
        Self::Box(
            at.map(f64::from),
            at.map(|v| f64::from(v) + f64::from(1 << level)),
        )
    }

    /// The cells of a level around it.
    fn bounds(&self, level: u8) -> Result<[Corner; 2], String> {
        let (low, high) = match *self {
            Self::Box(low, high) => (low, high),
            Self::Ball(at, r) => (at.map(|v| v - r), at.map(|v| v + r)),
        };
        let far = f64::from(FAR);
        // Written so that a place without a value is too far as well.
        let fits = low.iter().all(|v| *v >= -far) && high.iter().all(|v| *v <= far);
        if !fits {
            return Err("blocks are at most 32 km from their node".into());
        }
        let size = 1 << level;
        Ok([
            grid::corner(low.map(|v| v.floor() as i32), level),
            grid::corner(high.map(|v| v.ceil() as i32 + size - 1), level),
        ])
    }

    /// About how many cells of a level it takes.
    pub fn cells(&self, level: u8) -> f64 {
        let size = f64::from(1 << level);
        let around = match self {
            Self::Box(low, high) => (0..3).map(|a| high[a] - low[a]).collect::<Vec<_>>(),
            Self::Ball(_, r) => vec![r * 2.0; 3],
        };
        around.iter().map(|v| (v / size).max(1.0)).product()
    }

    /// Does it have the middles of the cells of a level that are in a larger cell?
    fn within(&self, at: Corner, size: u8, level: u8) -> Within {
        let half = f64::from(1 << level) / 2.0;
        let first = at.map(|v| f64::from(v) + half);
        let last = at.map(|v| f64::from(v) + f64::from(1 << size) - half);
        match self {
            Self::Box(low, high) => {
                if (0..3).any(|a| last[a] < low[a] || first[a] >= high[a]) {
                    return Some(false);
                }
                let all = (0..3).all(|a| first[a] >= low[a] && last[a] < high[a]);
                all.then_some(true)
            }
            Self::Ball(middle, r) => {
                let (mut near, mut far) = (0.0, 0.0);
                for a in 0..3 {
                    let (from, to) = (first[a] - middle[a], last[a] - middle[a]);
                    far += from.abs().max(to.abs()).powi(2);
                    near += from.max(-to).max(0.0).powi(2);
                }
                if near > r * r {
                    return Some(false);
                }
                (far <= r * r).then_some(true)
            }
        }
    }

    /// Does it take any cell of a level in a larger one?
    fn touches(&self, at: Corner, size: u8, level: u8) -> bool {
        match self.within(at, size, level) {
            Some(all) => all,
            None if size <= level => false,
            None => (0..8).any(|i| self.touches(grid::octant(at, size - 1, i), size - 1, level)),
        }
    }
}

/// What to do with the cells of a shape.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Work<'a> {
    Fill(u16),
    /// Only where there is a block of the same size. What the states don't name stays.
    Paint(u16, &'a States),
    /// Breaks blocks down to a level, if there is one.
    Dig(Option<u8>),
    /// Land is again as its seed makes it.
    Restore,
}

impl State {
    /// The block at a voxel, and its cell.
    pub fn at(&self, blocks: &Blocks, at: Corner) -> Option<(u16, Place)> {
        let number = self.grid.get(at, 0)?;
        let level = blocks.level(number)?;
        Some((number, (level, grid::corner(at, level))))
    }

    /// The number of a cell as rules see it.
    pub fn seen(&self, blocks: &Blocks, at: Corner, level: u8) -> u16 {
        // What is too far away is neither empty nor anything else.
        if at.iter().any(|v| !(-FAR..FAR).contains(v)) {
            return MIXED;
        }
        match self.grid.get(at, level) {
            Some(EMPTY | AIR) => EMPTY,
            Some(number) if blocks.level(number) >= Some(level) => number,
            // Some of it was dug from the land, and the rest was always empty.
            None if self.grid.all(at, level, &|n| matches!(n, EMPTY | AIR)) => EMPTY,
            _ => MIXED,
        }
    }

    /// Breaks a block where something touches it, down to a level. What is empty in it becomes
    /// `none`.
    pub fn split(
        &mut self,
        blocks: &Blocks,
        (number, (level, at)): (u16, Place),
        to: u8,
        none: u16,
        touches: &dyn Fn(Corner, u8) -> bool,
    ) {
        let Some(parts) = blocks.parts_at(number, at).filter(|_| level > to) else {
            return;
        };
        for (i, part) in parts.into_iter().enumerate() {
            let place = (level - 1, grid::octant(at, level - 1, i));
            let new = if part == EMPTY { none } else { part };
            self.grid.set(place.1, place.0, new);
            if part != EMPTY && touches(place.1, place.0) {
                self.split(blocks, (part, place), to, none, touches);
            }
        }
    }

    /// What is drawn and solid by itself in a box, as the cells of the grid: of a block with parts
    /// these come one by one.
    pub fn leaves(&self, blocks: &Blocks, bounds: [Corner; 2], f: &mut dyn FnMut(Corner, u8, u16)) {
        self.grid.each(bounds, 0, &mut |at, size, number| {
            let Some(shown) = blocks.shown(number) else {
                return;
            };
            let level = shown.level;
            if shown.whole {
                return f(at, size, number);
            }
            let mut one = |at| {
                blocks.leaves(number, (level, at), bounds, &mut |n, (level, at)| {
                    f(at, level, n)
                });
            };
            if size >= level {
                grid::cells(at, size, level, bounds).for_each(one);
            } else if grid::corner(at, level) == at {
                one(at);
            }
        });
    }

    /// Is a cell full, so that nothing is seen through it?
    pub fn covers(&self, blocks: &Blocks, (level, at): Place) -> bool {
        let Some(number) = self.grid.get(at, level) else {
            return false;
        };
        let Some(own) = blocks.level(number) else {
            return false;
        };
        if own <= level || blocks.is_dense(number) {
            return blocks.is_dense(number);
        }
        let whole = (own, grid::corner(at, own));
        blocks.is_dense(blocks.part_with(number, whole, (level, at)))
    }

    /// How much of a cell is of a set, in parts of [`WHOLE`], as far as one can see three sizes
    /// down. `ground` tells of land where nothing was changed.
    fn share(
        &self,
        blocks: &Blocks,
        (level, at): Place,
        set: &Set,
        ground: &dyn Fn(Corner, u8) -> bool,
    ) -> u32 {
        struct Look<'a>(&'a Blocks, &'a Set);
        impl Look<'_> {
            fn below(&self, level: u8, all: u32, f: &mut dyn FnMut(usize) -> u32) -> u32 {
                if level == 0 || all < 8 {
                    return 0;
                }
                (0..8).map(f).sum()
            }

            /// Of a cell in a block that is as large or larger.
            fn block(&self, number: u16, place: Place, cell: Place, all: u32) -> u32 {
                let Self(blocks, set) = self;
                if set.has(blocks.seen_at(number, place.1)) {
                    return all;
                }
                let (level, at) = place;
                let Some(parts) = blocks.parts_at(number, at) else {
                    return 0;
                };
                let part = |i: usize| (parts[i], (level - 1, grid::octant(at, level - 1, i)));
                if level > cell.0 {
                    let i =
                        (0..3).fold(0, |i, a| i | ((cell.1[a] >> (level - 1) & 1) as usize) << a);
                    let (number, place) = part(i);
                    return self.block(number, place, cell, all);
                }
                self.below(level, all, &mut |i| {
                    let (number, place) = part(i);
                    self.block(number, place, place, all / 8)
                })
            }

            fn cell(
                &self,
                grid: &Grid,
                (level, at): Place,
                all: u32,
                ground: &dyn Fn(Corner, u8) -> bool,
            ) -> u32 {
                let Self(blocks, set) = self;
                if at.iter().any(|v| !(-FAR..FAR).contains(v)) {
                    return 0;
                }
                let number = grid.get(at, level);
                match (number, number.and_then(|n| blocks.level(n))) {
                    (Some(n), None) if n != EMPTY || !ground(at, level) => {
                        return if set.has(EMPTY) { all } else { 0 };
                    }
                    (Some(n), Some(own)) if own >= level => {
                        return self.block(n, (own, grid::corner(at, own)), (level, at), all);
                    }
                    _ => {}
                }
                self.below(level, all, &mut |i| {
                    let place = (level - 1, grid::octant(at, level - 1, i));
                    self.cell(grid, place, all / 8, ground)
                })
            }
        }
        Look(blocks, set).cell(&self.grid, (level, at), WHOLE, ground)
    }

    /// Whole blocks in a box, each with its number.
    pub fn blocks(&self, blocks: &Blocks, bounds: [Corner; 2], f: &mut dyn FnMut(u16, Place)) {
        self.grid.each(bounds, 0, &mut |at, size, number| {
            let Some(level) = blocks.level(number) else {
                return;
            };
            if size >= level {
                for at in grid::cells(at, size, level, bounds) {
                    f(number, (level, at));
                }
            } else if grid::corner(at, level) == at {
                f(number, (level, at));
            }
        });
    }
}

/// The keys of a map that touch a box.
fn inside<T>(map: &BTreeMap<Place, T>, [low, high]: [Corner; 2]) -> Vec<Place> {
    let levels = map.keys().next().zip(map.keys().next_back());
    let Some(((first, _), (last, _))) = levels else {
        return Vec::new();
    };
    let of_level = |level: u8| {
        let size = 1 << level;
        let from = (level, [low[0] - size + 1, i32::MIN, i32::MIN]);
        let to = (level, [high[0], i32::MIN, i32::MIN]);
        let touches = move |at: &Corner| (0..3).all(|a| at[a] < high[a] && at[a] + size > low[a]);
        let keys = map.range(from..to).map(|(k, _)| *k);
        keys.filter(move |(_, at)| touches(at))
    };
    (*first..=*last).flat_map(of_level).collect()
}

impl Field {
    pub fn awake(&self) -> bool {
        !self.state.moving.is_empty() || self.waiting.values().any(|w| !w.is_empty())
    }

    /// Something in a box has changed: rules must look at it, and at what is beside it.
    fn wake(&mut self, plan: &Plan, blocks: &Blocks, [low, high]: [Corner; 2]) {
        if self.stopped {
            return;
        }
        for &level in plan.levels.keys() {
            let size = 1 << level;
            let bounds = [
                low.map(|v| (v - size).max(-FAR)),
                high.map(|v| (v + size).min(FAR)),
            ];
            // So that the emptiness around it is seen.
            self.state.grid.grow(bounds[0], bounds[1]);
            let waiting = &mut self.waiting;
            self.state
                .grid
                .each(bounds, level, &mut |at, wide, number| {
                    let number = if number == AIR { EMPTY } else { number };
                    let whole = number == EMPTY || blocks.level(number) == Some(level);
                    if wide < level || !whole {
                        return;
                    }
                    let Some(about) = plan.about(level, number) else {
                        return;
                    };
                    for &every in &about.every {
                        let cells = grid::cells(at, wide, level, bounds).map(|at| (level, at));
                        waiting.entry(every).or_default().extend(cells);
                    }
                });
        }
    }

    /// The same for many cells. Those that several of them touch are looked up once.
    fn wake_all(
        &mut self,
        plan: &Plan,
        blocks: &Blocks,
        places: impl Iterator<Item = Place> + Clone,
        all: Option<[Corner; 2]>,
    ) {
        let Some([low, high]) = all.filter(|_| !self.stopped) else {
            return;
        };
        for &level in plan.levels.keys() {
            let size = 1 << level;
            let near = |low: Corner, high: Corner| {
                [
                    low.map(|v| (v - size).max(-FAR)),
                    high.map(|v| (v + size).min(FAR)),
                ]
            };
            let [low, high] = near(low, high);
            self.state.grid.grow(low, high);
            // A bit for each cell, 16 by 16 by 16 together.
            let chunk = level + 4;
            let mut chunks = BTreeMap::<Corner, Box<[u16; 256]>>::new();
            for (own, at) in places.clone() {
                let bounds = near(at, at.map(|v| v + (1 << own)));
                let from = grid::corner(bounds[0], chunk);
                for at in grid::cells(from, 22, chunk, bounds) {
                    let marks = chunks.entry(at).or_insert_with(|| Box::new([0; 256]));
                    for cell in grid::cells(at, chunk, level, bounds) {
                        let [x, y, z] = [0, 1, 2].map(|a| ((cell[a] - at[a]) >> level) as usize);
                        marks[y << 4 | z] |= 1 << x;
                    }
                }
            }
            for (at, marks) in chunks {
                let end = at.map(|v| v + (1 << chunk));
                let bounds = [at, end];
                self.state
                    .grid
                    .each(bounds, level, &mut |from, wide, number| {
                        let number = if number == AIR { EMPTY } else { number };
                        let whole = number == EMPTY || blocks.level(number) == Some(level);
                        let about = plan.about(level, number).filter(|_| wide >= level && whole);
                        let Some(about) = about else { return };
                        for cell in grid::cells(from, wide, level, bounds) {
                            let [x, y, z] =
                                [0, 1, 2].map(|a| ((cell[a] - at[a]) >> level) as usize);
                            if marks[y << 4 | z] >> x & 1 == 1 {
                                for every in &about.every {
                                    self.waiting.entry(*every).or_default().push((level, cell));
                                }
                            }
                        }
                    });
            }
        }
    }

    /// Each one once, in a fixed order.
    fn sort(&mut self) {
        for waiting in self.waiting.values_mut() {
            waiting.sort_unstable();
            waiting.dedup();
        }
        self.waiting.retain(|_, w| !w.is_empty());
    }

    /// Clips of blocks that are still there, and nodes likewise. Numbers may be others now.
    fn sound(&self) -> bool {
        let far = |(level, at): &Place| {
            *level > 8
                || grid::corner(*at, *level) != *at
                || at.iter().any(|v| !(-FAR..FAR).contains(v))
        };
        let waiting = self.waiting.values().flatten();
        !waiting
            .chain(self.state.nodes.keys())
            .chain(self.state.moving.keys())
            .any(far)
    }
}

/// The middle of the floor of a cell, in metres.
pub(crate) fn floor((level, at): Place) -> [f64; 3] {
    let half = f64::from(1 << level) / 2.0;
    let [x, y, z] = at.map(f64::from);
    [x + half, y, z + half].map(|v| v / VOXELS)
}

/// A round changes this: where, from what, to what, and by which rule.
struct Turn<'a> {
    place: Place,
    old: u16,
    new: u16,
    rule: &'a str,
    tells: Option<&'a str>,
}

impl World {
    /// The rules that hold in a node.
    fn plan(&mut self, id: Id) -> Rc<Plan> {
        let names: Vec<String> = match self.tree.get(id, "cells.rules") {
            Some(Value::List(list)) => list.iter().filter_map(|v| Some(v.text()?.into())).collect(),
            _ => Vec::new(),
        };
        if let Some(plan) = self.plans.get(&names) {
            return plan.clone();
        }
        let short: Vec<&str> = names.iter().map(String::as_str).collect();
        let plan = Rc::new(Plan::new(&short, &self.sets));
        self.plans.insert(names, plan.clone());
        plan
    }

    /// The number of a block, and what it takes to change a node's blocks.
    pub fn block(&self, id: Id, block: &str, states: &States, old: u16) -> Result<u16, String> {
        self.may(id)?;
        if self.tree.get(id, "cells.size").is_none() {
            return Err(format!("{} has no `cells`", self.called(id)));
        }
        let finest = self.tree.get(id, "cells.size").and_then(Value::number);
        let known = block == "empty" || self.blocks.known(block).is_ok();
        let cell = finest.filter(|_| !known).and_then(|size| {
            let level = level_of(size)?;
            self.blocks.cell(block, level, is_land(&self.tree, id))
        });
        if let Some(number) = cell {
            return match states.keys().next() {
                Some(name) => Err(format!("`{block}` has no state `{name}`")),
                None => Ok(number),
            };
        }
        let number = self.blocks.number(block, states, old)?;
        let size = self
            .blocks
            .level(number)
            .map(|l| f64::from(1 << l) / VOXELS);
        if size < finest && size.is_some() {
            let called = self.called(id);
            return Err(format!("`{block}` is smaller than the cells of {called}"));
        }
        Ok(number)
    }

    /// The level down to which a script may break blocks, from a size in voxels.
    pub fn dig_size(&self, id: Id, size: &Value) -> Result<u8, String> {
        let level = match size {
            Value::Int(n) => (0..=8).find(|l| 1i64 << l == *n),
            _ => None,
        };
        let level = level.ok_or("`size` is a power of two from 1 to 256, in voxels")?;
        let finest = self.tree.get(id, "cells.size").and_then(Value::number);
        if finest.is_some_and(|f| f64::from(1u32 << level) / VOXELS < f) {
            let called = self.called(id);
            return Err(format!("`size` is smaller than the cells of {called}"));
        }
        Ok(level)
    }

    /// The block at a place in a node, in metres from it.
    pub fn block_at(&self, id: Id, at: [f64; 3]) -> Result<Option<(u16, Place)>, String> {
        if !self.tree.has(id) {
            return Err("the node is gone".into());
        }
        let at = voxel(at)?;
        let field = self.fields.get(&id);
        Ok(field.and_then(|f| f.state.at(&self.blocks, at)))
    }

    /// How many cubic metres of each block are in a shape, and in how many blocks.
    pub fn volumes(&self, id: Id, shape: Shape) -> Result<BTreeMap<u16, (f64, usize)>, String> {
        if !self.tree.has(id) {
            return Err("the node is gone".into());
        }
        let bounds = shape.bounds(0)?;
        let mut all = BTreeMap::<u16, (f64, usize)>::new();
        let Some(field) = self.fields.get(&id) else {
            return Ok(all);
        };
        let mut count = 0.0;
        field
            .state
            .blocks(&self.blocks, bounds, &mut |number, (level, at)| {
                count += 1.0;
                if count > MOST_CELLS || number == AIR {
                    return;
                }
                let wide = f64::from(1 << level);
                let much = match shape {
                    Shape::Box(low, high) => (0..3)
                        .map(|a| {
                            let from = f64::from(at[a]);
                            ((from + wide).min(high[a]) - from.max(low[a])).max(0.0)
                        })
                        .product(),
                    // Those whose middle is in it.
                    Shape::Ball(..) if shape.within(at, level, level) == Some(true) => wide.powi(3),
                    Shape::Ball(..) => 0.0,
                };
                if much > 0.0 {
                    let one = all.entry(number).or_default();
                    *one = (one.0 + much / VOXELS.powi(3), one.1 + 1);
                }
            });
        if count > MOST_CELLS {
            return Err(TOO_MANY.into());
        }
        Ok(all)
    }

    /// Puts one block, for a script. The states that it doesn't name stay as they are.
    pub fn put(
        &mut self,
        id: Id,
        at: [f64; 3],
        block: &str,
        states: &States,
    ) -> Result<(), String> {
        let old = self.block_at(id, at)?;
        let number = self.block(id, block, states, old.map_or(EMPTY, |(n, _)| n))?;
        let voxel = voxel(at)?;
        let place = match (self.blocks.level(number), old) {
            (Some(level), _) => (level, grid::corner(voxel, level)),
            (None, Some((_, place))) => place,
            (None, None) => match self.land_level(id) {
                Some(level) => (level, grid::corner(voxel, level)),
                // Smaller ones can't be there: the voxel is empty.
                None => return Ok(()),
            },
        };
        let was = old.filter(|(_, p)| *p == place).map(|(n, _)| n);
        if was == Some(number) {
            return Ok(());
        }
        let work = if number == EMPTY {
            Work::Dig(None)
        } else {
            Work::Fill(number)
        };
        self.shape(id, Shape::cell(place), work, was)?;
        Ok(())
    }

    /// Writes the voxels of a model as cells of their materials, turned by quarters, with the
    /// model's 0 at a place. Or nothing, if that can't be. Gives how many cells there are.
    pub fn paste(
        &mut self,
        id: Id,
        voxels: &Voxels,
        at: [f64; 3],
        quarters: u8,
    ) -> Result<usize, String> {
        self.block(id, "empty", &States::new(), 0)?;
        let size = self.tree.get(id, "cells.size").and_then(Value::number);
        let level = size.and_then(level_of).unwrap_or(0);
        let side = 1i32 << level;
        // To a corner of a cell.
        let to = at.map(|v| (v * VOXELS / f64::from(side)).round() * f64::from(side));
        let far = f64::from(FAR / 2);
        if !to.iter().all(|v| v.abs() <= far) {
            return Err("blocks are at most 32 km from their node".into());
        }
        let to = to.map(|v| v as i32);
        // What the voxels of each cell are made of.
        let mut cells: BTreeMap<Corner, BTreeMap<&str, i32>> = BTreeMap::new();
        for ([x, y, z], name) in voxels {
            // The front of a model is +z in its file, and ahead is -z.
            let (x, z) = (-x - 1, -z - 1);
            let (x, z) = match quarters {
                0 => (x, z),
                1 => (z, -x - 1),
                2 => (-x - 1, -z - 1),
                _ => (-z - 1, x),
            };
            let cell = grid::corner([to[0] + x, to[1] + y, to[2] + z], level);
            *cells.entry(cell).or_default().entry(name).or_default() += 1;
        }
        let mut rows: Vec<(u16, Corner, i32)> = Vec::new();
        let mut numbers: BTreeMap<&str, u16> = BTreeMap::new();
        // Along x, so that cells beside each other are one shape.
        let mut order: Vec<_> = cells.into_iter().collect();
        order.sort_by_key(|([x, y, z], _)| [*y, *z, *x]);
        let mut count = 0;
        for (cell, of) in order {
            // One that is less than half full stays as it was.
            if i64::from(of.values().sum::<i32>()) * 2 < 1i64 << (3 * level) {
                continue;
            }
            let most = of
                .iter()
                .max_by_key(|(name, n)| (**n, std::cmp::Reverse(**name)));
            let Some((name, _)) = most else { continue };
            let number = match numbers.get(name) {
                Some(number) => *number,
                None => {
                    let number = self.blocks.cell(name, level, is_land(&self.tree, id));
                    let number = number.ok_or_else(|| format!("there is no material `{name}`"))?;
                    numbers.insert(name, number);
                    number
                }
            };
            count += 1;
            match rows.last_mut() {
                Some((n, [x, y, z], long)) if *n == number && [*x + *long, *y, *z] == cell => {
                    *long += side;
                }
                _ => rows.push((number, cell, side)),
            }
        }
        let (mark, before) = (
            self.tree.mark(),
            self.fields.get(&id).map(|f| f.state.clone()),
        );
        let touched = self.touched.len();
        for (number, low, long) in rows {
            let high = [low[0] + long, low[1] + side, low[2] + side];
            let shape = Shape::Box(low.map(f64::from), high.map(f64::from));
            if let Err(why) = self.shape(id, shape, Work::Fill(number), None) {
                // A script can catch this, and must not find what is half made.
                self.tree.undo(mark);
                self.touched.truncate(touched);
                self.fields.entry(id).or_default().state = before.unwrap_or_default();
                self.cells_restored(id);
                return Err(why);
            }
        }
        Ok(count)
    }

    /// Changes all blocks in a shape, or nothing if that can't be. Gives how many of each number
    /// were taken away. `was` is the block that is the only one there, if there is one.
    pub fn shape(
        &mut self,
        id: Id,
        shape: Shape,
        work: Work,
        was: Option<u16>,
    ) -> Result<BTreeMap<u16, usize>, String> {
        let state = self.fields.get(&id).map(|f| f.state.clone());
        let mark = self.tree.mark();
        let done = self.shaped(id, shape, work, was);
        match (&done, state) {
            (Ok(_), before) => {
                let before = before.unwrap_or_default();
                if let Some(doing) = &mut self.doing {
                    doing.cells.entry(id).or_insert(before);
                }
            }
            // A script can catch this, and must not find what is half made.
            (Err(_), before) => {
                self.tree.undo(mark);
                self.fields.entry(id).or_default().state = before.unwrap_or_default();
            }
        }
        done
    }

    /// Takes away all that was dug and built on the land of a node.
    pub fn restore_all(&mut self, id: Id) -> Result<(), String> {
        self.land_level(id)
            .ok_or("only a node with land can restore it")?;
        let Some(field) = self.fields.get_mut(&id) else {
            return Ok(());
        };
        let before = field.state.clone();
        let bounds = before.grid.bounds();
        // Its nodes go with the blocks that they are for: see `follow`.
        field.state.grid = Grid::default();
        field.state.moving = Arc::default();
        if let Some(doing) = &mut self.doing {
            doing.cells.entry(id).or_insert(before);
        }
        self.touched.push((id, bounds));
        self.tree.blocks(id, bounds);
        self.cells_changed(id, bounds);
        Ok(())
    }

    fn shaped(
        &mut self,
        id: Id,
        shape: Shape,
        work: Work,
        was: Option<u16>,
    ) -> Result<BTreeMap<u16, usize>, String> {
        let blocks = self.blocks.clone();
        if work == Work::Restore {
            let level = self
                .land_level(id)
                .ok_or("only a node with land can restore it")?;
            let bounds = shape.bounds(level)?;
            let Some(field) = self.fields.get_mut(&id) else {
                return Ok(BTreeMap::new());
            };
            let grid = &mut field.state.grid;
            if !grid.has(bounds) {
                return Ok(BTreeMap::new());
            }
            let within = |at, size| shape.within(at, size, level);
            grid.fill(bounds, level, &within, &|_| Some(EMPTY));
            self.touched.push((id, bounds));
            self.tree.blocks(id, bounds);
            self.cells_changed(id, bounds);
            return Ok(BTreeMap::new());
        }
        let level = match work {
            Work::Fill(n) | Work::Paint(n, _) => blocks.level(n).unwrap_or(0),
            Work::Dig(size) => size.unwrap_or(0),
            Work::Restore => 0,
        };
        let [mut low, mut high] = shape.bounds(level)?;
        let land = self.land_level(id);
        // What is left where something goes away.
        let none = if land.is_some() { AIR } else { EMPTY };
        let ground = self.ground_in(id, shape, work, false)?;
        let state = &mut self.fields.entry(id).or_default().state;

        // Blocks with parts break where they are touched.
        let to = match work {
            Work::Fill(_) => Some(level),
            Work::Dig(size) => size,
            Work::Paint(..) | Work::Restore => None,
        };
        if let Some(to) = to.filter(|_| blocks.breaking) {
            let (mut touched, mut count) = (Vec::new(), 0.0);
            state.blocks(&blocks, [low, high], &mut |number, place| {
                count += 1.0;
                let (own, at) = place;
                if count <= MOST_CELLS
                    && own > to
                    && blocks.shown(number).is_some_and(|s| s.breaks)
                    && shape.within(at, own, to) != Some(true)
                    && shape.touches(at, own, to)
                {
                    touched.push((number, place));
                }
            });
            if count > MOST_CELLS {
                return Err(TOO_MANY.into());
            }
            let touches =
                |at, size| shape.within(at, size, to) != Some(true) && shape.touches(at, size, to);
            for (number, (own, at)) in touched {
                state.split(&blocks, (number, (own, at)), to, none, &touches);
                (0..3).for_each(|a| {
                    low[a] = low[a].min(at[a]);
                    high[a] = high[a].max(at[a] + (1 << own));
                });
            }
        }

        // What goes away: blocks whose middle is in it, and larger ones that a new one touches.
        let (mut gone, mut whole) = (BTreeMap::<u16, usize>::new(), Vec::new());
        let mut count = 0.0;
        if !matches!(work, Work::Paint(..)) {
            state.blocks(&blocks, [low, high], &mut |number, (own, at)| {
                count += 1.0;
                if count > MOST_CELLS {
                    return;
                }
                let dig = matches!(work, Work::Dig(_));
                let takes = if own > level && !dig {
                    shape.touches(at, own, level)
                } else if let (Work::Dig(Some(to)), true) = (
                    work,
                    own > level && blocks.shown(number).is_some_and(|s| s.breaks),
                ) {
                    // It would have been broken if only some of it went.
                    shape.within(at, own, to) == Some(true)
                } else {
                    let at_level = if dig { own } else { level };
                    let cell = grid::corner(at, at_level);
                    shape.within(cell, at_level, at_level) == Some(true)
                };
                if takes {
                    *gone.entry(number).or_default() += 1;
                    if own > level || matches!(work, Work::Dig(Some(_))) {
                        whole.push((own, at));
                    }
                }
            });
        }
        if count > MOST_CELLS {
            return Err(TOO_MANY.into());
        }
        if work == Work::Dig(None) {
            let levels: BTreeSet<u8> = gone.keys().filter_map(|n| blocks.level(*n)).collect();
            for own in levels {
                let within = |at, size| shape.within(at, size, own);
                let bounds = shape.bounds(own)?;
                (0..3).for_each(|a| {
                    low[a] = low[a].min(bounds[0][a]);
                    high[a] = high[a].max(bounds[1][a]);
                });
                state.grid.fill(bounds, own, &within, &|old| {
                    (blocks.level(old?) == Some(own)).then_some(none)
                });
            }
        } else {
            for (own, at) in whole {
                state.grid.set(at, own, none);
                (0..3).for_each(|a| {
                    low[a] = low[a].min(at[a]);
                    high[a] = high[a].max(at[a] + (1 << own));
                });
            }
            let within = |at, size| shape.within(at, size, level);
            match work {
                Work::Paint(new, states) => {
                    for &level in blocks.levels(new) {
                        let within = |at, size| shape.within(at, size, level);
                        let bounds = shape.bounds(level)?;
                        (0..3).for_each(|a| {
                            low[a] = low[a].min(bounds[0][a]);
                            high[a] = high[a].max(bounds[1][a]);
                        });
                        state.grid.fill(bounds, level, &within, &|old| {
                            let old = old.filter(|n| blocks.level(*n) == Some(level))?;
                            blocks.painted(new, states, old)
                        });
                    }
                }
                Work::Fill(new) => state.grid.fill([low, high], level, &within, &|_| Some(new)),
                Work::Dig(_) | Work::Restore => {}
            }
        }
        if let (Some(own), false) = (land, ground.is_empty()) {
            for (at, number) in ground {
                let new = match work {
                    Work::Paint(new, _) => new,
                    _ => {
                        *gone.entry(number).or_default() += 1;
                        AIR
                    }
                };
                state.grid.set(at, own, new);
            }
            let bounds = shape.bounds(own)?;
            (0..3).for_each(|a| {
                low[a] = low[a].min(bounds[0][a]);
                high[a] = high[a].max(bounds[1][a]);
            });
        }
        let bounds = [low, high];
        let one = match (was, work) {
            (Some(old), Work::Fill(new)) => Some((old, new)),
            _ => None,
        };
        let mut told = Vec::new();
        self.follow(id, bounds, one, &mut told)?;
        self.tell_made(told)?;
        self.touched.push((id, bounds));
        self.tree.blocks(id, bounds);
        self.cells_changed(id, bounds);
        Ok(gone)
    }

    /// The level of the smallest cells of a node with land.
    pub fn land_level(&self, id: Id) -> Option<u8> {
        let size = self.tree.get(id, "cells.size").and_then(Value::number);
        size.filter(|_| is_land(&self.tree, id)).and_then(level_of)
    }

    /// Building asks for block volumes including land. Any positive volume
    /// counts, even in a partly filled box, except water, which gives way.
    pub fn occupied(&self, id: Id, place: Place) -> bool {
        let shape = Shape::cell(place);
        self.volumes(id, shape)
            .is_ok_and(|v| v.keys().any(|&n| self.blocks.named(n).0 != "water"))
            || self
                .ground_in(id, shape, Work::Dig(None), true)
                .is_ok_and(|cells| !cells.is_empty())
    }

    /// The cells of untouched ground in a shape that are dug or painted, with their numbers.
    fn ground_in(
        &self,
        id: Id,
        shape: Shape,
        work: Work<'_>,
        first_only: bool,
    ) -> Result<Vec<(Corner, u16)>, String> {
        let Some(level) = self.land_level(id) else {
            return Ok(Vec::new());
        };
        match work {
            Work::Fill(_) => return Ok(Vec::new()),
            Work::Paint(new, _) if self.blocks.level(new) != Some(level) => return Ok(Vec::new()),
            _ => {}
        }
        if shape.cells(level) > MOST_DUG {
            return Err(format!(
                "{MOST_DUG} cells of land can change at once, not more"
            ));
        }
        let bounds = shape.bounds(level)?;
        let grid = self.fields.get(&id).map(|f| &f.state.grid);
        let half = (1 << level) / 2;
        let found = self.land(id, |lay, _| {
            let mut all = Vec::new();
            for at in grid::cells([-FAR; 3], 21, level, bounds) {
                let untouched = grid.is_none_or(|g| g.get(at, level) == Some(EMPTY));
                if !untouched || shape.within(at, level, level) != Some(true) {
                    continue;
                }
                let material = lay.natural(at.map(|v| v + half));
                let number = material.and_then(|m| self.blocks.of_land(m, level));
                if let Some(number) = number {
                    all.push((at, number));
                    if first_only {
                        break;
                    }
                }
            }
            all
        });
        Ok(found.unwrap_or_default())
    }

    /// How many cubic metres of each material of untouched land are in a shape, and in how many cells.
    pub fn untouched(&self, id: Id, shape: Shape) -> Result<BTreeMap<u16, (f64, usize)>, String> {
        let mut all = BTreeMap::<u16, (f64, usize)>::new();
        let wide = f64::from(1 << self.land_level(id).unwrap_or(0)) / VOXELS;
        for (_, number) in self.ground_in(id, shape, Work::Dig(None), false)? {
            let one = all.entry(number).or_default();
            *one = (one.0 + wide.powi(3), one.1 + 1);
        }
        Ok(all)
    }

    /// The material at a place in a node, in metres from it. None if nothing is there.
    pub fn material_at(&self, id: Id, at: [f64; 3]) -> Result<Option<String>, String> {
        if let Some((number, place)) = self.block_at(id, at)? {
            let number = self.blocks.part_with(number, place, (0, voxel(at)?));
            if number == EMPTY {
                return Ok(None);
            }
            let look = self.blocks.shown(number).map(|s| {
                let of_model = s.model.as_ref().and_then(|l| l.material.clone());
                s.material.clone().or(of_model)
            });
            let name = || self.blocks.named(number).0.to_owned();
            return Ok(Some(look.flatten().unwrap_or_else(name)));
        }
        let voxel = voxel(at)?;
        let dug = self.fields.get(&id).map(|f| f.state.grid.get(voxel, 0));
        let found = self.land(id, |lay, own| {
            let ground = lay.natural(voxel).filter(|_| dug != Some(Some(AIR)));
            ground.and_then(crate::land::name).or_else(|| {
                let wet = lay.water(at.into(), own).is_some_and(|top| at[1] < top);
                wet.then_some("water")
            })
        });
        Ok(found.flatten().map(str::to_owned))
    }

    /// Is untouched ground in a cell?
    fn is_ground(&self, id: Id, at: Corner, level: u8) -> bool {
        let found = self.land(id, |lay, _| {
            let end = (1 << level) - 1;
            let mut corners = (0..8).map(|i| [0, 1, 2].map(|a| at[a] + (i >> a & 1) * end));
            let half = end / 2 + 1;
            lay.natural(at.map(|v| v + half)).is_some()
                || corners.any(|at| lay.natural(at).is_some())
        });
        found.unwrap_or(false)
    }

    /// The number of a cell as rules see it. Untouched ground is as cells with something else.
    fn seen(&self, id: Id, at: Corner, level: u8) -> u16 {
        let state = &self.fields[&id].state;
        let number = state.seen(&self.blocks, at, level);
        if number == EMPTY
            && is_land(&self.tree, id)
            && state.grid.get(at, level) != Some(AIR)
            && self.is_ground(id, at, level)
        {
            return MIXED;
        }
        number
    }

    /// Nodes and clips of the blocks in a box, after a change there. `one` is what a single block
    /// was and is.
    pub fn follow(
        &mut self,
        id: Id,
        bounds: [Corner; 2],
        one: Option<(u16, u16)>,
        told: &mut Vec<Id>,
    ) -> Result<(), String> {
        let blocks = self.blocks.clone();
        self.stamp += 1;
        let (stamp, now) = (self.stamp, self.now as i64);
        let Some(field) = self.fields.get_mut(&id) else {
            return Ok(());
        };
        let state = &mut field.state;
        state.stamp = stamp;

        let begun = one.and_then(|(old, new)| {
            let (from, to) = (blocks.shown(old)?, blocks.shown(new)?);
            (from.block == to.block).then_some((blocks.level(old)?, from, to))
        });
        if let Some((level, from, to)) = begun {
            turn(state, (level, bounds[0]), &from.clip, &to.clip, now);
        } else if !state.moving.is_empty() {
            let gone = inside(&state.moving, bounds);
            if !gone.is_empty() {
                let moving = Arc::make_mut(&mut state.moving);
                gone.iter().for_each(|place| _ = moving.remove(place));
            }
        }

        if begun.is_some() || (!blocks.nodes && state.nodes.is_empty()) {
            return Ok(());
        }
        let mut gone = Vec::new();
        for place in inside(&state.nodes, bounds) {
            let node = state.nodes[&place];
            let here = state.at(&blocks, place.1).filter(|(_, p)| *p == place);
            let kind = here.and_then(|(n, _)| blocks.of(n)?.node.as_deref());
            // It may have taken itself away. That is no reason for another one.
            if kind.is_none() || (self.tree.has(node) && kind != Some(self.tree.kind(node))) {
                gone.push((place, node));
            }
        }
        if !gone.is_empty() {
            let nodes = Arc::make_mut(&mut state.nodes);
            for (place, node) in gone {
                nodes.remove(&place);
                self.tree.remove(node);
            }
        }
        let mut new = Vec::new();
        state.blocks(&blocks, bounds, &mut |number, place| {
            let kind = blocks.of(number).and_then(|b| b.node.as_ref());
            if let Some(kind) = kind.filter(|_| !state.nodes.contains_key(&place)) {
                new.push((place, kind));
            }
        });
        let kinds = self.kinds.clone();
        for (place, kind) in new {
            let node = self.make(Some(id), &kinds[kind], told)?;
            let at = floor(place);
            self.tree.set(node, "node.place", Some(at.into()));
            let state = &mut self.fields.get_mut(&id).expect("it was there").state;
            Arc::make_mut(&mut state.nodes).insert(place, node);
        }
        Ok(())
    }

    /// Rules must look at what scripts have changed.
    pub fn wake(&mut self) {
        let mut woken = BTreeSet::new();
        for (id, bounds) in std::mem::take(&mut self.touched) {
            let (plan, blocks) = (self.plan(id), self.blocks.clone());
            if let Some(field) = self.fields.get_mut(&id) {
                field.wake(&plan, &blocks, bounds);
                woken.insert(id);
            }
        }
        for id in woken {
            self.fields.get_mut(&id).expect("it was there").sort();
        }
    }

    /// One step of all rules, and of the clips of blocks.
    pub fn rounds(&mut self) {
        let ids: Vec<Id> = self.fields.keys().copied().collect();
        for id in ids {
            self.ended(id);
            let field = self.fields.get_mut(&id).expect("no field goes here");
            if field.waiting.is_empty() {
                continue;
            }
            if field.rest > 0 {
                field.rest -= 1;
                continue;
            }
            field.clock += 1;
            let clock = field.clock;
            let due = |every: &u32| clock.is_multiple_of(u64::from(*every));
            if field.waiting.keys().any(due) {
                self.round(id, clock);
            }
        }
    }

    /// Clips that have come to their end.
    fn ended(&mut self, id: Id) {
        let (blocks, now) = (self.blocks.clone(), self.now as i64);
        let state = &mut self.fields.get_mut(&id).expect("no field goes here").state;
        let over = |(place, moving): (&Place, &Moving)| {
            let number = state.at(&blocks, place.1).filter(|(_, p)| p == place);
            let model = number.and_then(|(n, _)| blocks.shown(n)?.model.as_ref());
            let made = model.and_then(|look| self.models.known(look));
            let clip = made.as_ref().and_then(|m| m.clips.get(&moving.clip));
            let over = clip.is_none_or(|c| (now - moving.since) as f64 / 60.0 >= c.seconds);
            over.then_some(*place)
        };
        let over: Vec<Place> = state.moving.iter().filter_map(over).collect();
        if over.is_empty() {
            return;
        }
        let moving = Arc::make_mut(&mut state.moving);
        over.iter().for_each(|place| _ = moving.remove(place));
        self.stamp += 1;
        state.stamp = self.stamp;
    }

    fn round(&mut self, id: Id, clock: u64) {
        let plan = self.plan(id);
        let field = self.fields.get_mut(&id).expect("no field goes here");
        let due = |every: u32| clock.is_multiple_of(u64::from(every));
        let mut cells = Vec::new();
        for (every, waiting) in &mut field.waiting {
            if due(*every) {
                cells.append(waiting);
            }
        }
        cells.sort_unstable();
        cells.dedup();
        field.rest = (cells.len() / PACE) as u32;
        let (mut turns, mut again) = (Vec::new(), Vec::new());
        let mut luck = self.chance;
        for &(level, at) in &cells {
            let number = self.seen(id, at, level);
            let Some(about) = plan.about(level, number) else {
                continue;
            };
            for rule in plan.rules(about).filter(|r| due(r.every)) {
                let mut near = Near {
                    world: self,
                    id,
                    level,
                    at,
                };
                let Some(new) = rule.fits(number, &mut near) else {
                    continue;
                };
                if rule.chance.is_some_and(|c| chance(&mut luck) >= c) {
                    again.push((rule.every, (level, at)));
                    continue;
                }
                turns.push(Turn {
                    place: (level, at),
                    old: number,
                    new,
                    rule: &rule.name,
                    tells: rule.tells.as_deref(),
                });
                break;
            }
        }
        self.chance = luck;
        let field = self.fields.get_mut(&id).expect("no field goes here");
        for (every, place) in again {
            field.waiting.entry(every).or_default().push(place);
        }
        self.apply(id, &plan, &turns);
    }

    fn apply(&mut self, id: Id, plan: &Plan, turns: &[Turn]) {
        let blocks = self.blocks.clone();
        let mut all: Option<[Corner; 2]> = None;
        let mut told = Vec::new();
        let none = if is_land(&self.tree, id) { AIR } else { EMPTY };
        for turn in turns {
            let (level, at) = turn.place;
            // One of another size may have changed there in this round.
            if self.seen(id, at, level) != turn.old {
                continue;
            }
            let state = &mut self.fields.get_mut(&id).expect("no field goes here").state;
            let new = if turn.new == EMPTY { none } else { turn.new };
            state.grid.set(at, level, new);
            let bounds = [at, at.map(|v| v + (1 << level))];
            let all = all.get_or_insert(bounds);
            (0..3).for_each(|a| {
                all[0][a] = all[0][a].min(bounds[0][a]);
                all[1][a] = all[1][a].max(bounds[1][a]);
            });
            let one = Some((turn.old, turn.new));
            if let Err(text) = self.follow(id, bounds, one, &mut told) {
                self.log(format!("the rule {}: {text}", turn.rule));
            }
            if let Some(what) = turn.tells {
                let with = [
                    ("at", floor(turn.place).into()),
                    ("block", blocks.named(turn.new).0.into()),
                    ("rule", turn.rule.into()),
                ];
                self.tell(id, what, with);
            }
        }
        for id in told {
            self.tell(id, "made", []);
        }
        // Only now, when all have changed.
        let field = self.fields.get_mut(&id).expect("no field goes here");
        field.wake_all(plan, &blocks, turns.iter().map(|t| t.place), all);
        field.sort();
        let count: usize = field.waiting.values().map(Vec::len).sum();
        if count > MOST_WAITING {
            field.stopped = true;
            field.waiting.clear();
            let called = self.called(id);
            self.log(format!(
                "the rules of {called} have stopped: more than {MOST_WAITING} cells were waiting"
            ));
        }
        // What is far from each other is told apart, so that others don't look at all between.
        let mut near = BTreeMap::<Place, [Corner; 2]>::new();
        for (level, at) in turns.iter().map(|t| t.place) {
            let around = (level + 3, grid::corner(at, level + 3));
            let end = at.map(|v| v + (1 << level));
            let bounds = near.entry(around).or_insert([at, end]);
            (0..3).for_each(|a| {
                bounds[0][a] = bounds[0][a].min(at[a]);
                bounds[1][a] = bounds[1][a].max(end[a]);
            });
        }
        for bounds in near.into_values() {
            self.cells_changed(id, bounds);
            self.tree.blocks(id, bounds);
        }
    }

    fn tell<const N: usize>(&mut self, to: Id, what: &str, with: [(&str, Value); N]) {
        if !self.room() {
            return self.log("too many messages are waiting, and one of a rule is lost".into());
        }
        self.queue.push_back(Message {
            to,
            from: None,
            what: what.to_owned(),
            with: with.map(|(k, v)| (k.to_owned(), v)).into(),
            round: 0,
        });
    }

    /// After loading: gives blocks the numbers that they have now. False if the save is broken.
    pub fn renumber(&mut self, to: &BTreeMap<u16, u16>) -> bool {
        let mut fields = self.fields.iter();
        if !fields.all(|(id, field)| self.tree.has(*id) && field.sound()) {
            return false;
        }
        for field in self.fields.values_mut() {
            field
                .state
                .grid
                .renumber(&|n| to.get(&n).copied().unwrap_or(EMPTY));
            self.stamp += 1;
            field.state.stamp = self.stamp;
        }
        true
    }

    /// For another version of the app: nodes for its blocks, and all is looked at by its rules.
    pub fn refit(&mut self, told: &mut Vec<Id>) -> Result<(), String> {
        let ids: Vec<Id> = self.fields.keys().copied().collect();
        for id in ids {
            let bounds = self.fields[&id].state.grid.bounds();
            self.follow(id, bounds, None, told)?;
            // And what is next to them. All the emptiness between them would be far too much.
            let touched = &mut self.touched;
            let grid = &self.fields[&id].state.grid;
            grid.each(bounds, 0, &mut |at, size, number| {
                if number != EMPTY {
                    touched.push((id, [at, at.map(|v| v + (1 << size))]));
                }
            });
        }
        self.wake();
        Ok(())
    }

    /// How many blocks of each kind a node has.
    pub fn count(&self, id: Id) -> BTreeMap<String, usize> {
        let mut all = BTreeMap::new();
        let Some(field) = self.fields.get(&id) else {
            return all;
        };
        let grid = &field.state.grid;
        grid.each(grid.bounds(), 0, &mut |at, size, number| {
            let (Some(block), Some(level)) = (self.blocks.of(number), self.blocks.level(number))
            else {
                return;
            };
            let count = if size >= level {
                1 << (3 * (size - level))
            } else {
                usize::from(grid::corner(at, level) == at)
            };
            *all.entry(block.name().to_owned()).or_default() += count;
        });
        all.retain(|_, n| *n > 0);
        all
    }
}

/// What is around a cell of a node with blocks.
struct Near<'a> {
    world: &'a World,
    id: Id,
    level: u8,
    at: Corner,
}

impl Near<'_> {
    fn by(&self, by: [i32; 3]) -> Corner {
        [0, 1, 2].map(|a| self.at[a] + (by[a] << self.level))
    }
}

impl Around for Near<'_> {
    fn seen(&mut self, by: [i32; 3]) -> u16 {
        let at = self.by(by);
        let number = self.world.seen(self.id, at, self.level);
        self.world.blocks.seen_at(number, at)
    }

    fn share(&mut self, by: [i32; 3], set: &Set) -> u32 {
        let place = (self.level, self.by(by));
        let world = self.world;
        let has_land = is_land(&world.tree, self.id);
        let ground = |at, level| has_land && world.is_ground(self.id, at, level);
        let state = &world.fields[&self.id].state;
        state.share(&world.blocks, place, set, &ground)
    }
}

/// The clip of a block that has another state now.
fn turn(
    state: &mut State,
    place: Place,
    from: &Option<(String, f64)>,
    to: &Option<(String, f64)>,
    now: i64,
) {
    if from == to {
        return;
    }
    let Some(((clip, seconds), back)) = (match (from, to) {
        (_, Some(to)) => Some((to, false)),
        (Some(from), None) => Some((from, true)),
        (None, None) => None,
    }) else {
        return;
    };
    let moving = Arc::make_mut(&mut state.moving);
    let steps = (seconds * 60.0) as i64;
    // One that turns around on its way goes on from there.
    let since = match moving.get(&place) {
        Some(old) if old.clip == *clip && old.back != back => {
            now - (steps - (now - old.since)).max(0)
        }
        _ => now,
    };
    let clip = clip.clone();
    moving.insert(place, Moving { since, clip, back });
}

impl Moving {
    /// As for the clip of a node.
    pub fn playing(&self, by: Id) -> Playing {
        Playing::once(&self.clip, by, self.since, self.back)
    }
}

/// The level of cells that are this many metres wide.
pub(crate) fn level_of(size: f64) -> Option<u8> {
    (0..=8).find(|l| f64::from(1 << l) / VOXELS == size)
}

fn voxel(at: [f64; 3]) -> Result<Corner, String> {
    let far = f64::from(FAR) / VOXELS;
    if at.iter().all(|v| *v >= -far && *v < far) {
        Ok(at.map(|v| (v * VOXELS).floor() as i32))
    } else {
        Err("blocks are at most 32 km from their node".into())
    }
}
