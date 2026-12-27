//! What an app looks like: every stiff piece of its models with its place, and the camera of who
//! looks at it.

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet, HashMap},
    hash::{BuildHasherDefault, Hasher},
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

use glam::{DMat3, DMat4, DVec3, Mat4, Vec3};
use lohko_catalogue::mix;
use lohko_models::detail::Finest;
use lohko_render::{
    clouds::Flash,
    draw::{Chunks, Pass, Renderer},
    filter::Filter,
    flat::{Corner, Flat, Pixels, Sheet},
    light::Sky,
    models::{Library, Loose},
    stream::Stream,
};
use lohko_terrain::{
    plants::models::{Forms, Models as Plants},
    terrain::WORLD_METRES,
    world::Changed,
};

use crate::{
    app::App,
    cameras::View,
    cells::{self, Moving, Place, State},
    clips::{self, Playing},
    grid::{self, Corner as Voxel, Grid},
    host::World,
    models::{Detail, Made, VOXELS},
    place::Frame,
    screen::Screen,
    tree::Id,
    value::Value,
};

/// A piece of a model, somewhere.
pub struct Thing {
    /// The node that shows it.
    pub of: Id,
    pub made: Rc<Made>,
    /// Its number among the pieces of the model.
    pub piece: usize,
    /// From the voxels of the piece to metres in the world.
    pub pose: DMat4,
    pub power: f32,
    /// It is a side of a block, which is made finer where one is near.
    pub(crate) detail: Option<Rc<Detail>>,
    /// What throws its shadow, if not that.
    pub(crate) casts: Option<Rc<Made>>,
}

fn matrix(frame: &Frame) -> DMat4 {
    let turn = DMat3::from_cols_array_2d(&frame.turn).transpose();
    DMat4::from_translation(frame.at.into()) * DMat4::from_mat3(turn * frame.scale)
}

/// Models are made in voxels, and with their front towards +Z.
fn out_of_voxels() -> DMat4 {
    DMat4::from_scale(DVec3::new(-1.0, 1.0, -1.0) / VOXELS)
}

impl App {
    /// Is there anything in 3D? With blocks that were seen last time, not all has to be made.
    pub fn has_things(&self) -> bool {
        self.walls.any() || !self.things(0.0, 0.0).is_empty()
    }

    /// All that is seen, `between` this step and the next: 0 to 1, or as `Guest::between` says. The small movements of models
    /// follow `seconds`, which nothing in the app knows.
    pub fn things(&self, between: f64, seconds: f32) -> Vec<Thing> {
        self.things_for(between, seconds, None, None).0
    }

    /// The same for these eyes, or all in full without them. Sides of blocks that are flat for all
    /// eyes are put together, as there are very many, and go to `far` if it is given. The second is
    /// whether more sides are to come.
    fn things_for(
        &self,
        between: f64,
        seconds: f32,
        eyes: Option<&Near>,
        mut far: Option<&mut Vec<AllFar>>,
    ) -> (Vec<Thing>, bool) {
        let world = self.world();
        let (mut all, mut late) = (Vec::new(), false);
        let Some(root) = world.tree.root() else {
            return (all, late);
        };
        let now = world.now as f64 + between;
        let mut next = vec![(root, DMat4::IDENTITY, None)];
        while let Some((id, up, model)) = next.pop() {
            if world.tree.get(id, "node.shown") == Some(&Value::Flag(false)) {
                continue;
            }
            let mine = |person| self.here.as_ref().is_none_or(|h| h.contains(&person));
            if let Some(Value::Int(person)) = world.tree.get(id, "node.for")
                && !mine(*person)
            {
                continue;
            }
            let at = up * matrix(&self.drawn(&world, id, between));
            let (model, part) = seen(&world, id, model);
            if let Some((made, power)) = &model {
                let pieces = made.model.pieces.iter().enumerate();
                for (number, piece) in pieces.filter(|(_, p)| Some(p.part) == part) {
                    let Some(own) = piece.pose(seconds, *power) else {
                        continue;
                    };
                    all.push(Thing {
                        of: id,
                        made: made.clone(),
                        piece: number,
                        pose: at * out_of_voxels() * own.as_dmat4(),
                        power: *power,
                        detail: None,
                        casts: None,
                    });
                }
            }
            let to = (&mut all, far.as_deref_mut());
            late |= self.walls.add(&world, id, at, (now, seconds), eyes, to);
            let down = world.tree.down(id).iter();
            next.extend(down.map(|d| (*d, at, model.clone())));
        }
        (all, late)
    }
}

/// Who is so near that sides of blocks are not flat.
struct Near {
    /// Where eyes are, and up to how many metres from them.
    eyes: Vec<(DVec3, f64)>,
    /// When sides that are not there yet wait for the next picture, on the clock of `now_ms`.
    until: f64,
}

/// For small keys of the engine's own, of which there are very many in each picture.
#[derive(Default)]
struct Quick(u64);

impl Hasher for Quick {
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }

    fn write(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|b| self.write_u64(u64::from(*b)));
    }

    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }

    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
}

type Quickly<K, V> = HashMap<K, V, BuildHasherDefault<Quick>>;

/// Most sides and pieces of the blocks of a node that are drawn, those put together counted once.
const MOST_SEEN: usize = 500_000;
/// Sides of larger blocks are put together from those of 32 voxels.
const TILE: u8 = 5;
/// How many looks there are of a block without variants of its own.
const LOOKS: u32 = 4;
/// The piece of a block that is its slanted side, after the other six.
const SLANTED: usize = 6;

/// A side of a block, or a piece of its model, from the node with the blocks.
struct Wall {
    made: Rc<Made>,
    piece: usize,
    pose: DMat4,
    power: f32,
    detail: Option<Rc<Detail>>,
    /// Of a side: where, and which block it is. Those with variants look different.
    side: Option<(Place, u16, Option<u8>)>,
}

/// Flat sides of a chunk that are the same but for their places. Most of what is seen of a large
/// world is this, and it stays the same from picture to picture.
struct Plain {
    made: Rc<Made>,
    piece: usize,
    casts: Rc<Made>,
    /// Where they are among the models of a picture, and the number of that picture.
    known: Cell<(u64, [usize; 2])>,
    /// Metres from the corner of the chunk, and sizes.
    all: Vec<[Vec3; 2]>,
}

/// The flat sides of a chunk, somewhere.
struct Far {
    of: Id,
    /// From metres around the corner of the chunk to metres in the world.
    pose: DMat4,
    plain: Rc<Vec<Plain>>,
}

/// Those of all chunks of a node. It is the same one for as long as nothing of it changes.
type AllFar = Rc<Vec<Far>>;

impl Plain {
    /// Of all sides of blocks in a chunk. What else is there is not flat.
    fn all(world: &World, shades: &mut Shades, chunk: &Voxel, walls: &[Wall]) -> Rc<Vec<Self>> {
        let corner = DVec3::from(chunk.map(f64::from)) / VOXELS;
        let mut all: BTreeMap<(usize, usize), Self> = BTreeMap::new();
        for wall in walls {
            let Some(detail) = &wall.detail else {
                continue;
            };
            let Some(made) = world.models.cube(detail, Finest::Block) else {
                continue;
            };
            // All sides of a size throw the same shadow, whatever they are made of.
            let casts = shades.entry((detail.level, detail.slant));
            let casts = casts.or_insert_with(|| made.clone()).clone();
            let own = all
                .entry((made.number, wall.piece))
                .or_insert_with(|| Self {
                    made,
                    piece: wall.piece,
                    casts,
                    known: Cell::new((0, [0; 2])),
                    all: Vec::new(),
                });
            let (size, _, at) = wall.pose.to_scale_rotation_translation();
            own.all.push([(at - corner).as_vec3(), size.as_vec3()]);
        }
        Rc::new(all.into_values().collect())
    }
}

/// What throws the shadows of flat sides, by their size and slant.
type Shades = BTreeMap<(u8, Option<[i8; 3]>), Rc<Made>>;

