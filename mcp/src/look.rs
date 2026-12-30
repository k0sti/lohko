//! `look`: a picture of a place, from where one sees it well.

use glam::DVec3;
use lohko_app::{Gaze, Layer};

use crate::{
    drawer::{self, LARGEST},
    parts::VOXELS,
    studio,
    tools::{Asked, Told, three},
    world::{Box3, World},
};

/// From top to bottom, in radians.
const FOV: f64 = 0.85;
/// How high the eye is over what it looks at, in degrees. The next one if something is in the way.
const HEIGHTS: [f64; 4] = [25.0, 40.0, 55.0, 70.0];
/// The eye of a person, in metres over the ground.
const PERSON: f64 = 1.6;
/// How far what is looked at reaches, if it is only a place, and how near to it something may be
/// without hiding it.
const PLACE: f64 = 5.0;
const BESIDE: f64 = 1.0;
/// Nearer to the eye than this, something fills the picture.
const CLOSE: f64 = 0.3;

/// Sides from which one looks, with where they are.
pub const SIDES: [(&str, [f64; 2]); 8] = [
    ("north", [0.0, -1.0]),
    ("north-east", [1.0, -1.0]),
    ("east", [1.0, 0.0]),
    ("south-east", [1.0, 1.0]),
    ("south", [0.0, 1.0]),
    ("south-west", [-1.0, 1.0]),
    ("west", [-1.0, 0.0]),
    ("north-west", [-1.0, -1.0]),
];
/// The sides of four pictures in one.
const FOUR: [usize; 4] = [0, 2, 4, 6];
const USUAL: usize = 3;

/// What is looked at, in metres of the layer: its middle, how far it reaches, and how far from its
/// middle something still is a part of it.
struct Aim {
    at: DVec3,
    reach: f64,
    own: f64,
}

fn told(at: DVec3) -> String {
    let [x, y, z] = at.to_array().map(|v| (v * 10.0).round() / 10.0 + 0.0);
    format!("[{x}, {y}, {z}]")
}

fn of_box([low, high]: Box3) -> Aim {
    let [low, high] = [low, high].map(|c| DVec3::from(c.map(f64::from)) / VOXELS);
    let reach = (high - low).length() / 2.0;
    Aim {
        at: (low + high) / 2.0,
        reach,
        own: reach,
    }
}

struct Place<'a> {
    world: &'a World,
    layer: Layer,
}

impl Place<'_> {
    /// The land by nature, or the water over it.
    fn ground(&self, x: f64, z: f64) -> Option<f64> {
        let land = self.world.app.nature(self.layer.id, [x, z]);
        let water = self.world.app.water(self.layer.id, [x, z]);
        land.map(|(y, _)| water.unwrap_or(y))
    }

    fn aim(&self, asked: &Asked) -> Result<Aim, String> {
        let builds = &self.world.builds;
        if let Some(number) = asked.build("build")? {
            if asked.get("at").is_some() {
                return Err("give `build` or `at`, not both".into());
            }
            let build = builds.iter().find(|b| b.number == number);
            let build = build.ok_or_else(|| format!("there is no build {number}"))?;
            if !build.stands {
                return Err(format!(
                    "build {number} doesn't stand now. To see the place, give `at`"
                ));
            }
            return Ok(of_box(build.bounds));
        }
        let at = match asked.get("at") {
            Some(json) if json.as_array().is_some_and(|a| a.len() == 3) => {
                DVec3::from(three(json)?)
            }
            Some(_) => {
                let [x, z] = asked.spot("at")?.expect("it is there");
                DVec3::new(x, self.ground(x, z).unwrap_or(0.0) + 1.0, z)
            }
            None => match builds.iter().rfind(|b| b.stands) {
                Some(build) => return Ok(of_box(build.bounds)),
                None => DVec3::new(0.0, self.ground(0.0, 0.0).unwrap_or(0.0) + 1.0, 0.0),
            },
        };
        Ok(Aim {
            at,
            reach: PLACE,
            own: BESIDE,
        })
    }

    /// How far from the eye blocks or the land hide what it looks at. Leaves and water don't count.
    fn hidden(&self, eye: DVec3, aim: &Aim) -> Option<f64> {
        let app = &self.world.app;
        let frame = app.place(self.layer.id);
        let (way, far) = ((aim.at - eye).normalize_or_zero(), aim.at.distance(eye));
        let along = frame.way(way.to_array());
        let from = frame.put(eye.to_array());
        let met = app.meet(&app.layers(), from, along, far * frame.scale)?;
        let met = met.far / frame.scale;
        (met < far - aim.own || met < CLOSE).then_some(met)
    }

    /// Where an eye on one side is, and if it sees what it looks at.
    fn stand(&self, aim: &Aim, side: usize, far: f64, up: Option<f64>) -> (DVec3, Option<f64>) {
        let [x, z] = SIDES[side].1;
        let flat = DVec3::new(x, 0.0, z).normalize();
        let at = |up: f64| {
            let (high, away) = up.to_radians().sin_cos();
            let mut eye = aim.at + (flat * away + DVec3::Y * high) * far;
            // Not under the ground, but on a cellar one may look from any height that was asked for.
            if up >= 0.0
                && let Some(ground) = self.ground(eye.x, eye.z)
            {
                eye.y = eye.y.max(ground + PERSON);
            }
            (eye, self.hidden(eye, aim))
        };
        match up {
            Some(up) => at(up),
            None => {
                let first = at(HEIGHTS[0]);
                let mut rest = HEIGHTS[1..].iter().map(|up| at(*up));
                match first.1 {
                    None => first,
                    Some(_) => rest.find(|(_, hides)| hides.is_none()).unwrap_or(first),
                }
            }
        }
    }

    fn gaze(&self, eye: DVec3, to: DVec3, lit: bool) -> Gaze {
        let frame = self.world.app.place(self.layer.id);
        let [eye, to] = [eye, to].map(|p| DVec3::from(frame.put(p.to_array())));
        let back = (eye - to).normalize_or_zero();
        Gaze {
            at: eye.to_array(),
            yaw: back.x.atan2(back.z),
            pitch: (-back.y).clamp(-1.0, 1.0).asin(),
            fov: FOV,
            near: 0.05,
            far: 100_000.0,
            lit,
        }
    }
}

