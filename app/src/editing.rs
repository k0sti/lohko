//! What an editor needs of an app: which blocks there are, where they stand, what a ray meets, and
//! changes that can be taken back. A change is made as if the root had done it in a message.
//! Places are in voxels of their layer.

use std::collections::{BTreeMap, BTreeSet};

use glam::DVec3;
use koto::runtime::allow;

use crate::{
    App,
    app::forget,
    cameras::View,
    cells::{Field, level_of},
    edits::Planted,
    grid::{self, AIR, Corner, EMPTY, FAR, Grid},
    host::{Doing, World},
    land::is_land,
    models::{Look, VOXELS},
    physics::over_land,
    place::Frame,
    tree::{Id, Tree},
    value::Value,
};

/// Instructions for one change, as those who watch get copies of what is new.
const LIMIT: u64 = 100_000_000;
/// How many bricks one change can have.
pub const MOST_BRICKS: usize = 2_000_000;
/// Changes are told of in boxes of this level.
const CHUNK: u8 = 7;
/// How many cells a ray goes through.
const MOST_STEPS: usize = 20_000;

/// A node with `cells`.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub id: Id,
    pub name: String,
    /// Its smallest cells are `2^level` voxels wide.
    pub level: u8,
    pub land: bool,
    pub shown: bool,
}

/// A block that a layer can have, or a material that its cells can be of.
#[derive(Clone, Debug, PartialEq)]
pub struct Swatch {
    pub id: String,
    /// What people call it.
    pub name: String,
    pub material: bool,
    /// The sizes it comes in, the smallest first.
    pub levels: Vec<u8>,
    pub colour: [u8; 3],
    /// How far apart its shades are.
    pub spread: f32,
    pub clear: f32,
    pub glows: bool,
    /// It has a model of its own, and does not fill its cell.
    pub model: bool,
    pub solid: bool,
    pub tags: Vec<String>,
    /// What can be chosen of it, besides its size. The first is how it begins.
    pub states: Vec<(String, Vec<Value>)>,
}

/// A block or a cell of a material in its place. Its number means something only in the app that
/// gave it, and 0 is nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Brick {
    pub level: u8,
    pub at: [i32; 3],
    pub number: u16,
}

/// What a ray from an eye meets first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Met {
    pub layer: Id,
    /// In metres.
    pub far: f64,
    /// Where, in voxels of the layer.
    pub at: [f64; 3],
    pub voxel: [i32; 3],
    /// Which way out of it is.
    pub face: [i32; 3],
    /// None if it is the ground itself.
    pub brick: Option<Brick>,
}

/// The blocks of a layer before and after a change. It costs little to keep.
#[derive(Clone, Debug)]
pub struct Past {
    layer: Id,
    before: Grid,
    after: Grid,
}

impl Past {
    /// The layer, and the cells that are different: their level and lowest corner.
    pub(crate) fn changed(&self) -> (Id, Vec<(u8, Corner)>) {
        let mut all = Vec::new();
        let mut add = |at, level, _| all.push((level, at));
        self.after.differs(&self.before, &mut add);
        (self.layer, all)
    }

    /// Gives its blocks the numbers that they have in an app that was opened anew, as
    /// [`App::numbers_from`] tells them.
    pub fn renumber(&mut self, to: &BTreeMap<u16, u16>) {
        for grid in [&mut self.before, &mut self.after] {
            grid.renumber(&|n| to.get(&n).copied().unwrap_or(EMPTY));
        }
    }
}

/// What came of [`App::take_back`].
#[derive(Clone, Debug)]
pub struct Taken {
    /// The change that this was, so that it can be taken back too.
    pub past: Past,
    /// Where something else is by now, which was left as it is: the level and the lowest corner of
    /// each place, in voxels.
    pub left: Vec<(u8, [i32; 3])>,
}

/// Nodes that were taken away, with their properties and blocks.
#[derive(Clone, Debug)]
pub struct Kept(Vec<KeptNode>);