/// What is seen of the blocks of each node.
#[derive(Default)]
pub(crate) struct Walls(RefCell<BTreeMap<Id, Seen>>);

/// Chunks of this level have a list of their own, so that a change takes little time.
const CHUNK: u8 = 7;

type Looks = HashMap<(u16, u32), Option<(Rc<Made>, Rc<Detail>)>>;

#[derive(Default)]
struct Seen {
    /// What it was made for. The grid shares with the one that is there now what is the same.
    stamp: u64,
    grid: Grid,
    moving: Rc<BTreeMap<Place, Moving>>,
    /// Those with something to see, by their lowest corner. Sides that look alike are together.
    chunks: BTreeMap<Voxel, Vec<Wall>>,
    count: usize,
    /// The same, ready to be drawn, and which of a chunk are not in that.
    plain: BTreeMap<Voxel, (Rc<Vec<Plain>>, Vec<usize>)>,
    shades: Shades,
    /// All of it from where the node was, and the chunks that have more. None if some has changed.
    ready: Option<(DMat4, AllFar, Vec<Voxel>)>,
    /// Chunks near an eye, with each side by itself.
    near: BTreeMap<Voxel, Vec<Wall>>,
    /// Chunks to look at again. Some stay here when there are too many sides.
    stale: BTreeSet<Voxel>,
    looks: Looks,
}

impl Seen {
    fn update(&mut self, world: &World, state: &State) {
        self.stamp = state.stamp;
        let blocks = &world.blocks;
        let (stale, chunks) = (&mut self.stale, &self.chunks);
        state.grid.changes(&self.grid, &mut |at, size, number| {
            // Sides of what is beside it may come or go.
            let edge = 1 << TILE;
            let end = at.map(|v| v + (1 << size));
            let low = at.map(|v| (v - edge) >> CHUNK);
            let high = end.map(|v| (v + edge - 1) >> CHUNK);
            // Nothing is seen inside a large one that is full or empty, but something may have been.
            let is_plain = blocks.shown(number).is_none() || blocks.is_dense(number);
            let inside = |chunk: Voxel| {
                let from = chunk.map(|v| v << CHUNK);
                is_plain && (0..3).all(|a| from[a] > at[a] && from[a] + (1 << CHUNK) < end[a])
            };
            if is_plain && size > CHUNK {
                let was = chunks.keys().filter(|chunk| {
                    (0..3).all(|a| (low[a]..=high[a]).contains(&(chunk[a] >> CHUNK)))
                });
                stale.extend(was);
            }
            for x in low[0]..=high[0] {
                for y in low[1]..=high[1] {
                    let mut z = low[2];
                    while z <= high[2] {
                        if inside([x, y, z]) {
                            // On to the last one that is not.
                            z = ((end[2] - 1) >> CHUNK).max(z + 1);
                            continue;
                        }
                        stale.insert([x, y, z].map(|v| v << CHUNK));
                        z += 1;
                    }
                }
            }
        });
        if !Rc::ptr_eq(&self.moving, &state.moving) {
            let one = |a: &BTreeMap<Place, Moving>, b: &BTreeMap<Place, Moving>| {
                let new = a.keys().filter(|k| !b.contains_key(*k));
                new.map(|(_, at)| grid::corner(*at, CHUNK))
                    .collect::<Vec<_>>()
            };
            self.stale.extend(one(&self.moving, &state.moving));
            self.stale.extend(one(&state.moving, &self.moving));
        }
        (self.grid, self.moving) = (state.grid.clone(), state.moving.clone());
        self.ready = None;
        for chunk in &self.stale {
            self.count -= self.chunks.remove(chunk).map_or(0, |c| c.len());
            self.near.remove(chunk);
            self.plain.remove(chunk);
        }
        while self.count < MOST_SEEN
            && let Some(chunk) = self.stale.pop_first()
        {
            let room = MOST_SEEN - self.count;
            let mut walls = together(still(world, state, chunk, &mut self.looks));
            let full = walls.len() >= room;
            walls.truncate(room);
            self.count += walls.len();
            if full {
                self.stale.insert(chunk);
            }
            if !walls.is_empty() {
                self.chunks.insert(chunk, walls);
            }
        }
    }
}

impl Walls {
    fn any(&self) -> bool {
        self.0.borrow().values().any(|seen| seen.count > 0)
    }

    fn add(
        &self,
        world: &World,
        id: Id,
        at: DMat4,
        (now, seconds): (f64, f32),
        eyes: Option<&Near>,
        (all, far): (&mut Vec<Thing>, Option<&mut Vec<AllFar>>),
    ) -> bool {
        let Some(field) = world.fields.get(&id) else {
            return false;
        };
        let state = &field.state;
        let mut kept = self.0.borrow_mut();
        kept.retain(|id, _| world.fields.contains_key(id));
        let seen = kept.entry(id).or_default();
        if seen.stamp != state.stamp {
            seen.update(world, state);
        }
        let mut moving = Vec::new();
        for (&(level, place), one) in state.moving.iter() {
            if let Some((number, _)) = state.at(&world.blocks, place) {
                let playing = one.playing(id);
                model(
                    world,
                    number,
                    (level, place),
                    Some((playing, now)),
                    &mut moving,
                );
            }
        }
        let mut late = false;
        // Half a chunk from corner to corner, and a little more.
        let half = f64::from(1 << (CHUNK - 1)) / VOXELS;
        let reach = at.x_axis.truncate().length() * half * 1.75;
        let Seen {
            chunks,
            near,
            looks,
            plain,
            shades,
            ready,
            ..
        } = seen;
        let is_near = |chunk: &Voxel| {
            let Some(eyes) = eyes else { return true };
            let middle = DVec3::from(chunk.map(|v| f64::from(v) / VOXELS + half));
            let middle = at.transform_point3(middle);
            let mut eyes = eyes.eyes.iter();
            eyes.any(|(eye, far)| eye.distance(middle) < far + reach)
        };
        let before = near.len();
        near.retain(|chunk, _| is_near(chunk));
        if near.len() != before {
            *ready = None;
        }
        for chunk in chunks.keys().filter(|c| is_near(c)) {
            if near.contains_key(chunk) {
                continue;
            }
            if eyes.is_some_and(|e| lohko_terrain::now_ms() > e.until) {
                late = true;
                break;
            }
            near.insert(*chunk, still(world, state, *chunk, looks));
            *ready = None;
        }
        let mut walls: Vec<&Wall> = Vec::new();
        if let Some(far) = far {
            if ready.as_ref().is_none_or(|(old, ..)| *old != at) {
                let (mut flat, mut more) = (Vec::new(), Vec::new());
                for (chunk, own) in chunks.iter().filter(|(c, _)| !near.contains_key(*c)) {
                    let new = || {
                        let rest = own.iter().enumerate().filter(|(_, w)| w.detail.is_none());
                        let rest = rest.map(|(i, _)| i).collect();
                        (Plain::all(world, shades, chunk, own), rest)
                    };
                    let (plain, rest) = plain.entry(*chunk).or_insert_with(new);
                    if !rest.is_empty() {
                        more.push(*chunk);
                    }
                    if !plain.is_empty() {
                        let corner = DVec3::from(chunk.map(f64::from)) / VOXELS;
                        flat.push(Far {
                            of: id,
                            pose: at * DMat4::from_translation(corner),
                            plain: plain.clone(),
                        });
                    }
                }
                *ready = Some((at, Rc::new(flat), more));
            }
            let (_, flat, more) = ready.as_ref().expect("it was just made");
            if !flat.is_empty() {
                far.push(flat.clone());
            }
            for chunk in more {
                walls.extend(plain[chunk].1.iter().map(|i| &chunks[chunk][*i]));
            }
            walls.extend(near.values().flatten());
        } else {
            let own = chunks.iter();
            walls.extend(own.flat_map(|(c, own)| near.get(c).unwrap_or(own)));
        }
        all.extend(walls.into_iter().chain(&moving).filter_map(|wall| {
            let piece = &wall.made.model.pieces[wall.piece];
            let mut pose = at * wall.pose;
            if piece.moves() {
                pose *= piece.pose(seconds, wall.power)?.as_dmat4();
            }
            Some(Thing {
                of: id,
                made: wall.made.clone(),
                piece: wall.piece,
                pose,
                power: wall.power,
                detail: wall.detail.clone(),
                casts: None,
            })
        }));
        late
    }
}

