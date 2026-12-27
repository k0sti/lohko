//! What is seen of blocks: their sides, put together where nobody is near, and their models.

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet, HashMap},
    rc::Rc,
};

use glam::{DMat4, DVec3, Vec3};
use lohko_catalogue::mix;
use lohko_models::detail::Finest;
use lohko_render::models::{Bend, corners_of};

use crate::{
    bends::{self, Bends, FINEST},
    blocks::{Blocks, Shown},
    cells::{self, Moving, Place, State},
    clips::{self, Playing},
    grid::{self, Corner as Voxel, Grid},
    host::World,
    models::{Casts, Detail, Made, VOXELS},
    place::Frame,
    quick::Quickly,
    tree::Id,
};

use super::{Thing, coarse::Coarse, matrix, out_of_voxels};

/// Who is so near that sides of blocks are not flat.
pub(super) struct Near {
    /// Where eyes are, and up to how many metres from them.
    pub eyes: Vec<(DVec3, f64)>,
    /// When sides that are not there yet wait for the next picture, on the clock of `now_ms`.
    pub until: f64,
}

/// Most sides and pieces of the blocks of a node that are drawn, those put together counted once.
pub(super) const MOST_SEEN: usize = 500_000;

/// Sides of larger blocks are put together from those of 32 voxels.
pub(crate) const TILE: u8 = 5;

/// How many looks there are of a block without variants of its own.
pub(super) const LOOKS: u32 = 4;

/// Milliseconds after which chunks to look at again are sorted anew.
const SORTS: f64 = 700.0;

/// The piece of a block that is its slanted side, after the other six.
pub(super) const SLANTED: usize = 6;

/// A side of a block, or a piece of its model, from the node with the blocks.
pub(super) struct Wall {
    made: Rc<Made>,
    piece: usize,
    pose: DMat4,
    power: f32,
    detail: Option<Rc<Detail>>,
    /// Of a side: where, and which block it is. Those with variants look different.
    side: Option<(Place, u16, Option<u8>)>,
    /// Of the surface of water, which is a little lower than its block.
    sunk: bool,
    /// Of a side of a block with `round`.
    bend: Bend,
}

/// A flat side in a chunk.
#[derive(Clone, Copy)]
pub(super) struct Side {
    /// Metres from the corner of the chunk.
    pub at: Vec3,
    pub size: Vec3,
    pub bend: Bend,
}

/// Flat sides of a chunk that are the same but for their places. Most of what is seen of a large
/// world is this, and it stays the same from picture to picture.
pub(super) struct Plain {
    pub made: Rc<Made>,
    pub piece: usize,
    pub casts: Rc<Made>,
    /// Where they are among the models of a picture, and the number of that picture.
    pub known: Cell<(u64, [usize; 2])>,
    pub all: Vec<Side>,
}

/// The flat sides of the blocks of a node, by chunks in their order.
pub(super) type Chunked = Vec<(Voxel, Rc<Vec<Plain>>)>;

/// Those of a node, somewhere.
pub(super) struct Far {
    pub of: Id,
    /// From the metres of the node to those of the world.
    pub pose: DMat4,
    /// The same one for as long as no block of the node changes.
    pub chunks: Rc<Chunked>,
    /// Chunks that are drawn in another way, as an eye is near.
    pub near: Vec<Voxel>,
}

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
            let casts = shades.entry(detail.casts());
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
            own.all.push(Side {
                at: (at - corner).as_vec3(),
                size: size.as_vec3(),
                bend: wall.bend,
            });
        }
        Rc::new(all.into_values().collect())
    }
}

/// What throws the shadows of flat sides.
type Shades = BTreeMap<Casts, Rc<Made>>;

/// What is seen of the blocks of each node.
#[derive(Default)]
pub(crate) struct Walls(RefCell<BTreeMap<Id, Seen>>);

/// Chunks of this level have a list of their own, so that a change takes little time.
pub(super) const CHUNK: u8 = 7;

/// By the number of a block, the level of a cell of it, and the seed.
pub(super) type Looks = HashMap<(u16, u8, u32), Option<(Rc<Made>, Rc<Detail>)>>;

#[derive(Default)]
pub(super) struct Seen {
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
    /// All of it, and the chunks that have more. None if some has changed.
    ready: Option<(Rc<Chunked>, Vec<Voxel>)>,
    /// Chunks near an eye, with each side by itself.
    near: BTreeMap<Voxel, Vec<Wall>>,
    /// Chunks to look at again. Some stay here when there are too many sides.
    stale: BTreeSet<Voxel>,
    /// The same in the order that they have their turns in, the next one last, and when that was made.
    turns: Vec<Voxel>,
    sorted: f64,
    looks: Looks,
}

