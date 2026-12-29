//! Contact sound is a side effect of the authoritative step. Keep timing here, outside saves,
//! script chance and the messages that a collision sends to actors.

use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use rapier3d::math::Vector;

use super::{HIT, STEP, moves, number, text};
use crate::{
    host::World,
    sounds::{MOST_SHOTS, Shot},
    tree::{Id, Tree},
    value::Value,
};

type Pair = (Id, Id);

pub(super) struct Contact {
    pub pair: Pair,
    pub source: Id,
    pub at: Vector,
    /// From the first body to the second.
    pub normal: Vector,
    pub slip: f32,
    pub mass: f32,
    pub hard: f32,
    pub first: bool,
}

#[derive(Default)]
pub(super) struct Effects {
    on: bool,
    all: bool,
    // At most one scrape or step from a body, even on a seam between two floors.
    strides: BTreeMap<Id, (u64, f32)>,
    rubbed: BTreeMap<Id, u64>,
    struck: BTreeMap<Pair, u64>,
    wet: BTreeSet<Id>,
    pending: Vec<Shot>,
}

fn surface(world: &World, id: Id, inside: Vector) -> Option<&'static str> {
    let own = |key| text(&world.tree, id, key);
    let at = || world.frame(id).seen(inside.to_array().map(f64::from));
    let block = || world.material_at(id, at()).ok().flatten();
    let cell = world.tree.get(id, "cells.size").is_some();
    let material = cell.then(block).flatten();
    Some(
        match own("sound.material")
            .or(material.as_deref())
            .or_else(|| own("model.material"))?
        {
            "wood" | "plank" | "timber" | "bark" => "@wood",
            "metal" | "steel" | "iron" | "glass" | "ice" => "@metal",
            "grass" | "leaves" | "sand" | "gravel" | "earth" | "dirt" => "@earth",
            "rubber" | "cloth" | "snow" | "soft" => "@soft",
            _ => "@stone",
        },
    )
}

impl Effects {
    pub fn begin(&mut self, world: &World, authoritative: bool) {
        let tree = &world.tree;
        self.on = authoritative && !tree.with("sound.contacts").is_empty();
        self.all =
            tree.root().and_then(|id| tree.get(id, "sound.contacts")) == Some(&Value::Flag(true));
        let now = world.now;
        self.strides.retain(|_, (step, _)| *step + 6 >= now);
        self.rubbed.retain(|_, step| *step + 9 > now);
        self.struck.retain(|_, step| *step + 5 > now);
        self.wet.retain(|id| tree.has(*id));
    }

    pub fn source(&self, tree: &Tree, (a, b): Pair) -> Option<Id> {
        if !self.on {
            return None;
        }
        let enabled = |id| tree.get(id, "sound.contacts");
        let off = |id| enabled(id) == Some(&Value::Flag(false)) && Some(id) != tree.root();
        if off(a) || off(b) {
            return None;
        }
        let on = |id| enabled(id) == Some(&Value::Flag(true));
        if !self.all && !(on(a) || on(b)) {
            return None;
        }
        // Prefer a walking body, then one with its own sound, then the moving one.
        let priority = |id| {
            (
                number(tree, id, "sound.stride").is_some(),
                text(tree, id, "sound.impact").is_some(),
                moves(tree, id),
                on(id),
            )
        };
        Some(if priority(b) > priority(a) { b } else { a })
    }