#[derive(Clone, Debug)]
struct KeptNode {
    id: Id,
    kind: String,
    up: Id,
    properties: Vec<(String, Value)>,
    field: Option<Field>,
}

impl Kept {
    pub fn id(&self) -> Id {
        self.0[0].id
    }
}

/// An eye that is no camera of the app.
#[derive(Clone, Copy, Debug)]
pub struct Gaze {
    pub at: [f64; 3],
    /// Radians: around, and up.
    pub yaw: f64,
    pub pitch: f64,
    /// From top to bottom, in radians.
    pub fov: f64,
    /// Metres from where to where it sees.
    pub near: f64,
    pub far: f64,
    /// By plain daylight, whatever the sky of the app is.
    pub lit: bool,
}

impl Gaze {
    pub fn frame(&self) -> Frame {
        Frame {
            at: self.at,
            turn: crate::place::turn([self.pitch.to_degrees(), self.yaw.to_degrees(), 0.0]),
            scale: 1.0,
        }
    }

    /// To the right, up and ahead.
    pub fn ways(&self) -> [DVec3; 3] {
        let turn = self.frame().turn;
        let column = |i: usize| DVec3::new(turn[0][i], turn[1][i], turn[2][i]);
        [column(0), column(1), -column(2)]
    }

    pub(crate) fn view(&self, app: &App) -> Option<View> {
        // From inside of someone's head, one doesn't see the head.
        let near = |v: &View| DVec3::from(v.frame.at).distance(self.at.into()) < 1.0;
        let without = app
            .views(0.0)
            .iter()
            .find(|v| near(v))
            .and_then(|v| v.without);
        Some(View {
            node: app.world().tree.root()?,
            frame: self.frame(),
            fov: self.fov,
            near: self.near,
            far: self.far,
            sharp: crate::picture::SHARPNESS,
            filter: Default::default(),
            without,
            cut: None,
            person: None,
            part: [0.0, 0.0, 1.0, 1.0],
        })
    }
}

fn overlap(a: Corner, wide: u8, b: Corner, level: u8) -> bool {
    (0..3).all(|i| a[i] < b[i] + (1 << level) && b[i] < a[i] + (1 << wide))
}

/// The boxes that have a cell in them.
fn chunks_of(at: Corner, level: u8, to: &mut BTreeSet<Place>) {
    to.insert((level.max(CHUNK), grid::corner(at, level.max(CHUNK))));
}

type Place = (u8, Corner);

/// Is all of a cell the same in two grids?
fn matches(a: &Grid, b: &Grid, (level, at): Place, alike: &dyn Fn(u16, u16) -> bool) -> bool {
    match (a.get(at, level), b.get(at, level)) {
        (Some(a), Some(b)) => alike(a, b),
        _ if level == 0 => false,
        _ => (0..8).all(|i| {
            let below = (level - 1, grid::octant(at, level - 1, i));
            matches(a, b, below, alike)
        }),
    }
}

/// Makes a cell as it is in another grid.
fn put_back(grid: &mut Grid, from: &Grid, (level, at): Place) {
    match from.get(at, level) {
        Some(number) => grid.set(at, level, number),
        None if level == 0 => {}
        None => (0..8).for_each(|i| {
            let below = (level - 1, grid::octant(at, level - 1, i));
            put_back(grid, from, below);
        }),
    }
}

impl World {
    /// Nodes, rules, the land and pictures follow what has changed in a layer.
    fn bricks_changed(&mut self, id: Id, chunks: BTreeSet<Place>) -> Result<(), String> {
        let mut told = Vec::new();
        for (level, low) in chunks {
            let bounds = [low, low.map(|v| v + (1 << level))];
            self.follow(id, bounds, None, &mut told)?;
            self.touched.push((id, bounds));
            self.tree.blocks(id, bounds);
            self.cells_changed(id, bounds);
        }
        self.tell_made(told)
    }