impl Seen {
    fn update(&mut self, world: &World, state: &State) {
        self.stamp = state.stamp;
        let blocks = &world.blocks;
        let (stale, chunks) = (&mut self.stale, &self.chunks);
        state.grid.changes(&self.grid, &mut |at, size, number| {
            // Sides of what is beside it may come or go, and the light on smooth ones comes from
            // one block farther. How the ground is cut comes from still one more.
            let edge = (1 + i32::from(blocks.bulge > 0) + i32::from(blocks.fine)) << TILE;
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
    }

    /// Looks again at what has changed, up to a time on the clock of `now_ms`. What has not had its
    /// turn is still seen as it was. Whether something is left for the next picture.
    fn renew(&mut self, world: &World, state: &State, until: Option<f64>, first: &[DVec3]) -> bool {
        if self.stale.is_empty() {
            return false;
        }
        let now = lohko_terrain::now_ms();
        // What is near someone goes first. That is sorted now and then, as there can be very many.
        if self.turns.is_empty() || until.is_none() || now - self.sorted > SORTS {
            let far = |chunk: &Voxel| {
                let at = DVec3::from(chunk.map(|v| f64::from(v) / VOXELS));
                let far = first.iter().map(|eye| eye.distance_squared(at));
                far.fold(f64::MAX, f64::min) as u64
            };
            let mut all: Vec<(u64, Voxel)> = self.stale.iter().map(|c| (far(c), *c)).collect();
            all.sort_unstable_by(|a, b| b.cmp(a));
            self.turns = all.into_iter().map(|(_, chunk)| chunk).collect();
            self.sorted = now;
        }
        let mut changed = false;
        let mut n = 0;
        while let Some(chunk) = self.turns.pop() {
            if self.count >= MOST_SEEN && !self.chunks.contains_key(&chunk) {
                continue;
            }
            if !self.stale.remove(&chunk) {
                continue;
            }
            n += 1;
            changed = true;
            self.count -= self.chunks.remove(&chunk).map_or(0, |c| c.len());
            self.near.remove(&chunk);
            self.plain.remove(&chunk);
            if self.count >= MOST_SEEN {
                self.stale.insert(chunk);
                continue;
            }
            let room = MOST_SEEN - self.count;
            let mut walls = together(still(world, state, chunk, &mut self.looks, false));
            let full = walls.len() >= room;
            walls.truncate(room);
            self.count += walls.len();
            if full {
                self.stale.insert(chunk);
            }
            // There may be something small to see from near.
            let is_mixed = world.blocks.fine
                && state.grid.get(chunk, CHUNK).is_none()
                && !is_inside(&world.blocks, state, chunk);
            if !walls.is_empty() || is_mixed {
                self.chunks.insert(chunk, walls);
            }
            // One at least, or it would never end.
            if n % 4 == 1 && until.is_some_and(|until| lohko_terrain::now_ms() > until) {
                break;
            }
        }
        if changed {
            self.ready = None;
        }
        // What has no room waits until something else goes.
        !self.stale.is_empty() && self.count < MOST_SEEN
    }
}

impl Walls {
    pub(super) fn any(&self) -> bool {
        self.0.borrow().values().any(|seen| seen.count > 0)
    }

    pub(super) fn add(
        &self,
        world: &World,
        id: Id,
        at: DMat4,
        (now, seconds): (f64, f32),
        eyes: Option<&Near>,
        (all, far): (&mut Vec<Thing>, Option<&mut Vec<Far>>),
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
        let mut late = {
            let back = at.inverse();
            let own = eyes.map_or(Vec::new(), |near| {
                let own = near.eyes.iter();
                own.map(|(eye, _)| back.transform_point3(*eye)).collect()
            });
            seen.renew(world, state, eyes.map(|near| near.until), &own)
        };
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
        near.retain(|chunk, _| is_near(chunk));
        for chunk in chunks.keys().filter(|c| is_near(c)) {
            if near.contains_key(chunk) {
                continue;
            }
            if eyes.is_some_and(|e| lohko_terrain::now_ms() > e.until) {
                late = true;
                break;
            }
            near.insert(*chunk, still(world, state, *chunk, looks, true));
        }
        let mut walls: Vec<&Wall> = Vec::new();
        if let Some(far) = far {
            let (flat, more) = ready.get_or_insert_with(|| {
                let (mut flat, mut more) = (Vec::new(), Vec::new());
                for (chunk, own) in chunks.iter() {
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
                        flat.push((*chunk, plain.clone()));
                    }
                }
                (Rc::new(flat), more)
            });
            if !flat.is_empty() {
                far.push(Far {
                    of: id,
                    pose: at,
                    chunks: flat.clone(),
                    near: near.keys().copied().collect(),
                });
            }
            for chunk in more.iter().filter(|c| !near.contains_key(*c)) {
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
                bend: wall.bend,
                bones: Vec::new(),
            })
        }));
        late
    }
}

