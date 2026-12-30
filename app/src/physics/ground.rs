//! Blocks and land under those who move: made solid near them, a part at a time.

use std::collections::{BTreeMap, BTreeSet};

use glam::DVec3;
use rapier3d::{math::Vector, prelude::*};

use crate::{
    grid::{Corner, EMPTY},
    host::World,
    models::VOXELS,
    place::Frame,
    solids::{self, CHUNK, Heft, Solid, vector},
    tree::Id,
};

use super::{Body, FASTEST, Hit, Kind, Ray3, STEP, Sim, body_box, number, through};

/// Blocks of a node that become solid only where something is near.
pub(super) struct Ground {
    pub body: Id,
    pub added: usize,
    pub chunks: BTreeMap<Corner, Vec<ColliderHandle>>,
    /// The land, by its smallest chunks. None where nothing is solid.
    pub land: BTreeMap<[u32; 3], Option<ColliderHandle>>,
}

/// Marks the bodies of pieces of ground.
const PIECE: u128 = 1;

/// Names of layers.
pub(super) const LAYERS: usize = 32;

/// Revisit sleeping bodies only after this many new chunks, even in a crowded world.
const TRIM_AFTER: usize = 128;

pub(super) fn of_chunk(chunk: Corner) -> [Corner; 2] {
    [chunk, chunk.map(|v| v + 1)].map(|c| c.map(|v| v << CHUNK))
}

/// The chunks that a box in voxels touches.
pub(super) fn chunks([low, high]: [Corner; 2]) -> impl Iterator<Item = Corner> {
    let side = move |a: usize| (low[a] >> CHUNK)..((high[a] + (1 << CHUNK) - 1) >> CHUNK);
    side(0).flat_map(move |x| side(1).flat_map(move |y| side(2).map(move |z| [x, y, z])))
}

/// The first that a ray meets of the land of a node, and what a script pays for it.
pub(crate) fn over_land(world: &World, id: Id, (from, along, far): Ray3) -> (Option<Hit>, usize) {
    let frame = world.frame(id);
    let end: [f64; 3] = std::array::from_fn(|i| from[i] + along[i] * far);
    let start = DVec3::from(frame.seen(from));
    let way = DVec3::from(frame.seen(end)) - start;
    let (long, along) = (way.length(), way.normalize_or_zero());
    let found = world.land(id, |lay, dug| lay.ray((start, along, long), dug));
    let Some((hit, columns)) = found else {
        return (None, 0);
    };
    let hit = hit.map(|(there, face, within)| {
        let inside = start + along * there - face * 0.05;
        let [a, b] = [DVec3::ZERO, face].map(|v| DVec3::from(frame.put(v.to_array())));
        Hit {
            node: id,
            far: there * far / long.max(1e-9),
            face: (b - a).normalize_or_zero().to_array(),
            inside: within,
            block: world.material_at(id, inside.to_array()).ok().flatten(),
            middle: None,
            wide: None,
        }
    });
    (hit, world.asks(id, columns))
}

/// Where a ray, in voxels, comes into a part of a block between two shares of its way, and where that
/// side looks. `face` is for one that is inside from the beginning.
pub(super) fn part(
    (level, low): (u8, Corner),
    slant: Option<[i8; 3]>,
    (start, way, [mut enters, mut leaves]): (DVec3, DVec3, [f64; 2]),
    mut face: DVec3,
) -> Option<(f64, DVec3)> {
    let wide = f64::from(1u32 << level);
    let low = DVec3::from(low.map(f64::from));
    // It is within all of these planes: how far out it begins, and how fast it goes out.
    let mut within = |out: DVec3, on: DVec3| {
        let (far, goes) = ((start - on).dot(out), way.dot(out));
        if goes.abs() < 1e-12 {
            return far <= 0.0;
        }
        let there = -far / goes;
        if goes > 0.0 {
            leaves = leaves.min(there);
        } else if there > enters {
            (enters, face) = (there, out);
        }
        true
    };
    let sides = DVec3::AXES
        .into_iter()
        .all(|a| within(-a, low) && within(a, low + wide));
    let cut = slant.is_none_or(|out| {
        let out = DVec3::from(out.map(f64::from)).normalize();
        within(out, low + wide / 2.0)
    });
    (sides && cut && enters < leaves).then_some((enters, face))
}

impl Sim {
    /// Makes one piece of the ground of a body. If that stands still, the piece is a body too: when
    /// a body gets or loses a part, Rapier wakes all that lies on its other parts.
    fn lay_ground(&mut self, world: &World, id: Id, solids: Vec<Solid>) -> Vec<ColliderHandle> {
        let of = &self.bodies[&id];
        let mut to = of.handle;
        if of.kind == Kind::Fixed && !solids.is_empty() {
            let piece = RigidBodyBuilder::fixed()
                .pose(*self.world.bodies[to].position())
                .enabled(!of.lost)
                .user_data(PIECE);
            to = self.world.insert_body(piece);
        }
        let made = solids.into_iter().map(|s| self.insert(id, to, s));
        let made: Vec<_> = made.collect();
        self.dress(world, id, &made);
        made
    }