    fn write(&mut self, id: Id, bricks: &[Brick]) -> Result<Past, String> {
        self.may(id)?;
        let size = self.tree.get(id, "cells.size").and_then(Value::number);
        let finest = size
            .and_then(level_of)
            .ok_or_else(|| format!("{} has no `cells`", self.called(id)))?;
        if bricks.len() > MOST_BRICKS {
            return Err(format!("{MOST_BRICKS} blocks can change at once, not more"));
        }
        let blocks = self.blocks.clone();
        for brick in bricks {
            let end = 1i32 << brick.level.min(20);
            if brick.at.iter().any(|v| *v < -FAR || *v > FAR - end) {
                return Err("blocks are at most 32 km from their node".into());
            }
            if brick.level < finest {
                let called = self.called(id);
                return Err(format!("that is smaller than the cells of {called}"));
            }
            if brick.number != EMPTY && blocks.level(brick.number) != Some(brick.level) {
                return Err("a block has another size than its place".into());
            }
        }
        let none = if is_land(&self.tree, id) { AIR } else { EMPTY };
        let old = self.fields.entry(id).or_default().state.clone();
        if let Some(doing) = &mut self.doing {
            doing.cells.entry(id).or_insert_with(|| old.clone());
        }
        let before = old.grid.clone();
        let state = &mut self.fields.get_mut(&id).expect("it was made").state;
        let mut chunks = BTreeSet::new();
        for brick in bricks {
            let (level, at) = (brick.level, grid::corner(brick.at, brick.level));
            // A larger one gives way: to its parts if it has some, or else all of it.
            if let Some((old, (own, low))) = state.at(&blocks, at)
                && own > level
            {
                if blocks.shown(old).is_some_and(|s| s.breaks) {
                    let touches = |a: Corner, wide: u8| overlap(a, wide, at, level);
                    state.split(&blocks, (old, (own, low)), level, none, &touches);
                } else {
                    state.grid.set(low, own, none);
                }
                chunks_of(low, own, &mut chunks);
            }
            let number = match brick.number {
                EMPTY => none,
                number => number,
            };
            state.grid.set(at, level, number);
            chunks_of(at, level, &mut chunks);
        }
        let after = state.grid.clone();
        self.bricks_changed(id, chunks)?;
        Ok(Past {
            layer: id,
            before,
            after,
        })
    }

    /// Puts back what a change has made different, but not where something else has come since.
    fn take_back(&mut self, past: &Past) -> Result<Taken, String> {
        let id = past.layer;
        self.may(id)?;
        let blocks = self.blocks.clone();
        let size = self.tree.get(id, "cells.size").and_then(Value::number);
        let finest = size.and_then(level_of).unwrap_or(0);
        let old = self.fields.entry(id).or_default().state.clone();
        // Whole blocks, of before or of after it: half of one would be none. Where there was none,
        // the place is as large as it is stored.
        let mut units: BTreeSet<Place> = BTreeSet::new();
        let mut bare: Vec<Place> = Vec::new();
        past.before.differs(&past.after, &mut |at, level, number| {
            let numbers = [Some(number), past.after.get(at, level)];
            let own = numbers.into_iter().flatten();
            match own.filter_map(|n| blocks.level(n)).max() {
                None => bare.push((level, at)),
                Some(own) if own >= level => _ = units.insert((own, grid::corner(at, own))),
                Some(own) => {
                    let bounds = [at, at.map(|v| v + (1 << level))];
                    units.extend(grid::cells(at, level, own, bounds).map(|at| (own, at)));
                }
            }
        });
        // A block that a rule or a person has only given another state is still the same one.
        let alike = |a: u16, b: u16| {
            let ((one, own), (other, its)) = (blocks.written(a), blocks.written(b));
            let same = one == other && own.get("shape") == its.get("shape");
            a == b || (blocks.level(a).is_some() && blocks.level(a) == blocks.level(b) && same)
        };
        if let Some(doing) = &mut self.doing {
            doing.cells.entry(id).or_insert_with(|| old.clone());
        }
        let state = &mut self.fields.get_mut(&id).expect("it was made").state;
        let (mut left, mut chunks) = (Vec::new(), BTreeSet::new());
        for (level, at) in units {
            if !matches(&old.grid, &past.after, (level, at), &alike) {
                left.push((level, at));
                continue;
            }
            put_back(&mut state.grid, &past.before, (level, at));
            chunks_of(at, level, &mut chunks);
        }
        while let Some((level, at)) = bare.pop() {
            if matches(&old.grid, &past.after, (level, at), &alike) {
                put_back(&mut state.grid, &past.before, (level, at));
                chunks_of(at, level, &mut chunks);
            } else if level > finest && old.grid.get(at, level).is_none() {
                // Something has come into a part of it.
                bare.extend((0..8).map(|i| (level - 1, grid::octant(at, level - 1, i))));
            } else {
                left.push((level, at));
            }
        }
        left.sort_unstable();
        let after = state.grid.clone();
        self.bricks_changed(id, chunks)?;
        Ok(Taken {
            past: Past {
                layer: id,
                before: old.grid,
                after,
            },
            left,
        })
    }