/// Sides of the same blocks beside each other become one, but for bent ones. Far away, where they
/// are flat, that looks the same.
pub(super) fn together(walls: Vec<Wall>) -> Vec<Wall> {
    // By direction, size, height, block, variant and whether they are sunk: those beside each
    // other.
    type Key = (usize, u8, i32, u16, Option<u8>, bool);
    let mut all = Vec::new();
    let mut flat: BTreeMap<Key, BTreeMap<[i32; 2], Wall>> = BTreeMap::new();
    for wall in walls {
        let Some(((tile, place), number, variant)) = wall.side else {
            all.push(wall);
            continue;
        };
        let axis = wall.piece / 2;
        let key = (wall.piece, tile, place[axis], number, variant, wall.sunk);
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
            let mut size = DVec3::from(many.map(f64::from));
            if wall.sunk {
                size.y *= SURFACE;
            }
            all.push(Wall {
                pose: DMat4::from_translation(floor / VOXELS) * DMat4::from_scale(size / VOXELS),
                // Only what lies under it is.
                bend: Bend::default(),
                ..wall
            });
        }
    }
    all
}

/// All blocks in a chunk whose clips don't move now. Where nobody is near, ground that is `fine` has
/// large sides.
pub(super) fn still(
    world: &World,
    state: &State,
    chunk: Voxel,
    looks: &mut Looks,
    is_near: bool,
) -> Vec<Wall> {
    let blocks = &world.blocks;
    let bounds = [chunk, chunk.map(|v| v + (1 << CHUNK))];
    let mut all = Vec::new();
    if blocks.fine && is_inside(blocks, state, chunk) {
        return all;
    }
    let mut bends = Bends::of_chunk(state, blocks, chunk, 1 << CHUNK);
    let mut shores = BTreeSet::new();
    // Of each kind of block, all of it together.
    let mut means: Quickly<u16, Vec3> = Quickly::default();
    let mut mean = |number: u16| {
        *means
            .entry(number)
            .or_insert_with(|| colour(world, number).unwrap_or_default())
    };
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
        if shown.fine && !is_near {
            return;
        }
        // Water in a block with ground that is `fine` is one surface, which that comes out of.
        let is_shore = |at: Voxel| {
            blocks.fine && {
                let at = grid::corner(at, TILE);
                let has = |is: &dyn Fn(&Shown) -> bool| {
                    let none = |n: u16| !blocks.shown(n).is_some_and(is);
                    !state.grid.all(at, TILE, &none)
                };
                state.grid.get(at, TILE).is_none() && has(&|s| s.fine) && has(&|s| s.waves)
            }
        };
        if shown.waves && size < TILE && is_shore(at) {
            shores.insert((TILE, grid::corner(at, TILE)));
            return;
        }
        let tile = match shown.fine {
            true => size.min(TILE),
            false => level.min(TILE),
        };
        let mut look = |tile: u8, seed: u32| look_of(world, looks, (number, tile, seed));
        let (wide, step) = (1i32 << size, 1i32 << tile);
        if let Some(way) = shown.slant {
            for place in grid::cells(at, size, level, bounds) {
                let variant = blocks.variant(blocks.seen_at(number, place));
                let seed = variant.map_or_else(
                    || mix(&place.map(|v| (v >> tile) as u32)) % LOOKS,
                    u32::from,
                );
                let Some((made, detail)) = look(tile, seed) else {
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
                        let goes_on = |o: &Shown| o.level == level && o.slant == Some(way);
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
                        sunk: false,
                        bend: Bend::default(),
                    });
                }
            }
            return;
        }
        if shown.pillar {
            for place in grid::cells(at, size, level, bounds) {
                let seed = mix(&place.map(|v| (v >> tile) as u32)) % LOOKS;
                let Some((made, detail)) = look(tile, seed) else {
                    return;
                };
                let beside = |piece: usize| {
                    let mut beside = place;
                    beside[piece / 2] += if piece % 2 == 1 { step } else { -step };
                    beside
                };
                let covers = |piece: usize| state.covers(blocks, (tile, beside(piece)));
                let is_in = [0, 1, 4, 5].into_iter().all(covers);
                // Its foot goes into ground that may not be level.
                let under = blocks.shown(state.seen(blocks, beside(2), level));
                let foot = if under.is_some_and(|s| s.round > 0.0) {
                    0.3
                } else {
                    0.0
                };
                for piece in 0..SLANTED {
                    let hidden = match piece {
                        2 | 3 => {
                            covers(piece) || state.seen(blocks, beside(piece), level) == number
                        }
                        _ => is_in,
                    };
                    if hidden {
                        continue;
                    }
                    let wide = f64::from(step);
                    let size = DVec3::new(1.0, 1.0 + foot, 1.0);
                    all.push(Wall {
                        made: made.clone(),
                        detail: Some(detail.clone()),
                        piece,
                        pose: DMat4::from_translation(
                            DVec3::from(cells::floor((tile, place)))
                                - DVec3::Y * foot * wide / VOXELS,
                        ) * DMat4::from_scale(size / VOXELS),
                        power: 1.0,
                        side: None,
                        sunk: false,
                        bend: Bend::default(),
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
                if shown.fine {
                    bends.cut((tile, place), Some(side), &mut |bends, (tile, place)| {
                        let mut beside = place;
                        beside[axis] += if up { 1 } else { -1 } << tile;
                        if state.covers(blocks, (tile, beside)) {
                            return;
                        }
                        let seed = mix(&place.map(|v| (v >> tile) as u32)) % LOOKS;
                        let Some((made, detail)) = look(tile, seed) else {
                            return;
                        };
                        let own = (tile, place);
                        let (bend, is_flat) = bent(bends, number, (own, side), &mut mean);
                        if side == 3 {
                            shores.insert((TILE, grid::corner(place, TILE)));
                        }
                        all.push(Wall {
                            made,
                            detail: Some(detail),
                            piece: side,
                            pose: DMat4::from_translation(cells::floor(own).into())
                                * DMat4::from_scale(DVec3::splat(1.0 / VOXELS)),
                            power: 1.0,
                            sunk: false,
                            side: is_flat.then_some((own, number, None)),
                            bend,
                        });
                    });
                    continue;
                }
                // Nothing is seen between two that are clear in the same way.
                let same = |at: Voxel| {
                    let there = state.at(blocks, at).and_then(|(n, _)| blocks.shown(n));
                    there.is_some_and(|o| o.clear && o.material == shown.material)
                };
                if shown.clear && same(beside) {
                    continue;
                }
                if shown.waves && side != 3 && is_shore(beside) {
                    continue;
                }
                let above = [place[0], place[1] + step, place[2]];
                let sunk = shown.waves
                    && side != 2
                    && !same(above)
                    && !state.covers(blocks, (tile, above));
                // A cell may be many blocks by place, which look different.
                let variant = blocks.variant(blocks.seen_at(number, place));
                let variant = variant.filter(|_| level == tile);
                let seed = match variant {
                    Some(variant) => variant.into(),
                    None => mix(&place.map(|v| (v >> tile) as u32)) % LOOKS,
                };
                let Some((made, detail)) = look(tile, seed) else {
                    return;
                };
                let (bend, is_flat) = match shown.round > 0.0 {
                    true => bent(&mut bends, number, ((tile, place), side), &mut mean),
                    false => (Bend::default(), true),
                };
                let moves = |i: usize| bend.corner(i) != Vec3::ZERO;
                if side == 3 && corners_of(side).into_iter().any(moves) {
                    shores.insert((tile, place));
                }
                let mut size = DVec3::ONE;
                if sunk {
                    size.y = SURFACE;
                }
                // Of those that are sunk, only the surface is put together.
                let is_flat = is_flat && (!sunk || side == 3);
                all.push(Wall {
                    made,
                    detail: Some(detail),
                    piece: side,
                    pose: DMat4::from_translation(cells::floor((tile, place)).into())
                        * DMat4::from_scale(size / VOXELS),
                    power: 1.0,
                    sunk,
                    side: is_flat.then_some(((tile, place), number, variant)),
                    bend,
                });
            }
        }
    });
    if blocks.fine && !is_near {
        coarse(
            world,
            state,
            chunk,
            &mut mean,
            (looks, &mut shores, &mut all),
        );
    }
    for place in shores {
        shore(world, state, place, &mut all, looks);
    }
    all
}