/// Sides of the same blocks beside each other become one. Far away, where they are flat, that looks
/// the same.
fn together(walls: Vec<Wall>) -> Vec<Wall> {
    // By direction, size, height, block and variant: those beside each other.
    type Key = (usize, u8, i32, u16, Option<u8>);
    let mut all = Vec::new();
    let mut flat: BTreeMap<Key, BTreeMap<[i32; 2], Wall>> = BTreeMap::new();
    for wall in walls {
        let Some(((tile, place), number, variant)) = wall.side else {
            all.push(wall);
            continue;
        };
        let axis = wall.piece / 2;
        let key = (wall.piece, tile, place[axis], number, variant);
        let at = [place[(axis + 1) % 3], place[(axis + 2) % 3]];
        flat.entry(key).or_default().insert(at, wall);
    }
    for ((piece, tile, high, ..), mut left) in flat {
        let (axis, step) = (piece / 2, 1i32 << tile);
        while let Some(([u, v], wall)) = left.pop_first() {
            let mut size = [1, 1];
            while left.remove(&[u, v + size[1] * step]).is_some() {
                size[1] += 1;
            }
            loop {
                let row = |k: i32| [u + size[0] * step, v + k * step];
                if !(0..size[1]).all(|k| left.contains_key(&row(k))) {
                    break;
                }
                (0..size[1]).for_each(|k| _ = left.remove(&row(k)));
                size[0] += 1;
            }
            let (mut low, mut many) = ([high; 3], [1; 3]);
            (low[(axis + 1) % 3], low[(axis + 2) % 3]) = (u, v);
            (many[(axis + 1) % 3], many[(axis + 2) % 3]) = (size[0], size[1]);
            // A block stands on the middle of its floor.
            let middle = |a: usize| f64::from(low[a]) + f64::from(many[a] * step) / 2.0;
            let floor = DVec3::new(middle(0), f64::from(low[1]), middle(2));
            all.push(Wall {
                pose: DMat4::from_translation(floor / VOXELS)
                    * DMat4::from_scale(DVec3::from(many.map(f64::from)) / VOXELS),
                ..wall
            });
        }
    }
    all
}

/// All blocks in a chunk whose clips don't move now.
fn still(world: &World, state: &State, chunk: Voxel, looks: &mut Looks) -> Vec<Wall> {
    let blocks = &world.blocks;
    let bounds = [chunk, chunk.map(|v| v + (1 << CHUNK))];
    let mut all = Vec::new();
    state.leaves(blocks, bounds, &mut |at, size, number| {
        let (Some(shown), Some(level)) = (blocks.shown(number), blocks.level(number)) else {
            return;
        };
        if shown.model.is_some() {
            for place in grid::cells(at, size, level, bounds) {
                // One that is larger than a chunk is in the first of its own.
                let is_here = grid::corner(place, CHUNK) == chunk;
                if is_here && !state.moving.contains_key(&(level, place)) {
                    model(world, number, (level, place), None, &mut all);
                }
            }
            return;
        }
        let tile = level.min(TILE);
        let mut look = |seed: u32| {
            let found = looks.entry((number, seed)).or_insert_with(|| {
                let detail = Detail {
                    material: shown.material.as_deref()?.into(),
                    rule: shown.detail.as_deref().map(Rc::from),
                    level: tile,
                    seed,
                    slant: shown.slant,
                };
                let made = world.models.cube(&detail, Finest::Voxel)?;
                Some((made, Rc::new(detail)))
            });
            found.clone()
        };
        let (wide, step) = (1i32 << size, 1i32 << tile);
        if let Some(way) = shown.slant {
            for place in grid::cells(at, size, level, bounds) {
                let variant = blocks.variant(blocks.seen_at(number, place));
                let seed = variant.map_or_else(
                    || mix(&place.map(|v| (v >> tile) as u32)) % LOOKS,
                    u32::from,
                );
                let Some((made, detail)) = look(seed) else {
                    return;
                };
                for piece in 0..=SLANTED {
                    let (axis, up) = (piece / 2, if piece % 2 == 1 { 1 } else { -1 });
                    if piece < SLANTED {
                        let mut beside = place;
                        beside[axis] += i32::from(up) * step;
                        // Nothing is left of the two that the cut looks at.
                        if way[axis] == up || state.covers(blocks, (tile, beside)) {
                            continue;
                        }
                        let other = state.at(blocks, beside).and_then(|(n, _)| blocks.shown(n));
                        let goes_on =
                            |o: &crate::blocks::Shown| o.level == level && o.slant == Some(way);
                        if way[axis] == 0 && other.is_some_and(goes_on) {
                            continue;
                        }
                    }
                    all.push(Wall {
                        made: made.clone(),
                        detail: Some(detail.clone()),
                        piece,
                        pose: DMat4::from_translation(cells::floor((tile, place)).into())
                            * DMat4::from_scale(DVec3::splat(1.0 / VOXELS)),
                        power: 1.0,
                        side: None,
                    });
                }
            }
            return;
        }
        for side in 0..6 {
            let (axis, up) = (side / 2, side % 2 == 1);
            let (mut low, mut high) = (at, at.map(|v| v + wide));
            if up {
                low[axis] = high[axis] - step;
            } else {
                high[axis] = low[axis] + step;
            }
            for a in 0..3 {
                low[a] = low[a].max(bounds[0][a]);
                high[a] = high[a].min(bounds[1][a]);
            }
            if (0..3).any(|a| low[a] >= high[a]) {
                continue;
            }
            for place in grid::cells(at, size, tile, [low, high]) {
                let mut beside = place;
                beside[axis] += if up { step } else { -step };
                if state.covers(blocks, (tile, beside)) {
                    continue;
                }
                // A cell may be many blocks by place, which look different.
                let variant = blocks.variant(blocks.seen_at(number, place));
                let variant = variant.filter(|_| level == tile);
                let seed = match variant {
                    Some(variant) => variant.into(),
                    None => mix(&place.map(|v| (v >> tile) as u32)) % LOOKS,
                };
                let Some((made, detail)) = look(seed) else {
                    return;
                };
                all.push(Wall {
                    made,
                    detail: Some(detail),
                    piece: side,
                    pose: DMat4::from_translation(cells::floor((tile, place)).into())
                        * DMat4::from_scale(DVec3::splat(1.0 / VOXELS)),
                    power: 1.0,
                    side: Some(((tile, place), number, variant)),
                });
            }
        }
    });
    all
}

/// The pieces of a block with a model. Without a clip that plays, it is as its state's clip ends.
fn model(
    world: &World,
    number: u16,
    place: cells::Place,
    playing: Option<(Playing, f64)>,
    all: &mut Vec<Wall>,
) {
    let Some(shown) = world.blocks.shown(number) else {
        return;
    };
    let Some(made) = shown.model.as_ref().and_then(|l| world.models.known(l)) else {
        return;
    };
    let (playing, now) = match (playing, &shown.clip) {
        (Some((playing, now)), _) => (vec![playing], now),
        (None, Some((clip, _))) => (vec![Playing::once(clip, Id(0), 0, false)], f64::MAX),
        (None, None) => (Vec::new(), 0.0),
    };
    // Each part after the one that it hangs on.
    let mut frames: Vec<Frame> = Vec::new();
    for number in 0..made.model.parts.len() {
        let own = made.rest(number);
        let offset = clips::offset(&made.clips, &playing, number, now);
        let own = own.of_inner(&offset.frame());
        frames.push(match frames.get(made.model.parts[number].up) {
            Some(up) => up.of_inner(&own),
            None => own,
        });
    }
    let at = DMat4::from_translation(cells::floor(place).into());
    for (piece, one) in made.model.pieces.iter().enumerate() {
        all.push(Wall {
            pose: at * matrix(&frames[one.part]) * out_of_voxels(),
            made: made.clone(),
            piece,
            power: shown.power,
            detail: None,
            side: None,
        });
    }
}

