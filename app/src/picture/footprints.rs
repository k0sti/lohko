//! A short history of planted shoes on this screen. The terrain and the
//! animation are both already here, even on a guest with sound turned off.

use super::*;
use crate::{app::STEPS_A_SECOND, clips::Playing, lights, physics};
use lohko_render::particles::Sole;
use std::collections::VecDeque;

const LIFE: f64 = 20.0;
const PER_WALKER: usize = 40;
const LIMIT: usize = 200;

struct Print {
    walker: Id,
    born: f64,
    sole: Sole,
}

#[derive(Default)]
pub(super) struct Tracks {
    prints: VecDeque<Print>,
    walking: HashMap<Id, Walk>,
}

struct Walk {
    from: DVec3,
    last: Option<(i64, i64)>,
    seen: f64,
}

// Each gait lasts one cycle. The second shoe is half a cycle behind.
// Remain in the contact interval when the clip runs backwards too.
fn planted(clip: &Playing, now: f64) -> Option<(i64, &'static str)> {
    let contact = match clip.name.as_str() {
        "stride" => 0.375,
        "sprint" => 0.1875,
        _ => return None,
    };
    if clip.stop.is_some() || clip.ended || clip.speed == 0.0 {
        return None;
    }
    let cycle = (now - clip.since as f64) * clip.speed / STEPS_A_SECOND;
    let step = (2.0 * cycle).floor() as i64;
    let part = if step % 2 == 0 { "foot" } else { "other-foot" };
    (cycle.rem_euclid(0.5) <= contact).then_some((step, part))
}

fn imprint(world: &World, land: Id, shift: DVec3, shoe: Frame) -> Option<Sole> {
    // The ankle is six model voxels up and four behind the centre of the sole.
    let at = DVec3::from(shoe.put([0.0, -6.0 / VOXELS, -4.0 / VOXELS]));
    let from = at + DVec3::Y * 0.2;
    let ray = (from.to_array(), [0., -1., 0.], 0.4);
    let mut hit = physics::over_land(world, land, ray).0?;
    if hit.block.is_none() {
        let contact = from - DVec3::Y * hit.far + shift;
        let material = world.land(land, |lay, dug| lay.land.surface_material(contact, dug))??;
        hit.block = crate::land::name(material).map(str::to_owned);
    }
    sole(&hit, shoe, from)
}

fn sole(hit: &physics::Hit, shoe: Frame, from: DVec3) -> Option<Sole> {
    let colour = match hit.block.as_deref()? {
        "snow" => Vec3::new(0.23, 0.32, 0.46),
        "sand" => Vec3::new(0.35, 0.19, 0.07),
        _ => return None,
    };
    let normal = DVec3::from(hit.face);
    if normal.y < 0.65 {
        return None;
    }
    let way = DVec3::from(shoe.way([0., 0., -1.]));
    let across = way.cross(normal).try_normalize()?;
    let size = shoe.scale / VOXELS;
    Some(Sole {
        at: from - DVec3::Y * hit.far + normal * 0.009,
        across: (across * (5.0 * size)).as_vec3(),
        along: (normal.cross(across) * (9.5 * size)).as_vec3(),
        colour,
        alpha: 1.0,
    })
}

impl Tracks {
    fn push(&mut self, print: Print) {
        let own = |p: &Print| p.walker == print.walker;
        if self.prints.iter().filter(|p| own(p)).count() >= PER_WALKER
            && let Some(old) = self.prints.iter().position(own)
        {
            self.prints.remove(old);
        }
        if self.prints.len() == LIMIT {
            self.prints.pop_front();
        }
        self.prints.push_back(print);
    }

    pub fn changed(&mut self, low: DVec3, high: DVec3) {
        // Edited cells affect the slopes immediately beside them too.
        self.prints.retain(|p| {
            let at = p.sole.at;
            at.distance_squared(at.clamp(low, high)) > 0.3 * 0.3
        });
    }

    fn prune(&mut self, seconds: f64, near: impl Fn(DVec3) -> bool) {
        self.prints
            .retain(|p| (0.0..LIFE).contains(&(seconds - p.born)) && near(p.sole.at));
    }