/// How a cell of a block without a model looks.
fn look_of(
    world: &World,
    looks: &mut Looks,
    (number, tile, seed): (u16, u8, u32),
) -> Option<(Rc<Made>, Rc<Detail>)> {
    let found = looks.entry((number, tile, seed)).or_insert_with(|| {
        let shown = world.blocks.shown(number)?;
        let detail = Detail {
            material: shown.material.as_deref()?.into(),
            rule: shown.detail.as_deref().map(Rc::from),
            level: tile,
            fine: shown.fine,
            seed: if shown.clear { 0 } else { seed },
            slant: shown.slant,
            pillar: shown.pillar.then(|| {
                let ends = shown.ends.as_deref().or(shown.material.as_deref());
                ends.unwrap_or_default().into()
            }),
            clear: shown.clear,
        };
        let made = world.models.cube(&detail, Finest::Voxel)?;
        Some((made, Rc::new(detail)))
    });
    found.clone()
}

/// Is a chunk full of ground that is `fine`, and all chunks at its sides too? Nothing is seen there.
fn is_inside(blocks: &Blocks, state: &State, chunk: Voxel) -> bool {
    let is_ground = |n: u16| blocks.shown(n).is_some_and(|own| own.fine);
    let full = |at: Voxel| state.grid.all(at, CHUNK, &is_ground);
    full(chunk)
        && (0..6).all(|side| {
            let mut beside = chunk;
            beside[side / 2] += if side % 2 == 1 { 1 } else { -1 } << CHUNK;
            full(beside)
        })
}