type Model = Option<(Rc<Made>, f32)>;

/// The model that a node shows, and which part of it.
fn seen(world: &World, id: Id, above: Model) -> (Model, Option<usize>) {
    if let Some(name) = world.tree.get(id, "model.part").and_then(Value::text) {
        let part = above.as_ref().and_then(|(made, _)| made.part(name));
        return (above, part);
    }
    let power = world.tree.get(id, "model.power").and_then(Value::number);
    let made = world.made(id);
    (made.map(|m| (m, power.unwrap_or(1.0) as f32)), Some(0))
}

/// Draws an app, seen by a camera that goes around all that is in it.
pub struct Picture {
    renderer: Renderer,
    /// Where the pieces are in `library`, by the numbers of the model and the piece.
    places: Quickly<(usize, usize), usize>,
    library: Library,
    /// The middle of what was there first, and how far it reaches.
    around: Option<(DVec3, f64)>,
    flat: Option<Flat>,
    /// What was seen in the last picture.
    eyes: Vec<Eye>,
    /// Files in screen/ that come later: those missing in the last picture, and those told of.
    missing: BTreeSet<String>,
    asked: BTreeSet<String>,
    land: Option<Ground>,
    plants: Option<Plants>,
    /// How far the wind had moved the clouds, and when.
    wind: Option<(f64, DVec3)>,
    /// What doesn't work here and was told.
    told: BTreeSet<String>,
    /// Each picture waits for all of the land. Otherwise it comes in while one looks.
    pub whole: bool,
    /// Another one when `places` begins anew.
    number: u64,
    /// Flat sides as they were drawn last, around which place, with room for all else after them.
    drawn: (Vec<AllFar>, DVec3, Vec<Loose>),
}

/// The land that is drawn.
struct Ground {
    node: Id,
    stream: Stream,
    /// From places in the world to those of the terrain.
    shift: DVec3,
    /// When it was last looked at.
    last: f64,
}

/// How many times their size away cells of land are cut in smaller ones, and from how many pixels
/// of height on. In a lower picture, far cells would else be too small to be seen.
const DETAIL: f64 = 96.0;
const SHARP: f64 = 720.0;
/// `camera.fine` and `camera.voxels` of an eye that is no camera.
const SHARPNESS: [f64; 2] = [6.0, 64.0];
/// Eyes that are so many metres from each other can count places from the same one.
const TOGETHER: f64 = 500.0;
/// Milliseconds for each picture, to make details in.
const MAKING: f64 = 4.0;
/// No more details are made when the graphics card has so many.
const MOST_VERTICES: usize = 6_000_000;
/// Milliseconds for each picture, to make land in. A quarter of the time that a picture takes, if
/// that is more: land would else come very slowly where pictures are slow.
const BUDGET: [f64; 2] = [12.0, 200.0];

/// Who sees a part of the screen.
struct Eye {
    /// The camera. None for the one that goes around everything.
    node: Option<Id>,
    frame: Frame,
    /// From around the eye to its part of the screen.
    view: Mat4,
    /// Left, top, width and height, as shares of the screen.
    /// How large things look, beside an eye that sees 60 degrees.
    zoom: f64,
    /// Metres up to which blocks have all details, and up to which they have voxels.
    sharp: [f64; 2],
    filter: Filter,
    without: Option<Id>,
    person: Option<i64>,
    part: [f64; 4],
}

impl Eye {
    fn at(&self) -> DVec3 {
        self.frame.at.into()
    }

    /// Is this place on the screen in its part?
    fn within(&self, [x, y]: [f64; 2]) -> bool {
        let [left, top, wide, high] = self.part;
        (left..left + wide).contains(&x) && (top..top + high).contains(&y)
    }

    /// Where on the screen a place is, as shares of it. Nothing if this eye doesn't see it.
    fn sees(&self, at: DVec3) -> Option<[f64; 2]> {
        let at = self.view * (at - self.at()).as_vec3().extend(1.0);
        let [x, y] = [at.x / at.w, at.y / at.w].map(f64::from);
        let [left, top, wide, high] = self.part;
        (at.w > 0.0 && x.abs() <= 1.0 && y.abs() <= 1.0)
            .then_some([left + (x + 1.0) / 2.0 * wide, top + (1.0 - y) / 2.0 * high])
    }
}

/// A way into the world from a place on the screen: through which camera, from where, which way,
/// and where in the view that is.
pub type Along = (Id, [f64; 3], [f64; 3], [f64; 2]);

/// Where someone looks from.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// Radians: around, and up.
    pub yaw: f32,
    pub pitch: f32,
    /// In sizes of what there is.
    pub far: f32,
}

impl Look {
    /// From what is seen towards the eye.
    fn from(&self) -> DVec3 {
        let (s, c) = f64::from(self.yaw).sin_cos();
        let (u, d) = f64::from(self.pitch).sin_cos();
        DVec3::new(s * d, u, c * d)
    }
}

impl Picture {
    pub fn new(renderer: Renderer) -> Self {
        Self {
            renderer,
            places: Quickly::default(),
            library: Library::default(),
            around: None,
            flat: None,
            eyes: Vec::new(),
            missing: BTreeSet::new(),
            asked: BTreeSet::new(),
            land: None,
            plants: None,
            wind: None,
            told: BTreeSet::new(),
            whole: false,
            number: next_number(),
            drawn: (Vec::new(), DVec3::ZERO, Vec::new()),
        }
    }

    /// Pictures in screen/ that are missing in what was last drawn. Each is told once.
    pub fn wanted(&mut self) -> Vec<String> {
        let mut all = std::mem::take(&mut self.missing);
        all.retain(|name| self.asked.insert(name.clone()));
        all.into_iter().collect()
    }

    /// Why something can't be drawn on this machine. Each reason is told once.
    pub fn trouble(&mut self) -> Option<String> {
        let whys = [
            ("filters", self.renderer.no_filters()),
            ("sky with air", self.renderer.no_air()),
        ];
        let whys = whys
            .into_iter()
            .filter_map(|(what, why)| Some((what, why?)));
        let mut all = whys.map(|(what, why)| format!("no {what} here: {why}"));
        all.find(|text| self.told.insert(text.clone()))
    }

    /// For another app.
    pub fn clear(&mut self) {
        self.places.clear();
        self.number = next_number();
        self.drawn = (Vec::new(), DVec3::ZERO, Vec::new());
        self.library = Library::default();
        self.around = None;
        self.wind = None;
        self.eyes.clear();
        self.missing.clear();
        self.asked.clear();
        if let Some(old) = self.land.take() {
            old.stream.clear(&mut self.renderer);
        }
        if let Some(flat) = &mut self.flat {
            flat.keep(self.renderer.gl(), |_| false);
        }
    }

    /// Which way into the world a place on the screen is, given in shares of the screen. `to` is a
    /// camera that is held already, also where its part ends.
    pub fn along(&self, [x, y]: [f64; 2], to: Option<Id>) -> Option<Along> {
        let eye = match to {
            Some(id) => self.eyes.iter().find(|e| e.node == Some(id)),
            None => self.eyes.iter().rev().find(|e| e.within([x, y])),
        }?;
        let [left, top, wide, high] = eye.part;
        let at = [(x - left) / wide, (y - top) / high];
        let near = Vec3::new(at[0] as f32 * 2.0 - 1.0, 1.0 - at[1] as f32 * 2.0, -1.0);
        let along = eye.view.inverse().project_point3(near).as_dvec3();
        Some((
            eye.node?,
            eye.frame.at,
            along.normalize_or_zero().to_array(),
            at,
        ))
    }