    /// Takes such pieces away.
    pub(super) fn take_ground(&mut self, all: impl IntoIterator<Item = ColliderHandle>) {
        for handle in all {
            // It may have gone with another one of its piece.
            let Some(collider) = self.world.colliders.get(handle) else {
                continue;
            };
            let piece = collider.parent().filter(|b| {
                let body = self.world.bodies.get(*b);
                body.is_some_and(|b| b.user_data == PIECE)
            });
            match piece {
                Some(body) => drop(self.world.remove_body(body)),
                None => drop(self.world.remove_collider(handle)),
            }
        }
    }

    /// Takes away all ground of a body.
    pub(super) fn clear_ground(&mut self, body: Id) {
        let mut all = Vec::new();
        for ground in self.grounds.values_mut().filter(|g| g.body == body) {
            all.extend(std::mem::take(&mut ground.chunks).into_values().flatten());
            all.extend(std::mem::take(&mut ground.land).into_values().flatten());
        }
        self.take_ground(all);
    }

    /// Blocks of a node have changed in these boxes, all of them its own.
    pub(super) fn dug(&mut self, world: &mut World, id: Id, boxes: &[(Id, [Corner; 2])]) {
        let Some(ground) = self.grounds.get_mut(&id) else {
            // A body that moves is all there at once.
            if let Some(body) = self.held.get(&id).copied() {
                self.make(world, body);
                let joints = self.joints.iter();
                let hang = joints.filter(|(j, joint)| **j == body || joint.with == Some(body));
                let hang: Vec<Id> = hang.map(|(id, _)| *id).collect();
                hang.into_iter().for_each(|id| self.join(world, id));
            }
            return;
        };
        let touched = |c: &Corner| {
            // Those beside it too, as blocks at an edge know what is beside them.
            boxes.iter().any(|(_, [low, high])| {
                (0..3).all(|a| c[a] << CHUNK <= high[a] && (c[a] + 1) << CHUNK >= low[a])
            })
        };
        let gone: Vec<Corner> = ground.chunks.keys().copied().filter(touched).collect();
        let gone: Vec<_> = gone
            .iter()
            .filter_map(|c| ground.chunks.remove(c))
            .collect();
        let near = world.land(id, |lay, _| {
            let each = boxes.iter().map(|(_, bounds)| lay.around(*bounds));
            each.flatten().collect::<Vec<_>>()
        });
        let near = near.into_iter().flatten();
        let land = near.filter_map(|c| ground.land.remove(&c).flatten());
        let land: Vec<_> = land.collect();
        self.take_ground(gone.into_iter().flatten().chain(land));
        let frame = world.frame(id);
        for (_, bounds) in boxes {
            let corners = bounds.map(|c| c.map(|v| f64::from(v) / VOXELS));
            let mut around = Aabb::new_invalid();
            for i in 0..8 {
                let at = std::array::from_fn(|a| corners[i >> a & 1][a]);
                around.take_point(vector(frame.put(at)));
            }
            self.wake_near(id, around);
        }
    }