pub fn look(world: &mut World, asked: &Asked) -> Result<Told, String> {
    if let Some(told) = studio::look(world, asked)? {
        return Ok(told);
    }
    let layer = world.layer()?;
    let place = Place { world, layer };
    let aim = place.aim(asked)?;
    let from = asked.get("from").map(three).transpose()?.map(DVec3::from);
    let four = asked.flag("four")?;
    let side = asked.text("side")?;
    let up = (asked.get("up").is_some())
        .then(|| asked.within("up", [-80.0, 25.0, 85.0]))
        .transpose()?;
    if from.is_some() && (four || side.is_some() || up.is_some() || asked.get("far").is_some()) {
        return Err(
            "`from` says where the eye is, so `side`, `up`, `far` and `four` don't fit".into(),
        );
    }
    if four && side.is_some() {
        return Err("`four` looks from all sides, so `side` doesn't fit".into());
    }
    let side = match side {
        None => USUAL,
        Some(name) => {
            let names = SIDES.map(|s| s.0);
            let at = names.iter().position(|n| *n == name);
            at.ok_or_else(|| format!("`side` is one of {}", names.join(", ")))?
        }
    };
    // All of it, with a little around it.
    let usual = (aim.reach / (FOV / 2.0).sin() * 1.05).clamp(3.0, 2000.0);
    let far = asked.within("far", [1.0, usual, 2000.0])?;

    let mut eyes = Vec::new();
    if let Some(eye) = from {
        if eye.distance(aim.at) < 0.01 {
            return Err("the eye is where it looks: give another `from` or `at`".into());
        }
        eyes.push((eye, place.hidden(eye, &aim)));
    } else if four {
        eyes.extend(FOUR.map(|side| place.stand(&aim, side, far, up)));
    } else {
        eyes.push(place.stand(&aim, side, far, up));
    }

    let dim = place.world.app.is_dim();
    let gazes: Vec<Gaze> = (eyes.iter())
        .map(|(eye, _)| place.gaze(*eye, aim.at, dim))
        .collect();
    let small = LARGEST.map(|v| v / 2);
    let whole = if four || asked.flag("large")? {
        LARGEST
    } else {
        small
    };
    let each = if four { small } else { whole };
    let drawn = world.draw(&gazes, each)?;
    let rows = match <[Vec<u8>; 4]>::try_from(drawn) {
        Ok(all) => drawer::four(&all, each),
        Err(mut one) => one.remove(0),
    };

    let mut text = format!("Looking at {}", told(aim.at));
    let names = ["Top left", "Top right", "Bottom left", "Bottom right"];
    for (i, (eye, hides)) in eyes.iter().enumerate() {
        text += &match (four, from) {
            (true, _) => format!(
                "\n{}: from the {}, {}",
                names[i],
                SIDES[FOUR[i]].0,
                told(*eye)
            ),
            (_, None) => format!(" from the {}, {}", SIDES[side].0, told(*eye)),
            (_, Some(_)) => format!(" from {}", told(*eye)),
        };
        text += &format!(", {:.0} m away.", eye.distance(aim.at));
        if let Some(far) = hides {
            text += &format!(" Blocks or land are in the way, {far:.1} m from the eye.");
        }
    }
    if dim {
        text += "\nIt is dark there now. The picture is by daylight.";
    }
    Ok(Told {
        text,
        pictures: vec![drawer::png(&rows, whole)?],
    })
}