    /// Where the camera is, once something has been drawn.
    pub fn eye(&self, look: Look) -> Option<Frame> {
        if let Some(eye) = self.eyes.first().filter(|e| e.node.is_some()) {
            return Some(eye.frame);
        }
        let (middle, reach) = self.around?;
        Some(Frame {
            at: (middle + look.from() * reach * f64::from(look.far)).to_array(),
            ..self.around_all(look)
        })
    }

    /// Which way someone looks who goes around everything.
    fn around_all(&self, look: Look) -> Frame {
        let to = look.from();
        let right = DVec3::new(f64::from(look.yaw).cos(), 0.0, -f64::from(look.yaw).sin());
        let up = to.cross(right);
        Frame {
            at: [0.0; 3],
            turn: std::array::from_fn(|i| [right[i], up[i], to[i]]),
            scale: 1.0,
        }
    }

    /// Whether anything moves by itself, so that the next picture is another one.
    pub fn draw(
        &mut self,
        app: &App,
        size: (i32, i32),
        look: Look,
        between: f64,
        seconds: f32,
    ) -> bool {
        let views = app.views(between);
        let start = lohko_terrain::now_ms();
        let near = (!views.is_empty()).then(|| {
            let eye = |v: &View| {
                let far = v.sharp[0].max(v.sharp[1]) * zoom(v.fov as f32);
                (v.frame.at.into(), far)
            };
            let time = if self.whole { f64::INFINITY } else { MAKING };
            Near {
                eyes: views.iter().map(eye).collect(),
                until: start + time,
            }
        });
        let mut far = Vec::new();
        let to = near.is_some().then_some(&mut far);
        let (mut things, more) = app.things_for(between, seconds, near.as_ref(), to);
        let is_empty = things.is_empty() && far.is_empty();
        let (middle, reach) = *self.around.get_or_insert_with(|| around(&things));
        if is_empty {
            self.around = None;
        }
        let mut sky = app.sky(between);
        let has_land = app.world().first_land().is_some();
        if is_empty && !app.has_sky() && !has_land {
            // Nothing but the 2D tree is there, and it has the colours of the style.
            let dark = app.package().style.colour("dark").unwrap_or_default();
            sky.colour = Vec3::from(dark.map(|c| f32::from(c) / 255.0));
        }
        let colour = sky.colour;
        let aspect = |[_, _, wide, high]: [f64; 4]| {
            (f64::from(size.0) * wide / (f64::from(size.1.max(1)) * high)) as f32
        };
        self.eyes = if views.is_empty() {
            let frame = Frame {
                at: (middle + look.from() * reach * f64::from(look.far)).to_array(),
                ..self.around_all(look)
            };
            let away = reach * f64::from(look.far);
            let near = (away * 0.02).clamp(1e-3, 1.0) as f32;
            let part = [0.0, 0.0, 1.0, 1.0];
            let lens = [0.6, aspect(part), near, (away + reach * 50.0) as f32];
            vec![Eye {
                node: None,
                view: sight(&frame, lens),
                zoom: zoom(lens[0]),
                sharp: SHARPNESS,
                filter: Filter::default(),
                without: None,
                person: None,
                frame,
                part,
            }]
        } else {
            let eye = |view: View| {
                let lens = [view.fov, view.near, view.far].map(|v| v as f32);
                let lens = [lens[0], aspect(view.part), lens[1], lens[2]];
                Eye {
                    node: Some(view.node),
                    view: sight(&view.frame, lens),
                    zoom: zoom(lens[0]),
                    sharp: view.sharp,
                    filter: view.filter,
                    without: view.without,
                    person: view.person,
                    frame: view.frame,
                    part: view.part,
                }
            };
            views.into_iter().map(eye).collect()
        };
        let waits = self.grow(app, f64::from(size.1));
        let shift = self.land.as_ref().map_or(DVec3::ZERO, |l| l.shift);
        let here = self.eyes[0].at();
        let flash = app.weather(between).and_then(|w| w.flash(here));
        if let Some(flash) = flash {
            let light = Vec3::new(0.80, 0.86, 1.0) * flash.power;
            sky.above += light * 0.30;
            sky.below += light * 0.15;
        }
        sky.lamps.iter_mut().for_each(|lamp| lamp.at += shift);
        let alive = sky.air.as_ref();
        let alive = alive.is_some_and(|air| air.clouds.is_some() || air.rain.is_some());
        if let Some(clouds) = sky.air.as_mut().and_then(|a| a.clouds.as_mut()) {
            // The wind may change, and clouds go on from where they are.
            if let Some((when, drift)) = self.wind {
                clouds.drift = drift + clouds.wind * (clouds.seconds - when);
            }
            self.wind = Some((clouds.seconds, clouds.drift));
            clouds.at += shift;
            clouds.flash = flash.map(|f| Flash {
                at: f.at + shift,
                ..f
            });
        }
        self.renderer.set_sky(sky);
        self.renderer.grow_clouds(self.whole);
        if self.eyes.len() > 1 || self.eyes[0].part != [0.0, 0.0, 1.0, 1.0] {
            self.renderer.clear(colour.to_array());
        }
        let mut late = more;
        // Only what may be finer differs from eye to eye.
        let sides = 0..things.len();
        let sides: Vec<usize> = sides.filter(|i| things[*i].detail.is_some()).collect();
        let mut around: Option<DVec3> = None;
        // Flat sides are drawn around the same place for a while, so that they stay as they are.
        let (old, last, mut loose) = std::mem::take(&mut self.drawn);
        let is_same = old.len() == far.len() && old.iter().zip(&far).all(|(a, b)| Rc::ptr_eq(a, b));
        let mut last = is_same.then_some(last);
        let plain = far
            .iter()
            .flat_map(|f| f.iter())
            .flat_map(|f| f.plain.iter());
        let first: usize = plain.map(|p| p.all.len()).sum();
        let own: Vec<(Id, i64)> = {
            let world = app.world();
            let whose = |id: Id| match world.tree.get(id, "node.for") {
                Some(Value::Int(person)) => Some((id, *person)),
                _ => None,
            };
            world.tree.ids().filter_map(whose).collect()
        };
        for at in 0..self.eyes.len() {
            late |= self.refine(&app.world(), &mut things, &sides, &self.eyes[at], start);
            self.learn(&things);
            if at == 0 && !is_same {
                self.learn_far(&far);
            }
            let eye = &self.eyes[at];
            // Places are given from near the eye, as they are too coarse from far away.
            let from = match eye.node {
                Some(_) => eye.at().round(),
                None => middle,
            };
            let same = around.filter(|a| a.distance(from) < TOGETHER);
            let from = same
                .or(last)
                .filter(|a| a.distance(from) < TOGETHER)
                .unwrap_or(from);
            let view = eye.view * Mat4::from_translation((from - eye.at()).as_vec3());
            if same.is_some() {
                for i in &sides {
                    let thing = &things[*i];
                    loose[first + *i].model = self.places[&(thing.made.number, thing.piece)];
                }
            } else {
                if last == Some(from) {
                    loose.truncate(first);
                } else {
                    loose.clear();
                    self.loose_far(&far, from, &mut loose);
                    last = Some(from);
                }
                self.loose(&things, from, &mut loose);
                self.renderer.set_loose(&loose, from + shift, Some(view));
                around = Some(from);
            }
            // What is for one person is not for the others at this screen.
            let others = own
                .iter()
                .filter(|(_, p)| eye.person.is_some_and(|e| e != *p));
            let hidden = below(app, others.map(|(id, _)| *id).chain(eye.without));
            if hidden.is_empty() {
                if same.is_some() {
                    self.renderer.see_loose(&loose, Some(view));
                }
            } else {
                let count = |far: &Far| far.plain.iter().map(|p| p.all.len()).sum();
                let own = far
                    .iter()
                    .flat_map(|f| f.iter())
                    .map(|far| (far.of, count(far)));
                let own = own.chain(things.iter().map(|t| (t.of, 1)));
                let (mut first, mut old) = (0, Vec::new());
                for (of, count) in own {
                    if hidden.contains(&of) {
                        for (i, one) in loose.iter_mut().enumerate().skip(first).take(count) {
                            // There is no such model, so nothing is drawn.
                            old.push((i, std::mem::replace(&mut one.model, usize::MAX)));
                        }
                    }
                    first += count;
                }
                self.renderer.see_loose(&loose, Some(view));
                old.into_iter()
                    .for_each(|(i, model)| loose[i].model = model);
            }
            let [left, top, wide, high] = eye.part;
            let (w, h) = (f64::from(size.0), f64::from(size.1));
            let x = [left, left + wide].map(|v| (v * w).round() as i32);
            let y = [top + high, top].map(|v| ((1.0 - v) * h).round() as i32);
            let part = [x[0], y[0], x[1] - x[0], y[1] - y[0]];
            let mut pass = pass(eye.view, eye.at() + shift);
            if let (Some(land), Some(chunks)) = (&self.land, &mut pass.chunks) {
                chunks.keys = &land.stream.drawn;
                chunks.borders = &land.stream.borders;
                chunks.size = WORLD_METRES;
                (chunks.haze, chunks.plants, chunks.walls) = (true, true, true);
            }
            self.renderer.draw_filtered(&pass, part, &eye.filter);
        }
        self.drawn = (far, last.unwrap_or_default(), loose);
        let moves = |t: &Thing| t.power > 0.0 && t.made.model.pieces[t.piece].moves();
        waits || late || alive || things.iter().any(moves)
    }