    /// Puts back what a change has made different, and leaves alone what it has not.
    fn bricks_as(&mut self, id: Id, from: &Grid, to: &Grid) -> Result<(), String> {
        self.may(id)?;
        let old = self.fields.entry(id).or_default().state.clone();
        if let Some(doing) = &mut self.doing {
            doing.cells.entry(id).or_insert(old);
        }
        let state = &mut self.fields.get_mut(&id).expect("it was made").state;
        let mut chunks = BTreeSet::new();
        to.differs(from, &mut |at, level, number| {
            state.grid.set(at, level, number);
            chunks_of(at, level, &mut chunks);
        });
        self.bricks_changed(id, chunks)
    }
}

impl App {
    /// Does something as the root would in a message: whole, or not at all.
    fn by_hand<T>(
        &mut self,
        act: impl FnOnce(&mut World) -> Result<T, String>,
    ) -> Result<T, String> {
        allow(LIMIT);
        let (mark, result) = {
            let world = &mut *self.world_mut();
            let root = world.tree.root().ok_or("there is no world")?;
            let mark = world.tree.mark();
            world.doing = Some(Doing::of(root, 0, world));
            let result = act(world);
            let doing = world.doing.take().expect("it was put there");
            if result.is_ok() {
                world.queue.extend(doing.out);
            } else {
                world.tree.undo(mark);
                forget(world, doing);
            }
            (mark, result)
        };
        if result.is_ok() {
            self.settle(mark, 0);
        }
        result
    }

    /// The nodes with `cells`, in the order they were made.
    pub fn layers(&self) -> Vec<Layer> {
        let world = self.world();
        let tree = &world.tree;
        let layer = |id| {
            let size = tree.get(id, "cells.size")?.number()?;
            let up = std::iter::successors(Some(id), |id| tree.up(*id));
            let mut hidden = up.map(|id| tree.get(id, "node.shown") == Some(&Value::Flag(false)));
            Some(Layer {
                id,
                name: world.called(id),
                level: level_of(size)?,
                land: is_land(tree, id),
                shown: !hidden.any(|hidden| hidden),
            })
        };
        tree.ids().filter_map(layer).collect()
    }

    /// All that a layer can be built of: the blocks of the app in their order, then materials.
    pub fn swatches(&self, layer: &Layer) -> Vec<Swatch> {
        let world = self.world();
        let material = |name: &str| world.models.material(Some(name));
        let colour = |look: &Look| world.models.colour(look);
        world
            .blocks
            .swatches(layer.level, layer.land, None, &material, &colour)
    }

