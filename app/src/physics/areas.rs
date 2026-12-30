//! Places with a gravity, a wind or a liquid of their own, and what floats.

use glam::DVec3;
use rapier3d::{math::Vector, prelude::*};

use crate::{
    app::from_engine,
    host::{Message, World},
    land::is_land,
    place::Frame,
    solids::{matrix, vector},
    tree::Id,
    value::Value,
};

use super::{Body, GRAVITY, Kind, Piece, STEP, Sim};

#[derive(PartialEq)]
pub(super) struct Area {
    pub id: Id,
    /// Without one it is everywhere.
    pub form: Option<(String, Vec<f64>)>,
    pub frame: Frame,
    pub gravity: Option<DVec3>,
    pub wind: Option<DVec3>,
    pub liquid: Option<f64>,
}

impl Area {
    /// How far below its surface a place is, in metres. Less than 0 is outside.
    fn depth(&self, at: [f64; 3]) -> f64 {
        let Some((form, size)) = &self.form else {
            return f64::INFINITY;
        };
        let s = self.frame.scale;
        let [x, y, z] = self.frame.seen(at);
        let own = match (form.as_str(), size.as_slice()) {
            ("ball", [r]) => r - (x * x + y * y + z * z).sqrt(),
            ("box", [w, h, d]) => {
                let aside = (w / 2.0 - x.abs()).min(d / 2.0 - z.abs()).min(y);
                if aside < 0.0 { aside.min(h - y) } else { h - y }
            }
            ("capsule", [r, h]) => {
                let near = y.clamp(*r, h - r);
                r - (x * x + (y - near) * (y - near) + z * z).sqrt()
            }
            _ => -1.0,
        };
        own * s
    }
}

/// An area with something to float in.
pub(super) struct Liquid<'a> {
    area: &'a Area,
    /// Of a cubic metre.
    weight: f32,
    /// Where up is in it.
    up: Vector,
}

impl<'a> Liquid<'a> {
    fn of(area: &'a Area) -> Option<Self> {
        let up = matrix(&area.frame).y_axis.as_vec3();
        Some(Self {
            area,
            weight: area.liquid? as f32,
            up: Vector::from_array(up.to_array()),
        })
    }
}

/// What a liquid does to a body: it lifts what is in it by its size, and holds it back. Gives the
/// force, the torque and how much of the body is wet. The first liquid that a lump is in counts.
pub(super) fn floats(
    world: &PhysicsWorld,
    body: &Body,
    liquids: &[Liquid],
    down: DVec3,
) -> (Vector, Vector, Option<(Id, Vector)>, f32) {
    let mut surface = None;
    let own = &world.bodies[body.handle];
    let (middle, mass) = (own.center_of_mass(), own.mass());
    let (mut force, mut torque, mut wet) = (Vector::ZERO, Vector::ZERO, 0.0);
    for Piece {
        collider, lumps, ..
    } in &body.solids
    {
        let at = *world.colliders[*collider].position();
        for lump in lumps {
            let place = at.transform_point(Vector::from_array(lump.at.to_array()));
            let far = place.to_array().map(f64::from);
            let there = liquids.iter().find_map(|l| {
                let half = at.inverse_transform_vector(l.up).abs().to_array();
                let half: f32 = (0..3).map(|i| half[i] * lump.half[i]).sum();
                let part = l.area.depth(far) as f32 / (half * 2.0).max(1e-4) + 0.5;
                (part > 0.0).then_some((l, part.min(1.0)))
            });
            let Some((liquid, part)) = there else {
                continue;
            };
            surface.get_or_insert((liquid.area.id, place));
            let heavy = lump.volume * part * liquid.weight;
            let flows = vector(liquid.area.wind.unwrap_or(DVec3::ZERO));
            let speed = own.velocity_at_point(place) - flows;
            let size = (lump.volume).max(1e-9);
            let slows = heavy * (1.0 + 0.5 * speed.length() / libm::cbrtf(size));
            // Never more than would stop it, or it would shake.
            let most = mass * lump.volume / body.volume.max(1e-9) / STEP / 4.0;
            let push = vector(-down) * heavy - speed * slows.min(most);
            force += push;
            torque += (place - middle).cross(push);
            wet += lump.volume * part;
        }
    }
    (
        force,
        torque,
        surface,
        (wet / body.volume.max(1e-9)).min(1.0),
    )
}

/// How far out of an area something must be to have left it, in metres.
pub(super) const EDGE: f64 = 0.1;