    /// Makes the land that the first eye sees. Whether some of it is still to come.
    fn grow(&mut self, app: &App, high: f64) -> bool {
        let world = app.world();
        let node = world.first_land();
        let fresh = node.and_then(|id| world.land(id, |lay, _| lay.is_fresh()));
        let other = self.land.as_ref().is_some_and(|l| Some(l.node) != node);
        if (other || fresh == Some(true))
            && let Some(old) = self.land.take()
        {
            old.stream.clear(&mut self.renderer);
        }
        let (Some(node), Some(eye)) = (node, self.eyes.first()) else {
            return false;
        };
        let ground = self.land.get_or_insert_with(|| Ground {
            node,
            stream: Stream::new(WORLD_METRES),
            shift: DVec3::ZERO,
            last: f64::INFINITY,
        });
        let plants = self
            .plants
            .get_or_insert_with(|| Plants::new(&Forms::default()));
        let start = lohko_terrain::now_ms();
        let budget = if self.whole {
            f64::INFINITY
        } else {
            ((start - ground.last) / 4.0).clamp(BUDGET[0], BUDGET[1])
        };
        ground.last = start;
        let late = || lohko_terrain::now_ms() - start >= budget;
        let late: Option<&dyn Fn() -> bool> = budget.is_finite().then_some(&late);
        let detail = DETAIL * (high / SHARP).clamp(0.25, 1.0);
        let at = DVec3::from(world.frame(node).at);
        world.land(node, |lay, dug| {
            ground.shift = lay.origin() - at;
            for [low, high] in lay.news() {
                ground.stream.again(low, high);
            }
            let source = &mut Changed {
                land: &mut lay.land,
                changes: dug,
            };
            let eye = eye.at() + ground.shift;
            ground
                .stream
                .update(source, eye, detail, late, &mut self.renderer);
        });
        if let Some(library) = plants.work(budget) {
            self.renderer.set_models(library);
        }
        ground.stream.stats.pending > 0 || plants.missing() > 0
    }

    /// The 2D tree over the picture, with `sharp` pixels in a point. Whether anything in it moves by
    /// itself.
    pub fn draw_over(
        &mut self,
        app: &App,
        screen: &mut Screen,
        size: (i32, i32),
        sharp: f32,
        seconds: f32,
    ) -> bool {
        let points = [size.0 as f32 / sharp, size.1 as f32 / sharp];
        let around = self.around;
        let eyes = &self.eyes;
        let at = |id: Id| {
            let at = app.place(id).at.into();
            let mut all = eyes.iter().enumerate();
            let [x, y] = all.find_map(|(i, eye)| {
                // Another view may be drawn over it.
                let seen = eye.sees(at)?;
                let over = eyes[i + 1..].iter().any(|e| e.within(seen));
                (!over).then_some(seen)
            })?;
            Some([x as f32 * points[0], y as f32 * points[1]])
        };
        screen.lay(
            app,
            points,
            sharp,
            around.is_some() || self.land.is_some(),
            &at,
        );
        let drawn = screen.drawn(sharp);
        if self.flat.is_none() {
            self.flat = Flat::new(self.renderer.gl()).ok();
        }
        let Some(flat) = &mut self.flat else {
            return false;
        };
        let gl = self.renderer.gl();
        let letters = if flat.has(LETTERS) {
            drawn.letters
        } else {
            Some(screen.all_letters())
        };
        if let Some(delta) = letters {
            let epaint::ImageData::Color(image) = &delta.image;
            let pixels = Pixels {
                size: image.size,
                rows: image.as_raw(),
                at: delta.pos,
            };
            flat.set(gl, LETTERS, &pixels);
        }
        let pictures = &app.package().style.pictures;
        self.missing.clear();
        let mut sheets = Vec::new();
        for part in &drawn.meshes {
            let epaint::Primitive::Mesh(mesh) = &part.primitive else {
                continue;
            };
            let picture = match mesh.texture_id {
                epaint::TextureId::User(number) => number,
                epaint::TextureId::Managed(_) => LETTERS,
            };
            if !flat.has(picture)
                && let Some((name, own)) = pictures.iter().find(|(_, p)| p.number as u64 == picture)
            {
                let Some(rows) = own.rows.get() else {
                    self.missing.insert(name.clone());
                    continue;
                };
                // Alpha is worked in, as in all that is drawn here.
                let worked = rows.as_chunks::<4>().0.iter().flat_map(|p| {
                    let by = |c: u8| (u32::from(c) * u32::from(p[3]) / 255) as u8;
                    [by(p[0]), by(p[1]), by(p[2]), p[3]]
                });
                let rows: Vec<u8> = worked.collect();
                let pixels = Pixels {
                    size: own.size.map(|n| n as usize),
                    rows: &rows,
                    at: None,
                };
                flat.set(gl, picture, &pixels);
            }
            sheets.push(Sheet {
                picture,
                clip: pixels_of(part.clip_rect, size, sharp),
                corners: bytemuck::cast_slice::<epaint::Vertex, Corner>(&mesh.vertices),
                indices: &mesh.indices,
            });
        }
        flat.draw(gl, &sheets, size, sharp);
        let mut moves = false;
        for view in drawn.views {
            let world = app.world();
            let Ok(made) = world.models.get(&view.look) else {
                continue;
            };
            let things = alone(&made, view.power, seconds);
            moves |= view.power > 0.0 && made.model.pieces.iter().any(|p| p.moves());
            drop(world);
            self.learn(&things);
            let (middle, reach) = self::around(&things);
            let mut loose = Vec::new();
            self.loose(&things, middle, &mut loose);
            self.renderer.set_loose(&loose, middle, None);
            let [r, g, b] = view.back.map(|c| f32::from(c) / 255.0);
            let mut sky = Sky {
                colour: Vec3::new(r, g, b),
                ..Sky::default()
            };
            sky.lights.iter_mut().for_each(|l| l.shadows = false);
            self.renderer.set_sky(sky);
            let look = Look {
                yaw: 0.6,
                pitch: 0.4,
                far: 3.6,
            };
            let to = look.from();
            let away = reach * f64::from(look.far);
            let (near, far) = ((away * 0.1) as f32, (away * 4.0) as f32);
            let aspect = view.rect.width() / view.rect.height().max(1.0);
            let matrix = Mat4::perspective_rh_gl(0.6, aspect, near, far)
                * Mat4::look_to_rh(Vec3::ZERO, -to.as_vec3(), Vec3::Y);
            // The renderer counts from the foot of the screen.
            let up = |[x, y, w, h]: [i32; 4]| [x, size.1 - y - h, w, h];
            let whole = {
                let min = (view.rect.min.to_vec2() * sharp).round();
                let by = (view.rect.size() * sharp).round();
                [min.x as i32, min.y as i32, by.x as i32, by.y as i32]
            };
            let clip = pixels_of(view.clip.intersect(view.rect), size, sharp);
            if clip[2] > 0 && clip[3] > 0 {
                let pass = pass(matrix, middle + to * away);
                self.renderer.draw_within(&pass, up(whole), up(clip));
            }
        }
        moves
    }