    /// One of them, by its id or its name. It can also be a material of the palette, which
    /// `swatches` leaves out, or a name that the app has for one.
    pub fn swatch(&self, layer: &Layer, name: &str) -> Option<Swatch> {
        let world = self.world();
        let material = |name: &str| world.models.material(Some(name));
        let colour = |look: &Look| world.models.colour(look);
        let find = |name: &str| {
            let (level, land) = (layer.level, layer.land);
            let mut all = world
                .blocks
                .swatches(level, land, Some(name), &material, &colour);
            let place = all.iter().position(|s| s.id == name).unwrap_or(0);
            (place < all.len()).then(|| all.swap_remove(place))
        };
        find(name).or_else(|| {
            let of = name.strip_prefix('#').unwrap_or(name);
            let number = world.blocks.cell(of, layer.level, layer.land)?;
            find(&self.named(number)?.0)
        })
    }

    /// The names of all materials of the palette. `swatch` tells more of one.
    pub fn palette() -> impl Iterator<Item = &'static str> {
        crate::palette::all().keys().map(String::as_str)
    }

    /// The number of a block in one size. States that are not named are as they begin.
    pub fn number(
        &self,
        layer: &Layer,
        id: &str,
        level: u8,
        states: &BTreeMap<String, Value>,
    ) -> Option<u16> {
        let world = self.world();
        if id.starts_with('#') || world.blocks.known(id).is_ok() {
            let fits = level == layer.level || (level > layer.level && !id.starts_with('#'));
            return world
                .blocks
                .read(id, level, states)
                .filter(|n| *n != EMPTY && fits);
        }
        // The name of a material alone will do too.
        let cell = world.blocks.cell(id, level, layer.land);
        cell.filter(|_| level == layer.level)
    }

    /// The same block in another size, if it comes in that. A material does in that of its layer.
    pub fn resized(&self, layer: &Layer, number: u16, level: u8) -> Option<u16> {
        let (id, states) = self.named(number)?;
        self.number(layer, &id, level, &states)
    }

    /// The numbers here of all blocks of another app, by their numbers there. For the same app
    /// with other files, as a new block or material moves the numbers of others. Those that aren't
    /// here are left out.
    pub fn numbers_from(&self, other: &App) -> BTreeMap<u16, u16> {
        let (here, there) = (self.world(), other.world());
        let number = |old: u16| {
            let level = there.blocks.level(old)?;
            let (id, states) = there.blocks.written(old);
            Some((old, here.blocks.read(id, level, &states)?))
        };
        (EMPTY + 1..=u16::MAX).filter_map(number).collect()
    }

    /// The id of a block, as swatches have it, and its states.
    pub fn named(&self, number: u16) -> Option<(String, BTreeMap<String, Value>)> {
        let world = self.world();
        world.blocks.of(number)?;
        let (id, mut states) = world.blocks.written(number);
        // It follows from the level.
        states.remove("size");
        Some((id.to_owned(), states))
    }

    /// The block at a voxel. None if nothing but the ground is there.
    pub fn brick_at(&self, layer: Id, at: [i32; 3]) -> Option<Brick> {
        let world = self.world();
        let state = &world.fields.get(&layer)?.state;
        let (number, (level, at)) = state.at(&world.blocks, at)?;
        Some(Brick { level, at, number })
    }

    /// Whole blocks that touch a box, but not the ground itself. Nothing if there are more than so
    /// many.
    pub fn bricks(&self, layer: Id, bounds: [[i32; 3]; 2], most: usize) -> Option<Vec<Brick>> {
        let world = self.world();
        let mut all = Vec::new();
        let mut more = false;
        if let Some(field) = world.fields.get(&layer) {
            let blocks = &world.blocks;
            field
                .state
                .blocks(blocks, bounds, &mut |number, (level, at)| {
                    more |= all.len() >= most;
                    if !more {
                        all.push(Brick { level, at, number });
                    }
                });
        }
        (!more).then_some(all)
    }

    /// Is anything at a voxel, be it a block or the ground?
    pub fn filled(&self, layer: Id, at: [i32; 3]) -> bool {
        let world = self.world();
        self.brick_at(layer, at).is_some() || world.is_earth(layer, at)
    }

    /// How high the land is by nature at a place of a layer, in metres over the sea, and what kind of
    /// land it is there, as `forest`. What was dug, built or grows there doesn't
    /// count. None without land. It costs little, as nothing of the land is made for it.
    pub fn nature(&self, layer: Id, [x, z]: [f64; 2]) -> Option<(f64, &'static str)> {
        self.world().land(layer, |lay, _| lay.nature([x, z]))?
    }

    /// How high the water of the sea, a lake or a river is by nature at a place of a layer, in metres
    /// over the sea. None where the ground is over it.
    pub fn water(&self, layer: Id, at: [f64; 2]) -> Option<f64> {
        self.world().land(layer, |lay, _| lay.natural_water(at))?
    }

    /// Would someone who walks stand on what is at a place in the world, in metres?
    pub fn solid(&self, layers: &[Layer], at: [f64; 3]) -> bool {
        let world = self.world();
        layers.iter().filter(|l| l.shown).any(|layer| {
            let own = world.frame(layer.id).seen(at);
            let voxel = own.map(|v| (v * VOXELS).floor() as i32);
            let state = world.fields.get(&layer.id).map(|f| &f.state);
            match state.and_then(|s| s.at(&world.blocks, voxel)) {
                Some((number, place)) => {
                    let part = world.blocks.part_with(number, place, (0, voxel));
                    world.blocks.shown(part).is_some_and(|s| s.solid)
                }
                None => world.is_earth(layer.id, voxel),
            }
        })
    }

    /// The first block or ground on a way through the world, also if one could walk through it.
    pub fn meet(&self, layers: &[Layer], from: [f64; 3], along: [f64; 3], far: f64) -> Option<Met> {
        let world = self.world();
        let met = layers.iter().filter(|l| l.shown).filter_map(|layer| {
            let blocks = world.through_all(layer.id, (from, along, far));
            let ground = over_land(&world, layer.id, (from, along, far)).0;
            let ground = ground.map(|hit| {
                let frame = world.frame(layer.id);
                let end: Corner3 = std::array::from_fn(|i| from[i] + along[i] * hit.far);
                let at = frame.seen(end).map(|v| v * VOXELS);
                let tip = std::array::from_fn(|i| end[i] + hit.face[i]);
                let way = DVec3::from(frame.seen(tip)) * VOXELS - DVec3::from(at);
                let face = straight(way);
                Met {
                    layer: layer.id,
                    far: hit.far,
                    at,
                    // A little below what may be smooth there.
                    voxel: std::array::from_fn(|a| (at[a] - f64::from(face[a])).floor() as i32),
                    face,
                    brick: None,
                }
            });
            let both = blocks.into_iter().chain(ground);
            both.min_by(|a, b| a.far.total_cmp(&b.far))
        });
        met.min_by(|a, b| a.far.total_cmp(&b.far))
    }

    /// Writes bricks over what is there, and the number 0 takes away. The last one counts where
    /// several are.
    pub fn write(&mut self, layer: Id, bricks: &[Brick]) -> Result<Past, String> {
        self.by_hand(|world| world.write(layer, bricks))
    }

    /// Takes a change back where nobody has changed anything since. What others have built or dug
    /// there stays, and it is told where. For a world where one isn't alone.
    pub fn take_back(&mut self, past: &Past) -> Result<Taken, String> {
        self.by_hand(|world| world.take_back(past))
    }

    /// Takes a change back, or makes it again, whatever is there by now.
    pub fn go(&mut self, past: &Past, back: bool) -> Result<(), String> {
        let (from, to) = match back {
            true => (&past.after, &past.before),
            false => (&past.before, &past.after),
        };
        self.by_hand(|world| world.bricks_as(past.layer, from, to))
    }

    /// Sets a property of a node, or takes it away. Gives what it was.
    pub fn set(
        &mut self,
        id: Id,
        name: &str,
        value: Option<Value>,
    ) -> Result<Option<Value>, String> {
        self.by_hand(|world| {
            let old = world.tree.get(id, name).cloned();
            world.change(id, name, value.unwrap_or(Value::Null))?;
            Ok(old)
        })
    }

    /// The kinds of nodes that an app has, but for its root.
    pub fn kinds(&self) -> Vec<String> {
        let package = self.package();
        let names = package.kinds.keys();
        names
            .filter(|name| **name != package.manifest.root)
            .cloned()
            .collect()
    }

    /// A new node of a kind, at a place in the one above it.
    pub fn plant(&mut self, up: Id, kind: &str, at: [f64; 3]) -> Result<Id, String> {
        let kinds = self.world().kinds.clone();
        let kind = kinds.get(kind).ok_or("there is no such kind")?;
        let values = BTreeMap::from([("node.place".to_owned(), Value::from(at))]);
        self.by_hand(|world| world.make_with(up, kind, values))
    }

    /// The same for many, with their turns: all of them, or none.
    pub(crate) fn plant_all(&mut self, up: Id, all: &[Planted]) -> Result<Vec<Id>, String> {
        let kinds = self.world().kinds.clone();
        self.by_hand(|world| {
            let one = |thing: &Planted| {
                let kind = kinds.get(&thing.kind).ok_or("there is no such kind")?;
                let values = BTreeMap::from([
                    ("node.place".to_owned(), Value::from(thing.at)),
                    ("node.turn".to_owned(), Value::from(thing.turn)),
                ]);
                world.make_with(up, kind, values)
            };
            all.iter().map(one).collect()
        })
    }

    /// Takes a node away, with all below it.
    pub fn pull(&mut self, id: Id) -> Result<Kept, String> {
        self.by_hand(|world| {
            if world.tree.up(id).is_none() {
                return Err("the root stays".into());
            }
            let (mut all, mut next) = (Vec::new(), vec![id]);
            while let Some(id) = next.pop() {
                all.push(keep(&world.tree, &world.fields, id).ok_or("the node is gone")?);
                next.extend(world.tree.down(id).iter().rev());
            }
            world.tree.remove(id);
            Ok(Kept(all))
        })
    }

    /// Puts back what `pull` has taken.
    pub fn plant_again(&mut self, kept: &Kept) -> Result<(), String> {
        self.by_hand(|world| {
            for node in &kept.0 {
                if !world.tree.again(node.id, &node.kind, node.up) {
                    return Err("there is no place for it any more".into());
                }
                for (name, value) in &node.properties {
                    world.tree.set(node.id, name, Some(value.clone()));
                }
                if let Some(field) = &node.field {
                    world.fields.insert(node.id, field.clone());
                    // Its nodes come back by themselves, and pictures see that it is new.
                    world.stamp += 1;
                    let stamp = world.stamp;
                    world
                        .fields
                        .get_mut(&node.id)
                        .expect("it is new")
                        .state
                        .stamp = stamp;
                }
            }
            Ok(())
        })
    }

    /// An eye where the first camera of the app is.
    pub fn first_gaze(&self) -> Option<Gaze> {
        let view = self.views(0.0).into_iter().next()?;
        let back = DVec3::from(view.frame.turn.map(|row| row[2])).normalize_or_zero();
        Some(Gaze {
            at: view.frame.at,
            yaw: back.x.atan2(back.z),
            pitch: (-back.y).clamp(-1.0, 1.0).asin(),
            fov: view.fov,
            near: view.near.min(0.05),
            far: view.far,
            lit: false,
        })
    }

    /// Is there so little light from the sky that one hardly sees what one does?
    pub fn is_dim(&self) -> bool {
        let sky = self.sky(0.0);
        let lights: f32 = sky.lights.iter().map(|l| l.colour.max_element()).sum();
        sky.above.max_element() + lights < 0.45
    }
}