/// The sides of ground that is `fine` in a chunk where nobody is near.
fn coarse(
    world: &World,
    state: &State,
    chunk: Voxel,
    mean: &mut dyn FnMut(u16) -> Vec3,
    (looks, shores, all): (&mut Looks, &mut BTreeSet<Place>, &mut Vec<Wall>),
) {
    let blocks = &world.blocks;
    let Some(mut ground) = Coarse::new(state, blocks, chunk) else {
        return;
    };
    let bounds = [chunk, chunk.map(|v| v + (1 << CHUNK))];
    for at in grid::cells(chunk, CHUNK, TILE, bounds) {
        if ground.is_mixed(at) {
            shores.insert((TILE, at));
        }
        if !ground.is_there(at) {
            continue;
        }
        for side in 0..6 {
            let mut beside = at;
            beside[side / 2] += if side % 2 == 1 { 1 } else { -1 } << TILE;
            if ground.is_there(beside) || state.covers(blocks, (TILE, beside)) {
                continue;
            }
            if side == 3 {
                shores.insert((TILE, at));
            }
            let ring = corners_of(side);
            let Some((number, moved, ways, tones)) = ground.side(at, ring, mean) else {
                continue;
            };
            let seed = mix(&at.map(|v| (v >> TILE) as u32)) % LOOKS;
            let Some((made, detail)) = look_of(world, looks, (number, TILE, seed)) else {
                continue;
            };
            let (bend, is_flat) = bend_of(((TILE, at), side), moved, ways, tones);
            all.push(Wall {
                made,
                detail: Some(detail),
                piece: side,
                pose: DMat4::from_translation(cells::floor((TILE, at)).into())
                    * DMat4::from_scale(DVec3::splat(1.0 / VOXELS)),
                power: 1.0,
                sunk: false,
                side: is_flat.then_some(((TILE, at), number, None)),
                bend,
            });
        }
    }
}

/// How a side of a smooth block goes on in those beside it, and whether it is as flat as any other.
fn bent(
    bends: &mut Bends,
    number: u16,
    (place, side): (Place, usize),
    mean: &mut dyn FnMut(u16) -> Vec3,
) -> (Bend, bool) {
    let moved = bends.of(number, place).unwrap_or_default();
    let ring = corners_of(side);
    let at = ring.map(|i| (place.0, bends::corner_at(place, i)));
    let looks = at.map(|at| bends.looks(number, at));
    let own = mean(number);
    let mut tone = |at| bends.colour(number, at, mean).map(|all| all - own);
    let tones = at.map(|at| tone(at).unwrap_or_default());
    bend_of((place, side), moved, looks, tones)
}