    /// Sides of blocks get their details where the eye is near, and are flat far away. What takes
    /// too long comes with a later picture, and then this gives true.
    fn refine(
        &self,
        world: &World,
        things: &mut [Thing],
        sides: &[usize],
        eye: &Eye,
        start: f64,
    ) -> bool {
        let ([fine, voxels], zoom, eye) = (eye.sharp, eye.zoom, eye.at());
        let mut late = false;
        let mut found: Quickly<(usize, u8), Option<Rc<Made>>> = Quickly::default();
        let full = self.library.vertices.len() > MOST_VERTICES;
        // All flat sides of a size throw the same shadow, whatever they are made of.
        let mut flat: BTreeMap<_, Option<Rc<Made>>> = BTreeMap::new();
        for i in sides {
            let thing = &mut things[*i];
            let Some(detail) = &thing.detail else {
                continue;
            };
            let casts = flat.entry((detail.level, detail.slant));
            let casts = casts.or_insert_with(|| world.models.cube(detail, Finest::Block));
            thing.casts.clone_from(casts);
            let away = thing.pose.w_axis.truncate().distance(eye) / zoom;
            let mut finest = match away {
                _ if away >= fine.max(voxels) => Finest::Block,
                // One sees nothing of it, but it still throws a shadow.
                _ if !looks_at(thing, detail, eye) => Finest::Block,
                _ if away < fine => Finest::Unit,
                _ => Finest::Voxel,
            };
            let key = |finest| (Rc::as_ptr(detail) as usize, finest as u8);
            if let Some(made) = found.get(&key(finest)) {
                thing.made = made.clone().unwrap_or_else(|| thing.made.clone());
                continue;
            }
            let wanted = key(finest);
            if finest == Finest::Unit && !world.models.has_cube(detail, finest) {
                let slow = !self.whole && lohko_terrain::now_ms() - start > MAKING;
                late |= slow && !full;
                if slow || full {
                    finest = Finest::Voxel;
                }
            }
            let made = world.models.cube(detail, finest);
            found.insert(wanted, made.clone());
            if let Some(made) = made {
                thing.made = made;
            }
        }
        late
    }

    /// Pieces that were not seen before go to the graphics card.
    fn learn(&mut self, things: &[Thing]) {
        let known = self.places.len();
        let casts = things
            .iter()
            .filter_map(|t| Some((t.casts.as_ref()?, t.piece)));
        let all = things.iter().map(|t| (&t.made, t.piece)).chain(casts);
        self.learn_all(all, known);
    }

    /// The same of flat sides, which then know where they are.
    fn learn_far(&mut self, far: &[AllFar]) {
        let known = self.places.len();
        let new = far
            .iter()
            .flat_map(|f| f.iter())
            .flat_map(|f| f.plain.iter());
        let new = new.filter(|p| p.known.get().0 != self.number);
        let new: Vec<&Plain> = new.collect();
        let all = new
            .iter()
            .flat_map(|p| [&p.made, &p.casts].map(|made| (made, p.piece)));
        self.learn_all(all, known);
        for plain in new {
            let place = |made: &Made| self.places[&(made.number, plain.piece)];
            let places = [place(&plain.made), place(&plain.casts)];
            plain.known.set((self.number, places));
        }
    }

    fn learn_all<'a>(&mut self, all: impl Iterator<Item = (&'a Rc<Made>, usize)>, known: usize) {
        // Many of the same come one after another.
        let mut last = None;
        for (made, piece) in all {
            let key = (made.number, piece);
            if last.replace(key) == Some(key) {
                continue;
            }
            let piece = &made.model.pieces[piece];
            self.places.entry(key).or_insert_with(|| {
                let library = &mut self.library;
                let (first, count) = (library.vertices.len(), piece.vertices.len());
                library.vertices.extend_from_slice(&piece.vertices);
                let first_index = library.indices.len() as u32;
                library.indices.extend(first as u32..(first + count) as u32);
                library.ranges.push((first_index, count as u32));
                library.ranges.len() - 1
            });
        }
        if self.places.len() == known {
            return;
        }
        // The renderer may still have those of another app.
        if known == 0 {
            self.renderer.set_things(self.library.clone());
        } else {
            self.renderer.grow_things(&self.library);
        }
    }

    fn loose(&self, things: &[Thing], middle: DVec3, all: &mut Vec<Loose>) {
        let loose = things.iter().map(|thing| {
            let from = DMat4::from_translation(-middle) * thing.pose;
            let (size, turn, at) = from.as_mat4().to_scale_rotation_translation();
            let casts = thing.casts.as_ref().unwrap_or(&thing.made);
            Loose {
                model: self.places[&(thing.made.number, thing.piece)],
                casts: self.places[&(casts.number, thing.piece)],
                middle: at.to_array(),
                turn: turn.to_array(),
                size: size.to_array(),
                dark: 1.0 - thing.power,
            }
        });
        all.extend(loose);
    }

    fn loose_far(&self, far: &[AllFar], middle: DVec3, all: &mut Vec<Loose>) {
        for far in far.iter().flat_map(|f| f.iter()) {
            let from = DMat4::from_translation(-middle) * far.pose;
            let (scale, turn, at) = from.as_mat4().to_scale_rotation_translation();
            for plain in far.plain.iter() {
                let (_, [model, casts]) = plain.known.get();
                all.extend(plain.all.iter().map(|[own, size]| Loose {
                    model,
                    casts,
                    middle: (at + turn * (*own * scale)).to_array(),
                    turn: turn.to_array(),
                    size: (*size * scale).to_array(),
                    dark: 0.0,
                }));
            }
        }
    }
}

/// Nodes and all below them.
fn below(app: &App, ids: impl Iterator<Item = Id>) -> BTreeSet<Id> {
    let world = app.world();
    let (mut all, mut next) = (BTreeSet::new(), ids.collect::<Vec<_>>());
    while let Some(id) = next.pop() {
        next.extend(world.tree.down(id));
        all.insert(id);
    }
    all
}

/// Another one each time, and never 0.
fn next_number() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}

fn zoom(fov: f32) -> f64 {
    30f64.to_radians().tan() / f64::from(fov / 2.0).tan()
}

/// Is an eye in front of a side of a block?
fn looks_at(thing: &Thing, detail: &Detail, eye: DVec3) -> bool {
    let eye = thing.pose.inverse().transform_point3(eye).to_array();
    let (axis, up) = (thing.piece / 2, thing.piece % 2 == 1);
    let wide = f64::from(1u32 << detail.level);
    if let (SLANTED, Some(way)) = (thing.piece, detail.slant) {
        let far = (0..3).map(|a| f64::from(way[a]) * (eye[a] - [0.0, wide / 2.0, 0.0][a]));
        return far.sum::<f64>() > 0.0;
    }
    // Blocks stand on their place, with it in the middle.
    let low = if axis == 1 { 0.0 } else { -wide / 2.0 };
    if up {
        eye[axis] > low + wide
    } else {
        eye[axis] < low
    }
}

/// The number of the picture with all letters. Those of apps count from 0.
const LETTERS: u64 = u64::MAX;