type Corner3 = [f64; 3];

fn keep(tree: &Tree, fields: &BTreeMap<Id, Field>, id: Id) -> Option<KeptNode> {
    let properties = tree.properties(id);
    Some(KeptNode {
        id,
        kind: tree.kind(id).to_owned(),
        up: tree.up(id)?,
        properties: properties.map(|(k, v)| (k.to_owned(), v.clone())).collect(),
        field: fields.get(&id).cloned(),
    })
}

/// The side of a cell that looks most in a way.
fn straight(way: DVec3) -> [i32; 3] {
    let way = way.to_array();
    let most = (0..3).max_by(|a, b| way[*a].abs().total_cmp(&way[*b].abs()));
    std::array::from_fn(|a| {
        if Some(a) == most {
            if way[a] < 0.0 { -1 } else { 1 }
        } else {
            0
        }
    })
}

impl World {
    /// Is ground at a voxel that nobody has dug or built over?
    fn is_earth(&self, id: Id, at: Corner) -> bool {
        if !is_land(&self.tree, id) {
            return false;
        }
        let touched = self
            .fields
            .get(&id)
            .is_some_and(|f| f.state.grid.get(at, 0) != Some(EMPTY));
        !touched && self.land(id, |lay, _| lay.natural(at).is_some()) == Some(true)
    }

