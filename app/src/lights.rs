//! What lights an app: its nodes with `light`, and its `sky`.

use glam::{DVec3, Vec3};
use lohko_render::light::{Lamp, Light, Sky};

use crate::{
    app::App,
    components,
    host::World,
    package,
    place::Frame,
    tree::{Id, Tree},
    value::Value,
};

/// Of a sun with the strength 1, and of a lamp close to it. The rest of the light comes from all around.
const SUN: f32 = 0.55;
/// Of that, on what looks up and on what looks down.
const AROUND: [f32; 2] = [0.54, 0.30];

/// What a property says, or what it is when nobody has said.
fn value(tree: &Tree, id: Id, name: &str) -> Option<Value> {
    let own = tree.get(id, name).cloned();
    own.or_else(|| components::first(name))
}

fn number(tree: &Tree, id: Id, name: &str) -> f32 {
    let value = value(tree, id, name).and_then(|v| v.number());
    value.unwrap_or(0.0) as f32
}

fn colour(tree: &Tree, id: Id, name: &str) -> Vec3 {
    let value = value(tree, id, name);
    let colour = value.as_ref().and_then(Value::text);
    let colour = colour.and_then(package::colour_of).unwrap_or([255; 3]);
    Vec3::from(colour.map(|c| f32::from(c) / 255.0))
}

/// Where a node is, or nothing if it or one above it is not shown.
pub(crate) fn seen(app: &App, world: &World, id: Id, between: f64) -> Option<Frame> {
    let mut frame: Option<Frame> = None;
    for id in std::iter::successors(Some(id), |id| world.tree.up(*id)) {
        if world.tree.get(id, "node.shown") == Some(&Value::Flag(false)) {
            return None;
        }
        let own = app.drawn(world, id, between);
        frame = Some(frame.map_or(own, |inner| own.of_inner(&inner)));
    }
    frame
}

impl App {
    /// Does it say what is behind all else?
    pub(crate) fn has_sky(&self) -> bool {
        let world = self.world();
        let tree = &world.tree;
        tree.ids().any(|id| crate::acts::has(tree, id, "sky"))
    }

    /// The light, `between` this step and the next: 0 to 1. An app with neither a sun nor a sky
    /// gets a clear day, also if it has lamps.
    pub fn sky(&self, between: f64) -> Sky {
        let world = self.world();
        let tree = &world.tree;
        let with = |name: &'static str| tree.ids().filter(move |id| tree.get(*id, name).is_some());
        let mut sky = Sky::default();
        let form = |id: Id| tree.get(id, "light.form").and_then(Value::text);
        let (suns, lamps): (Vec<Id>, Vec<Id>) =
            with("light.form").partition(|id| form(*id) == Some("sun"));
        let shines = |id: Id| {
            let frame = seen(self, &world, id, between)?;
            let strength = number(tree, id, "light.strength") * SUN;
            let colour = colour(tree, id, "light.colour") * strength;
            (strength > 0.0).then_some((frame, colour))
        };
        let lamps = lamps.into_iter().filter_map(|id| {
            let (frame, colour) = shines(id)?;
            let ahead = || DVec3::from(frame.ahead()).as_vec3();
            Some(Lamp {
                at: frame.at.into(),
                colour,
                reach: number(tree, id, "light.reach"),
                cone: (form(id) == Some("cone")).then(|| (ahead(), number(tree, id, "light.cone"))),
            })
        });
        sky.lamps = lamps.collect();
        // The one that was made last counts.
        let has = |id: &Id| {
            tree.properties(*id)
                .any(|(name, _)| name.starts_with("sky."))
        };
        let around = tree.ids().filter(has);
        let around = around
            .filter(|id| seen(self, &world, *id, between).is_some())
            .last();
        if suns.is_empty() && around.is_none() {
            sky.lights.iter_mut().for_each(|l| l.shadows = true);
            return sky;
        }
        if let Some(id) = around {
            let light = colour(tree, id, "sky.light") * number(tree, id, "sky.strength");
            sky.colour = colour(tree, id, "sky.colour");
            [sky.above, sky.below] = AROUND.map(|part| light * part);
            sky.fog = number(tree, id, "sky.fog");
        }
        let shine = suns.into_iter().filter_map(|id| {
            let (frame, colour) = shines(id)?;
            let shadows = value(tree, id, "light.shadows") == Some(Value::Flag(true));
            Some(Light {
                to: DVec3::from(frame.ahead()).as_vec3(),
                colour,
                shadows,
            })
        });
        sky.lights = shine.collect();
        sky
    }
}