/// From around an eye to its part of the screen. `lens` is how much it sees from top to bottom, how
/// wide its part is for its height, and from where to where it sees.
fn sight(frame: &Frame, [fov, aspect, near, far]: [f32; 4]) -> Mat4 {
    let turn = DMat3::from_cols_array_2d(&frame.turn).transpose();
    let [up, back] = [turn.y_axis, turn.z_axis].map(|v| v.normalize_or_zero().as_vec3());
    Mat4::perspective_rh_gl(fov, aspect, near, far) * Mat4::look_to_rh(Vec3::ZERO, -back, up)
}

fn pass(view: Mat4, eye: DVec3) -> Pass<'static> {
    Pass {
        view_projection: view,
        chunks: Some(Chunks {
            keys: &[],
            size: 1.0,
            borders: &[],
            eye,
            haze: false,
            tint_lod: false,
            edges: false,
            smooth: 1.0,
            plants: false,
            walls: false,
            holes: &[],
        }),
    }
}

/// Left, top, width and height, within the screen.
fn pixels_of(rect: epaint::Rect, (width, height): (i32, i32), sharp: f32) -> [i32; 4] {
    let x = |v: f32| (v * sharp).round().clamp(0.0, width as f32) as i32;
    let y = |v: f32| (v * sharp).round().clamp(0.0, height as f32) as i32;
    let (left, top) = (x(rect.min.x), y(rect.min.y));
    [left, top, x(rect.max.x) - left, y(rect.max.y) - top]
}

/// A model that stands nowhere, with its front to who looks.
fn alone(made: &Rc<Made>, power: f32, seconds: f32) -> Vec<Thing> {
    let mut frames: Vec<Frame> = Vec::new();
    for number in 0..made.model.parts.len() {
        let own = made.rest(number);
        frames.push(match frames.get(made.model.parts[number].up) {
            Some(up) => up.of_inner(&own),
            None => own,
        });
    }
    let pieces = made.model.pieces.iter().enumerate();
    let thing = |(number, piece): (usize, &lohko_models::Piece)| {
        let own = piece.pose(seconds, power)?.as_dmat4();
        Some(Thing {
            of: Id(0),
            made: made.clone(),
            piece: number,
            pose: DMat4::from_rotation_y(std::f64::consts::PI)
                * matrix(&frames[piece.part])
                * out_of_voxels()
                * own,
            power,
            detail: None,
            casts: None,
        })
    };
    pieces.filter_map(thing).collect()
}

/// The middle of all things, and how far they reach from there.
fn around(things: &[Thing]) -> (DVec3, f64) {
    let (mut lo, mut hi) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
    // Pieces that are there many times are measured once.
    let mut boxes = HashMap::new();
    for thing in things {
        let key = (thing.made.number, thing.piece);
        let (low, high) = *boxes.entry(key).or_insert_with(|| {
            let corners = thing.made.model.pieces[thing.piece].vertices.iter();
            let corners = corners.map(|v| Vec3::from(v.position));
            let none = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
            corners.fold(none, |(lo, hi), at| (lo.min(at), hi.max(at)))
        });
        for i in (0..8).filter(|_| low.x <= high.x) {
            let pick = |a: usize| if i >> a & 1 == 1 { high[a] } else { low[a] };
            let at = DVec3::from([pick(0), pick(1), pick(2)].map(f64::from));
            let at = thing.pose.transform_point3(at);
            (lo, hi) = (lo.min(at), hi.max(at));
        }
    }
    if lo.x > hi.x {
        return (DVec3::ZERO, 1.0);
    }
    ((lo + hi) / 2.0, ((hi - lo).length() / 2.0).max(0.05))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{files::Files, package::Package};

    /// Where a side is: its direction, and its corners in voxels.
    fn sides(app: &App, eyes: Option<&Near>) -> Vec<(usize, [i32; 3], [i32; 3])> {
        let (things, late) = app.things_for(0.0, 0.0, eyes, None);
        assert!(!late);
        let side = |t: &Thing| {
            let ends = [[-16.0, 0.0, -16.0], [16.0, 32.0, 16.0]];
            let ends = ends.map(|e| t.pose.transform_point3(DVec3::from(e)) * VOXELS);
            let [low, high] = ends.map(|e| e.to_array().map(|v| v.round() as i32));
            (t.piece, low, high)
        };
        things.iter().map(side).collect()
    }

    fn world(script: &str) -> App {
        let texts = [
            (
                "app.toml",
                "api = 1\nid = \"a\"\nname = \"A\"\nversion = \"1\"",
            ),
            (
                "nodes/app.toml",
                "script.file = \"scripts/app.koto\"\ncells.size = 1",
            ),
            (
                "data/materials.toml",
                "a = { colour = \"#808080\" }\nb = { colour = \"#404040\" }",
            ),
            (
                "data/blocks.toml",
                "[a]\nsize = 32\nmaterial = \"a\"\n[b]\nsize = 32\nmaterial = \"b\"",
            ),
            ("scripts/app.koto", script),
        ];
        let app = Files {
            texts: texts.map(|(p, t)| (p.to_owned(), t.to_owned())).into(),
            folder: "a".into(),
            bytes: BTreeMap::new(),
        };
        let package = Package::load(app, Vec::new()).unwrap();
        let mut app = App::start(package, 1).unwrap();
        app.step();
        app
    }

    /// Cuts sides in those of single blocks again.
    fn single(all: Vec<(usize, [i32; 3], [i32; 3])>) -> BTreeSet<(usize, [i32; 3])> {
        let mut cells = BTreeSet::new();
        for (piece, low, high) in all {
            for x in (low[0]..high[0]).step_by(32) {
                for y in (low[1]..high[1]).step_by(32) {
                    for z in (low[2]..high[2]).step_by(32) {
                        assert!(cells.insert((piece, [x, y, z])), "a side is there twice");
                    }
                }
            }
        }
        cells
    }

    #[test]
    fn far_sides_are_together_and_cover_the_same() {
        let app = world(
            "export on_start = |me, msg|
  me.fill {box: (12, 3, 12), at: (0, -3, 0)}, 'a'
  me.fill {ball: 3, at: (2, 1, 2)}, 'b'
  me.dig {ball: 2, at: (-3, 0, -3)}",
        );
        let far = Near {
            eyes: vec![(DVec3::new(0.0, 500.0, 0.0), 64.0)],
            until: f64::INFINITY,
        };
        let (all, few) = (sides(&app, None), sides(&app, Some(&far)));
        assert!(few.len() * 2 < all.len(), "{} of {}", few.len(), all.len());
        // And so are those that are ready to be drawn.
        let mut ready = Vec::new();
        let (things, _) = app.things_for(0.0, 0.0, Some(&far), Some(&mut ready));
        assert!(things.is_empty());
        let ready = ready.iter().flat_map(|f| f.iter()).flat_map(|far| {
            far.plain.iter().flat_map(|plain| {
                plain.all.iter().map(|[at, size]| {
                    let pose = far.pose
                        * DMat4::from_translation(at.as_dvec3())
                        * DMat4::from_scale(size.as_dvec3());
                    let ends = [[-16.0, 0.0, -16.0], [16.0, 32.0, 16.0]];
                    let ends = ends.map(|e| pose.transform_point3(DVec3::from(e)) * VOXELS);
                    let [low, high] = ends.map(|e| e.to_array().map(|v| v.round() as i32));
                    (plain.piece, low, high)
                })
            })
        });
        assert_eq!(single(ready.collect()), single(few.clone()));
        assert_eq!(single(few), single(all));
    }

    #[test]
    fn near_sides_come_a_few_at_a_time() {
        let app =
            world("export on_start = |me, msg| me.fill {box: (40, 1, 40), at: (0, 0, 0)}, 'a'");
        let eyes = |until| Near {
            eyes: vec![(DVec3::ZERO, 200.0)],
            until,
        };
        let (few, late) = app.things_for(0.0, 0.0, Some(&eyes(f64::NEG_INFINITY)), None);
        assert!(late);
        let (all, late) = app.things_for(0.0, 0.0, Some(&eyes(f64::INFINITY)), None);
        assert!(!late && few.len() * 4 < all.len());
        assert_eq!(all.len(), 2 * 1600 + 4 * 40);
    }
}