/// The same from what is at its corners.
fn bend_of(
    (place, side): (Place, usize),
    moved: bends::Moved,
    looks: [Vec3; 4],
    tones: [Vec3; 4],
) -> (Bend, bool) {
    let ring = corners_of(side);
    let mut out = Vec3::ZERO;
    out[side / 2] = if side % 2 == 1 { 1.0 } else { -1.0 };
    let is_flat = (0..4).all(|i| {
        let stays = moved[ring[i]] == Vec3::ZERO && tones[i] == Vec3::ZERO;
        stays && (looks[i] == Vec3::ZERO || looks[i].dot(out) > 0.9999)
    });
    if is_flat && moved == bends::Moved::default() {
        return (Bend::default(), true);
    }
    (Bend::new((place.0, side), moved, looks, tones), is_flat)
}

/// Of a block without a model, as it is where each of its sides has one colour.
fn colour(world: &World, number: u16) -> Option<Vec3> {
    let shown = world.blocks.shown(number)?;
    let detail = Detail {
        material: shown.material.as_deref()?.into(),
        rule: shown.detail.as_deref().map(Rc::from),
        level: world.blocks.level(number)?.min(TILE),
        fine: shown.fine,
        seed: 0,
        slant: None,
        pillar: None,
        clear: shown.clear,
    };
    let made = world.models.cube(&detail, Finest::Block)?;
    let [r, g, b, _] = made.model.pieces.first()?.vertices.first()?.color;
    Some(Vec3::from([r, g, b].map(f32::from)) / 255.0)
}

/// The pieces of a block with a model. Without a clip that plays, it is as its state's clip ends.
pub(super) fn model(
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
            sunk: false,
            bend: Bend::default(),
        });
    }
}

/// How high water stands in its block, where nothing is over it.
const SURFACE: f64 = 0.9;

/// The surface of the water beside a block of ground that slopes down into it: over the slope too,
/// so that the two meet where the ground comes out of the water.
fn shore(world: &World, state: &State, (level, at): Place, all: &mut Vec<Wall>, looks: &mut Looks) {
    let (blocks, step) = (&world.blocks, 1i32 << level);
    let around = (0..9).filter(|i| *i != 4).map(|i| {
        let [x, z] = [i % 3 - 1, i / 3 - 1].map(|v| v * step);
        [at[0] + x, at[1], at[2] + z]
    });
    let waves = |at: Voxel| {
        let (number, _) = state.at(blocks, at)?;
        blocks.shown(number)?.waves.then_some(number)
    };
    let around = around.filter_map(|beside| {
        let number = waves(beside).filter(|n| blocks.level(*n) == Some(level))?;
        let above = [beside[0], beside[1] + step, beside[2]];
        waves(above).is_none().then_some(number)
    });
    // Or some of it is in the same block, up to its upper side.
    let part = 1i32 << FINEST;
    let tops = (0..step / part).flat_map(|x| (0..step / part).map(move |z| [x, z]));
    let is_mixed = blocks.fine && state.grid.get(at, level).is_none();
    let own = tops.filter(|_| is_mixed).filter_map(|[x, z]| {
        let top = [at[0] + x * part, at[1] + step - part, at[2] + z * part];
        let above = [top[0], top[1] + part, top[2]];
        waves(top).filter(|_| waves(above).is_none())
    });
    let water = own.chain(around).next();
    let water = water.and_then(|number| Some((number, blocks.shown(number)?)));
    let Some((number, shown)) = water else {
        return;
    };
    let found = looks.entry((number, level, 0)).or_insert_with(|| {
        let detail = Detail {
            material: shown.material.as_deref()?.into(),
            rule: None,
            level,
            fine: false,
            seed: 0,
            slant: None,
            pillar: None,
            clear: true,
        };
        let made = world.models.cube(&detail, Finest::Block)?;
        Some((made, Rc::new(detail)))
    });
    let Some((made, detail)) = found.clone() else {
        return;
    };
    all.push(Wall {
        made,
        detail: Some(detail),
        piece: 3,
        pose: DMat4::from_translation(cells::floor((level, at)).into())
            * DMat4::from_scale(DVec3::new(1.0, SURFACE, 1.0) / VOXELS),
        power: 1.0,
        side: Some(((level, at), number, None)),
        sunk: true,
        bend: Bend::default(),
    });
}