/// Metres.
pub(super) const SEA_DEPTH: f64 = 10_000.0;

impl Sim {
    /// Gravity, wind and liquids, and who comes and goes.
    pub(super) fn areas(&mut self, world: &mut World, told: &mut Vec<Message>) {
        let mut woken = false;
        for area in &mut self.areas {
            let frame = world.frame(area.id);
            woken |= frame != area.frame;
            area.frame = frame;
        }
        if woken {
            self.world.wake_up_all(true);
        }
        let everywhere = self.areas.iter().rev().filter(|a| a.form.is_none());
        let gravity = everywhere.clone().find_map(|a| a.gravity);
        let gravity = gravity.unwrap_or(DVec3::Y * -GRAVITY);
        self.world.gravity = vector(gravity);
        let land = self.grounds.keys().any(|id| is_land(&world.tree, *id));
        if self.areas.is_empty() && !land {
            return;
        }
        for (id, body) in &self.bodies {
            let own = &self.world.bodies[body.handle];
            if body.kind == Kind::Fixed || body.lost || own.is_sleeping() {
                continue;
            }
            let middle = own.center_of_mass().to_array().map(f64::from);
            for area in self.areas.iter().filter(|a| a.form.is_some()) {
                let depth = area.depth(middle);
                let key = (area.id, *id);
                let what = if depth >= 0.0 && self.inside.insert(key) {
                    "entered"
                } else if depth < -EDGE && self.inside.remove(&key) {
                    "left"
                } else {
                    continue;
                };
                if self.quiet {
                    continue;
                }
                for (to, node) in [(area.id, *id), (*id, area.id)] {
                    if world.tree.get(to, "script.file").is_some() {
                        told.push(from_engine(to, what, [("node", Value::Node(node))]));
                    }
                }
            }
            if body.kind != Kind::Moving {
                continue;
            }
            // Of those that say the same thing, one with a shape counts before one without, and
            // then the one that was made last.
            let here = |a: &&Area| a.form.is_some() && a.depth(middle) >= 0.0;
            let mut here: Vec<&Area> = self.areas.iter().rev().filter(here).collect();
            here.extend(everywhere.clone());
            let mass = own.mass();
            let mut force = Vector::ZERO;
            let mut torque = Vector::ZERO;
            let mut down = gravity;
            if let Some(other) = here.iter().find_map(|a| a.gravity) {
                force += vector(other - gravity) * (mass * own.gravity_scale());
                down = other;
            }
            let mut wet = 0.0;
            let sea = land.then(|| self.sea(world, middle)).flatten();
            let areas = self.areas.iter().rev().chain(&sea);
            let liquids: Vec<Liquid> = areas.filter_map(Liquid::of).collect();
            if !liquids.is_empty() {
                let (f, t, surface, w) = floats(&self.world, body, &liquids, down);
                self.effects
                    .liquid(world, *id, surface, own.linvel().length(), mass);
                force += f;
                torque += t;
                wet = w;
            } else {
                self.effects.liquid(world, *id, None, 0.0, mass);
            }
            if let Some(wind) = here.iter().find_map(|a| a.wind) {
                // Half of the weight of air, for each square metre that it blows against.
                let by = vector(wind) - own.linvel();
                let wide = libm::cbrtf(body.volume).powi(2) * (1.0 - wet);
                let most = mass / STEP / 2.0;
                force += by * (0.6 * wide * by.length()).min(most);
            }
            let own = &mut self.world.bodies[body.handle];
            own.add_force(force, false);
            own.add_torque(torque, false);
        }
    }

    /// The sea of the land where a body is, or a lake or river, as an area with water.
    pub(super) fn sea(&self, world: &World, middle: [f64; 3]) -> Option<Area> {
        self.grounds.keys().find_map(|id| {
            let frame = world.frame(*id);
            let [x, y, z] = frame.seen(middle);
            let [top, low] = world.land(*id, |lay, dug| lay.water_at([x, z], dug))??;
            // Those who are deep under a lake are not in it.
            if y < low {
                return None;
            }
            let deep = (top - low).min(SEA_DEPTH);
            let low = [x, top - deep, z];
            Some(Area {
                id: *id,
                form: Some(("box".into(), vec![1e4, deep, 1e4])),
                frame: Frame {
                    at: frame.put(low),
                    ..frame
                },
                gravity: None,
                wind: None,
                liquid: Some(1000.0),
            })
        })
    }
}