    /// Puts bodies on the ground whose middle is in it now, as land has only a surface: they would
    /// fall for ever. With a box of changed cells, only those that are in what fills these.
    pub(super) fn lift(&mut self, world: &World, id: Id, bounds: Option<[Corner; 2]>) {
        if !self.grounds.contains_key(&id) || world.land_level(id).is_none() {
            return;
        }
        let frame = world.frame(id);
        let seen = |p: Vector| frame.seen(p.to_array().map(f64::from));
        let grid = world.fields.get(&id).map(|f| &f.state.grid);
        let filled = |at: Corner| {
            let Some([low, high]) = bounds else {
                return true;
            };
            (0..3).all(|a| (low[a]..high[a]).contains(&at[a]))
                && grid.and_then(|g| g.get(at, 0)) != Some(EMPTY)
        };
        let is_there = |b: &&Body| b.kind == Kind::Moving && !b.lost && !b.solids.is_empty();
        let mut lifted = Vec::new();
        for body in self.bodies.values().filter(is_there) {
            let middle = seen(self.world.bodies[body.handle].center_of_mass());
            let voxel = middle.map(|v| (v * VOXELS).floor() as i32);
            if !filled(voxel) {
                continue;
            }
            let around = body_box(&self.world, body.handle);
            let ends = [around.mins, around.maxs].map(|p| p.to_array());
            let (mut low, mut high) = (f64::MAX, f64::MIN);
            for i in 0..8 {
                let y = seen(Vector::from_array([0, 1, 2].map(|a| ends[i >> a & 1][a])))[1];
                (low, high) = (low.min(y), high.max(y));
            }
            let Some(free) = world.free_over(id, voxel, high - low) else {
                continue;
            };
            // The ground is smooth, and so is not where its cells end.
            let size = number(&world.tree, id, "cells.size").unwrap_or(1.0);
            let from = frame.put([middle[0], free + size, middle[2]]);
            let down = frame.put([middle[0], free - 2.0 * size, middle[2]]);
            let way = DVec3::from(down) - DVec3::from(from);
            let ray = (from, way.normalize_or_zero().to_array(), way.length());
            let hits = [through(world, id, ray).0, over_land(world, id, ray).0];
            let near = hits.into_iter().flatten().map(|h| h.far);
            let top = near
                .min_by(f64::total_cmp)
                .map_or(free, |far| free + size - far / frame.scale);
            if top > middle[1] {
                let up = -way.normalize_or_zero();
                lifted.push((body.handle, up, (top - low) * frame.scale + 0.01));
            }
        }
        for (handle, up, far) in lifted {
            let own = &mut self.world.bodies[handle];
            let mut at = *own.position();
            at.translation += vector(up * far);
            own.set_position(at, true);
            let (speed, up) = (own.linvel(), vector(up));
            own.set_linvel(speed - up * speed.dot(up).min(0.0), true);
        }
    }

    fn trim_ground(&mut self, world: &World, boxes: &[Aabb]) {
        let mut gone = Vec::new();
        for (&id, ground) in &mut self.grounds {
            if ground.added < TRIM_AFTER {
                continue;
            }
            ground.added = 0;
            let frame = world.frame(id);
            if let Some(field) = world.fields.get(&id) {
                let all = field.state.grid.bounds();
                let near = |around| block_chunks(around, &frame, world.blocks.bulge, all);
                let keep: BTreeSet<_> = boxes.iter().flat_map(near).collect();
                ground.chunks.retain(|chunk, handles| {
                    if keep.contains(chunk) {
                        return true;
                    }
                    gone.append(handles);
                    false
                });
            }
            if let Some(keep) = land_chunks(world, id, &frame, boxes) {
                ground.land.retain(|chunk, handle| {
                    if keep.contains(chunk) {
                        return true;
                    }
                    gone.extend(*handle);
                    false
                });
            }
        }
        self.take_ground(gone);
    }

    /// Makes the blocks solid that are near something that moves.
    pub(super) fn near(&mut self, world: &World) {
        if self.grounds.is_empty() {
            return;
        }
        let awake = |b: &&Body| {
            b.kind == Kind::Moving && !self.world.bodies[b.handle].is_sleeping() && !b.lost
        };
        let bounds = |body: &Body| {
            let speed = self.world.bodies[body.handle]
                .linvel()
                .length()
                .min(FASTEST as f32);
            body_box(&self.world, body.handle).loosened(0.25 + speed * STEP * 2.0)
        };
        let boxes: Vec<_> = self.bodies.values().filter(awake).map(bounds).collect();
        if self.grounds.values().any(|g| g.added >= TRIM_AFTER) {
            // Keep the full reach of moving bodies and the ground under sleepers.
            let moving = self
                .bodies
                .values()
                .filter(|b| b.kind == Kind::Moving && !b.lost);
            let all: Vec<_> = moving.map(|b| bounds(b).loosened(1.0)).collect();
            self.trim_ground(world, &all);
        }
        self.near_land(world, &boxes);
        let mut wanted: Vec<(Id, Corner)> = Vec::new();
        for (id, ground) in &self.grounds {
            let Some(field) = world.fields.get(id) else {
                continue;
            };
            let all = field.state.grid.bounds();
            let frame = world.frame(*id);
            let mut new = BTreeSet::new();
            for around in &boxes {
                for chunk in block_chunks(around, &frame, world.blocks.bulge, all) {
                    if !ground.chunks.contains_key(&chunk) {
                        new.insert(chunk);
                    }
                }
            }
            wanted.extend(new.into_iter().map(|c| (*id, c)));
        }
        for (id, chunk) in wanted {
            let body = self.grounds[&id].body;
            let place = Frame {
                scale: 1.0,
                ..world.frame(body)
            };
            let at = world.frame(id).within(&place);
            let bounds = of_chunk(chunk);
            let with = (&*world.blocks, &*world.models);
            let solids = solids::blocks(&world.fields[&id].state, with, bounds, at, true);
            let made = self.lay_ground(world, body, solids);
            if let Some(ground) = self.grounds.get_mut(&id) {
                ground.chunks.insert(chunk, made);
                ground.added += 1;
            }
        }
    }

