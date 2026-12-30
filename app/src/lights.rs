//! What lights an app: its nodes with `light`, and its `sky`.

use glam::{DVec3, Vec3};
use lohko_render::light::{Lamp, Light, Sky};

use crate::{
    app::{App, STEPS_A_SECOND},
    components,
    host::World,
    package,
    place::Frame,
    tree::{Id, Tree},
    value::Value,
    weather::{self, Weather},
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

/// Where a node is, or nothing if it or one above it is not shown, or is only for people elsewhere.
pub(crate) fn seen(app: &App, world: &World, id: Id, between: f64) -> Option<Frame> {
    let mut frame: Option<Frame> = None;
    for id in std::iter::successors(Some(id), |id| world.tree.up(*id)) {
        if world.tree.get(id, "node.shown") == Some(&Value::Flag(false)) {
            return None;
        }
        if let (Some(Value::Int(person)), Some(here)) = (world.tree.get(id, "node.for"), &app.here)
            && !here.contains(person)
        {
            return None;
        }
        let own = app.drawn(world, id, between);
        frame = Some(frame.map_or(own, |inner| own.of_inner(&inner)));
    }
    frame
}

impl App {
    /// Whose sky counts: of those with one, the node that was made last.
    fn whose_sky(&self, world: &World, between: f64) -> Option<Id> {
        let tree = &world.tree;
        let has = |id: &Id| {
            tree.properties(*id)
                .any(|(name, _)| name.starts_with("sky."))
        };
        let all = tree.ids().filter(has);
        all.filter(|id| seen(self, world, *id, between).is_some())
            .last()
    }

    /// The weather, if the sky has air.
    pub(crate) fn weather(&self, between: f64) -> Option<Weather> {
        let world = self.world();
        let id = self.whose_sky(&world, between)?;
        self.weather_of(&world, id, between)
    }

    /// The listener uses the same visible sky and first visible sun as the picture.
    pub(crate) fn sound_weather(&self) -> Option<(Weather, f32, f32)> {
        let world = self.world();
        let id = self.whose_sky(&world, 0.0)?;
        let weather = self.weather_of(&world, id, 0.0)?;
        let nature = world
            .tree
            .get(id, "sky.nature")
            .and_then(Value::number)
            .unwrap_or_else(|| {
                if world.first_land().is_some() {
                    1.0
                } else {
                    0.0
                }
            });
        let mut night = 0.0;
        if nature > 0.0 {
            let sun = world.tree.ids().find_map(|id| {
                let form = world.tree.get(id, "light.form")?.text()?;
                (form == "sun").then(|| seen(self, &world, id, 0.0))?
            });
            if let Some(frame) = sun {
                night = lohko_render::air::Colours::night(-frame.ahead()[1] as f32);
            }
        }
        Some((weather, nature as f32, night))
    }

    fn weather_of(&self, world: &World, id: Id, between: f64) -> Option<Weather> {
        let tree = &world.tree;
        if value(tree, id, "sky.form")?.text() != Some("air") {
            return None;
        }
        let number = |name: &str| f64::from(number(tree, id, name));
        let wind = value(tree, id, "sky.wind").and_then(|v| v.three());
        Some(Weather {
            at: seen(self, world, id, between)?.at.into(),
            chimneys: tree.get(id, "sky.chimneys") == Some(&Value::Flag(true)),
            insects: tree.get(id, "sky.insects") == Some(&Value::Flag(true)),
            clouds: number("sky.clouds"),
            wind: wind.unwrap_or_default().into(),
            rain: number("sky.rain"),
            snow: number("sky.snow"),
            thunder: number("sky.thunder"),
            volume: number("sky.volume"),
            aurora: number("sky.aurora"),
            seconds: (world.now as f64 + between) / STEPS_A_SECOND,
        })
    }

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
            with("light.form").partition(|id| matches!(form(*id), Some("sun" | "moon")));
        let shines = |id: Id| {
            let frame = seen(self, &world, id, between)?;
            let strength = number(tree, id, "light.strength") * SUN;
            let colour = colour(tree, id, "light.colour") * strength;
            (strength > 0.0).then_some((frame, colour))
        };
        let lamps = |night: f32| {
            lamps
                .iter()
                .copied()
                .filter_map(|id| {
                    let scale = if tree.get(id, "light.night") == Some(&Value::Flag(true)) {
                        if night <= 0.0 {
                            return None;
                        }
                        night
                    } else {
                        1.0
                    };
                    let (frame, colour) = shines(id)?;
                    let ahead = || DVec3::from(frame.ahead()).as_vec3();
                    Some(Lamp {
                        at: frame.at.into(),
                        colour: colour * scale,
                        reach: number(tree, id, "light.reach"),
                        cone: (form(id) == Some("cone"))
                            .then(|| (ahead(), number(tree, id, "light.cone"))),
                    })
                })
                .collect()
        };
        let around = self.whose_sky(&world, between);
        if suns.is_empty() && around.is_none() {
            sky.lamps = lamps(0.0);
            sky.lights.iter_mut().for_each(|l| l.shadows = true);
            return sky;
        }
        if let Some(id) = around {
            let light = colour(tree, id, "sky.light") * number(tree, id, "sky.strength");
            sky.colour = colour(tree, id, "sky.colour");
            [sky.above, sky.below] = AROUND.map(|part| light * part);
            sky.fog = number(tree, id, "sky.fog");
        }
        // What the air leaves of the sun and of the moon.
        let mut left = [Vec3::ONE; 2];
        if let Some(weather) = around.and_then(|id| self.weather_of(&world, id, between)) {
            let toward = |what: &str| {
                let mut all = suns.iter().filter(|id| form(**id) == Some(what));
                let frame = all.find_map(|id| seen(self, &world, *id, between))?;
                Some(-DVec3::from(frame.ahead()).as_vec3())
            };
            let sun = toward("sun").unwrap_or(-sky.lights[0].to.normalize());
            let air = weather.air(sun, toward("moon"));
            let (sun, moon, around) = weather::light(&air);
            left = [sun, moon];
            sky.above *= around;
            sky.below *= around;
            sky.fog = weather.fog(sky.fog);
            sky.colour = air.colours().horizon;
            sky.air = Some(air);
        }
        let night = sky
            .air
            .as_ref()
            .map_or(0.0, |air| ((0.23 - air.sun.y) / 0.18).clamp(0.0, 1.0));
        sky.lamps = lamps(night * night * (3.0 - 2.0 * night));
        let shine = suns.into_iter().filter_map(|id| {
            let (frame, colour) = shines(id)?;
            let colour = colour * left[usize::from(form(id) == Some("moon"))];
            if colour.max_element() < 0.004 {
                return None;
            }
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