    /// The first block on a way, whatever it is. What is empty is left in large steps.
    fn through_all(&self, id: Id, (from, along, far): (Corner3, Corner3, f64)) -> Option<Met> {
        let state = &self.fields.get(&id)?.state;
        let frame = self.frame(id);
        let start = DVec3::from(frame.seen(from)) * VOXELS;
        let end = DVec3::from(from) + DVec3::from(along) * far;
        let way = DVec3::from(frame.seen(end.to_array())) * VOXELS - start;
        let [low, high] = state.grid.bounds();
        // The share of the way, and the side by which it came.
        let (mut now, mut side) = (0.0f64, None);
        let mut leaves = 1.0f64;
        for a in 0..3 {
            let ends = [low[a], high[a]].map(|v| (f64::from(v) - start[a]) / way[a]);
            if way[a].abs() < 1e-12 {
                if start[a] < f64::from(low[a]) || start[a] >= f64::from(high[a]) {
                    return None;
                }
                continue;
            }
            let first = ends[0].min(ends[1]);
            if first > now {
                (now, side) = (first, Some(a));
            }
            leaves = leaves.min(ends[0].max(ends[1]));
        }
        for _ in 0..MOST_STEPS {
            if now >= leaves {
                return None;
            }
            let at = start + way * now;
            let voxel: Corner = std::array::from_fn(|a| {
                let v = at[a];
                if side == Some(a) {
                    // On an edge, it is the one ahead.
                    let edge = v.round() as i32;
                    return edge - i32::from(way[a] < 0.0);
                }
                v.floor() as i32
            });
            let found = state.at(&self.blocks, voxel).filter(|(number, place)| {
                self.blocks.part_with(*number, *place, (0, voxel)) != EMPTY
            });
            if let Some((number, (level, low))) = found {
                let mut face = straight(-way);
                if let Some(a) = side {
                    face = [0; 3];
                    face[a] = if way[a] > 0.0 { -1 } else { 1 };
                }
                return Some(Met {
                    layer: id,
                    far: now * far,
                    at: at.to_array(),
                    voxel,
                    face,
                    brick: Some(Brick {
                        level,
                        at: low,
                        number,
                    }),
                });
            }
            let none = |n: Option<u16>| matches!(n, Some(EMPTY | AIR));
            let mut free = 0;
            while free < 16 && none(state.grid.get(grid::corner(voxel, free + 1), free + 1)) {
                free += 1;
            }
            let low = grid::corner(voxel, free);
            let mut next = f64::INFINITY;
            for a in 0..3 {
                if way[a].abs() < 1e-12 {
                    continue;
                }
                let edge = low[a] + if way[a] > 0.0 { 1 << free } else { 0 };
                let t = (f64::from(edge) - start[a]) / way[a];
                if t < next {
                    (next, side) = (t, Some(a));
                }
            }
            now = next.max(now);
        }
        None
    }
}