    pub fn contact(&mut self, world: &World, c: Contact) {
        let Contact {
            pair,
            source,
            at,
            normal,
            slip,
            mass,
            hard,
            first,
        } = c;
        let (other, toward) = if source == pair.0 {
            (pair.1, normal)
        } else {
            (pair.0, -normal)
        };
        let tree = &world.tree;
        let ground = || surface(world, other, at + toward * 0.035);
        let weight = mass.log10().clamp(-2.0, 3.0);
        let pitch = 1.08 - 0.105 * weight;
        let now = world.now;
        if first
            && hard >= HIT
            && let Entry::Vacant(entry) = self.struck.entry(pair)
        {
            entry.insert(now);
            let custom = |id| text(tree, id, "sound.impact");
            let file = custom(source).or_else(|| custom(other)).unwrap_or_else(|| {
                let one = surface(world, source, at - toward * 0.035);
                let two = ground();
                // Soft surfaces absorb the blow. Otherwise the more resonant one carries.
                ["@soft", "@earth", "@metal", "@wood"]
                    .into_iter()
                    .find(|f| one == Some(*f) || two == Some(*f))
                    .unwrap_or("@stone")
            });
            let loud = (hard / (hard + 4.0)) * (0.77 + 0.09 * weight);
            self.play(world, (source, other), at, file, loud, pitch);
        }
        if slip < 0.32 || !slip.is_finite() {
            return;
        }
        if let Some(stride) = number(tree, source, "sound.stride") {
            if toward.y > -0.55 {
                return;
            }
            let (last, distance) = self.strides.entry(source).or_default();
            if *last == now {
                return;
            }
            *last = now;
            *distance += slip.min(12.0) * STEP;
            if *distance >= stride as f32 {
                *distance %= stride as f32;
                let file = ground().unwrap_or("@stone");
                self.play(
                    world,
                    (source, other),
                    at,
                    file,
                    0.18 + 0.035 * slip.min(6.0),
                    1.17,
                );
            }
        } else if let Entry::Vacant(entry) = self.rubbed.entry(source) {
            entry.insert(now);
            let loud = (slip / (slip + 3.0)) * (hard / STEP).min(10.0) * 0.019;
            self.play(
                world,
                (source, other),
                at,
                "@scrape",
                loud,
                pitch * (0.65 + 0.07 * slip.min(8.0)),
            );
        }
    }

    pub fn liquid(
        &mut self,
        world: &World,
        id: Id,
        water: Option<(Id, Vector)>,
        speed: f32,
        mass: f32,
    ) {
        let Some((area, at)) = water else {
            self.wet.remove(&id);
            return;
        };
        if !self.wet.insert(id) || speed < 0.7 || self.source(&world.tree, (id, area)).is_none() {
            return;
        }
        let pitch = 1.22 - 0.12 * mass.log10().clamp(-2.0, 3.0);
        self.play(
            world,
            (id, area),
            at,
            "@splash",
            0.85 * speed / (speed + 3.0),
            pitch,
        );
    }

    fn play(
        &mut self,
        world: &World,
        (id, other): Pair,
        at: Vector,
        file: &str,
        loud: f32,
        pitch: f32,
    ) {
        // Mix in a little variation without consuming a roll from a script.
        let seed = (world.now as u32 ^ id.0.rotate_left(13) ^ other.0).wrapping_mul(2654435761);
        let variant = match (seed >> 31, file) {
            (1, "@wood" | "@earth" | "@stone" | "@metal" | "@scrape") => format!("{file}2"),
            _ => file.to_owned(),
        };
        let at = at.to_array().map(f64::from);
        let Ok(mut shot) = world.shot(Some(id), &variant, at) else {
            return;
        };
        shot.whose.extend(world.whose(other));
        shot.volume *= f64::from(loud);
        shot.pitch =
            (shot.pitch * f64::from(pitch) * (0.94 + f64::from(seed & 255) * 0.12 / 255.0))
                .clamp(0.01, 16.0);
        if shot.volume <= 0.001 {
            return;
        }
        if self.pending.len() < 8 {
            self.pending.push(shot);
        } else if let Some(quiet) = self
            .pending
            .iter_mut()
            .min_by(|a, b| a.volume.total_cmp(&b.volume))
            && quiet.volume < shot.volume
        {
            *quiet = shot;
        }
    }

    pub fn finish(&mut self, world: &mut World) {
        // Leave room for authored cues in a pile-up and cap packet traffic on a busy server.
        self.pending.sort_by(|a, b| b.volume.total_cmp(&a.volume));
        let count = (MOST_SHOTS / 2).saturating_sub(world.shots.len());
        for shot in self.pending.drain(..).take(count) {
            world.shoot(shot);
        }
    }
}