    pub fn update<'a>(
        &mut self,
        app: &App,
        land: (Id, DVec3),
        eyes: &[Eye],
        things: impl Iterator<Item = &'a Thing>,
        between: f64,
    ) {
        let (node, shift) = land;
        let world = app.world();
        let now = world.now as f64 + between;
        let seconds = now / STEPS_A_SECOND;
        let near = |at: DVec3| {
            eyes.iter().any(|e| {
                let here = e.cut.map_or_else(|| e.at(), |c| c.feet);
                at.distance_squared(here) <= 40.0 * 40.0
            })
        };
        self.prune(seconds, |at| near(at - shift));
        for thing in things {
            // One root piece per visible model, including skinned figures.
            if thing.piece != 0 || !thing.made.clips.contains_key("stride") {
                continue;
            }
            let walker = thing.of;
            let at = thing.pose.w_axis.truncate();
            if !near(at) {
                continue;
            }
            let playing = Playing::all(world.tree.get(walker, "model.clips"));
            let Some((since, step, name)) = playing.iter().find_map(|clip| {
                let (step, name) = planted(clip, now)?;
                Some((clip.since, step, name))
            }) else {
                continue;
            };
            let walk = self.walking.entry(walker).or_insert(Walk {
                from: at,
                last: None,
                seen: seconds,
            });
            walk.seen = seconds;
            let moved = at - walk.from;
            if walk.last == Some((since, step)) || moved.x * moved.x + moved.z * moved.z < 0.01 {
                continue;
            }
            walk.last = Some((since, step));
            walk.from = at;
            if let Some(foot) = world.tree.find(walker, name)
                && let Some(shoe) = lights::seen(app, &world, foot, between)
                && let Some(mut sole) = imprint(&world, node, shift, shoe)
            {
                sole.at += shift;
                self.push(Print {
                    walker,
                    born: seconds,
                    sole,
                });
            }
        }
        self.walking
            .retain(|_, walk| (0.0..2.0).contains(&(seconds - walk.seen)));
    }

    pub fn gather(&self, seconds: f64, hidden: &BTreeSet<Id>, soles: &mut Vec<Sole>) {
        for p in &self.prints {
            if !hidden.contains(&p.walker) {
                let left = (1.0 - (seconds - p.born) / LIFE) as f32;
                soles.push(Sole {
                    alpha: 0.52 * left,
                    ..p.sole
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_planted_foot_counts_in_either_direction() {
        let mut clip = Playing::once("stride", Id(1), 0, false);
        assert_eq!(planted(&clip, 3.0), Some((0, "foot")));
        assert_eq!(planted(&clip, 27.0), None);
        assert_eq!(planted(&clip, 31.0), Some((1, "other-foot")));
        clip.speed = -1.0;
        assert_eq!(planted(&clip, 27.0), Some((-1, "other-foot")));
        clip.name = "sprint".into();
        assert_eq!(planted(&clip, 15.0), None);
        assert_eq!(planted(&clip, 60.0), Some((-2, "foot")));
        clip.stop = Some((60, 0.1));
        assert_eq!(planted(&clip, 60.0), None);
    }

    fn on(block: &str) -> Option<Sole> {
        let shoe = Frame {
            at: [0.; 3],
            turn: crate::place::turn([0., 90., 0.]),
            scale: 0.5,
        };
        let hit = physics::Hit {
            node: Id(1),
            far: 0.2,
            face: [0.6, 0.8, 0.0],
            inside: false,
            block: Some(block.into()),
            middle: None,
            wide: None,
        };
        sole(&hit, shoe, DVec3::Y * 0.2)
    }

    #[test]
    fn prints_lie_on_sand_or_snow_and_turn_with_the_shoe() {
        assert!(on("grass").is_none() && on("ice").is_none());
        for sole in [on("sand").unwrap(), on("snow").unwrap()] {
            let normal = Vec3::new(0.6, 0.8, 0.);
            assert!(sole.across.dot(normal).abs() < 1e-6);
            assert!(sole.along.dot(normal).abs() < 1e-6);
            assert!(sole.along.x < -0.1);
        }
    }

    #[test]
    fn keep_the_newest_then_fade_and_forget() {
        let mut tracks = Tracks::default();
        for person in 1..=6 {
            for i in 0..45 {
                let mut sole = on("snow").unwrap();
                sole.at = DVec3::X * i as f64;
                tracks.push(Print {
                    walker: Id(person),
                    born: 1.,
                    sole,
                });
            }
            assert_eq!(tracks.prints.len(), (person as usize * 40).min(200));
        }
        assert_eq!(tracks.prints[0].walker, Id(2));
        assert_eq!(tracks.prints[0].sole.at.x, 5.);
        let mut soles = Vec::new();
        tracks.gather(11., &BTreeSet::from([Id(2)]), &mut soles);
        assert_eq!(soles.len(), 160);
        assert_eq!(soles[0].alpha, 0.26);
        tracks.changed(DVec3::X * 5., DVec3::X * 6.);
        assert_eq!(tracks.prints.len(), 190);
        tracks.prune(20., |p| p.x < 10.);
        assert_eq!(tracks.prints.len(), 15);
        tracks.prune(21., |_| true);
        assert!(tracks.prints.is_empty());
    }
}