    /// Makes the land solid near something that moves.
    fn near_land(&mut self, world: &World, boxes: &[Aabb]) {
        let ids: Vec<Id> = self.grounds.keys().copied().collect();
        for id in ids {
            let frame = world.frame(id);
            let Some(wanted) = land_chunks(world, id, &frame, boxes) else {
                continue;
            };
            let body = self.grounds[&id].body;
            let place = Frame {
                scale: 1.0,
                ..world.frame(body)
            };
            let at = frame.within(&place);
            let grip = world.models.material(None).grip;
            for chunk in wanted {
                if self.grounds[&id].land.contains_key(&chunk) {
                    continue;
                }
                let shape = world.land(id, |lay, dug| lay.solid(chunk, dug)).flatten();
                let solid = shape.map(|shape| Solid {
                    shape,
                    at,
                    heft: Heft::default(),
                    grip,
                    bounce: 0.0,
                    lumps: Vec::new(),
                });
                let made = self.lay_ground(world, body, solid.into_iter().collect());
                let made = made.first().copied();
                let ground = self.grounds.get_mut(&id).expect("it was there");
                ground.land.insert(chunk, made);
                ground.added += 1;
            }
        }
    }
}

fn block_chunks(
    around: &Aabb,
    frame: &Frame,
    bulge: i32,
    all: [Corner; 2],
) -> impl Iterator<Item = Corner> + use<> {
    let (mut low, mut high) = ([i32::MAX; 3], [i32::MIN; 3]);
    for i in 0..8 {
        let ends = [around.mins, around.maxs].map(|p| p.to_array());
        let at = std::array::from_fn(|a| f64::from(ends[i >> a & 1][a]));
        let at = frame.seen(at).map(|v| (v * VOXELS).floor() as i32);
        (0..3).for_each(|a| {
            low[a] = low[a].min(at[a]);
            high[a] = high[a].max(at[a].saturating_add(1));
        });
    }
    // Those with `round` come out of their chunk a little.
    low = low.map(|v| v.saturating_sub(bulge));
    high = high.map(|v| v.saturating_add(bulge));
    (0..3).for_each(|a| {
        low[a] = low[a].max(all[0][a]);
        high[a] = high[a].min(all[1][a]);
    });
    chunks([low, high])
}

fn land_chunks(world: &World, id: Id, frame: &Frame, boxes: &[Aabb]) -> Option<BTreeSet<[u32; 3]>> {
    world.land(id, |lay, _| {
        let touched = boxes.iter().flat_map(|around| {
            let (mut low, mut high) = ([f64::MAX; 3], [f64::MIN; 3]);
            for i in 0..8 {
                let ends = [around.mins, around.maxs].map(|p| p.to_array());
                let at = std::array::from_fn(|a| f64::from(ends[i >> a & 1][a]));
                let at = frame.seen(at);
                (0..3).for_each(|a| {
                    low[a] = low[a].min(at[a]);
                    high[a] = high[a].max(at[a]);
                });
            }
            lay.chunks(low, high)
        });
        touched.collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trimming_releases_distant_colliders_and_empty_chunks() {
        let mut world = World::default();
        let id = world.tree.make(None, "ground");
        world.tree.set(id, "terrain.seed", Some(6.into()));
        world.fields.insert(id, Default::default());
        let mut sim = Sim::new(false);
        let mut collider = || sim.world.insert_collider(ColliderBuilder::ball(1.0), None);
        let near = collider();
        let blocks = collider();
        let land = collider();
        let frame = world.frame(id);
        let bounds = [Aabb::new(Vector::splat(-0.5), Vector::splat(0.5))];
        let here = *land_chunks(&world, id, &frame, &bounds)
            .unwrap()
            .first()
            .unwrap();
        let ground = Ground {
            body: id,
            added: TRIM_AFTER,
            chunks: [
                ([0; 3], vec![near]),
                ([20; 3], vec![blocks]),
                ([30; 3], vec![]),
            ]
            .into(),
            land: [(here, None), ([0; 3], Some(land))].into(),
        };
        sim.grounds.insert(id, ground);
        sim.trim_ground(&world, &bounds);
        let ground = &sim.grounds[&id];
        assert_eq!(ground.chunks.len(), 1);
        assert!(ground.chunks.contains_key(&[0; 3]));
        assert_eq!(ground.land.len(), 1);
        assert!(ground.land.contains_key(&here));
        assert!(sim.world.colliders.contains(near));
        assert!(!sim.world.colliders.contains(blocks));
        assert!(!sim.world.colliders.contains(land));
        assert_eq!(ground.added, 0);
    }
}
