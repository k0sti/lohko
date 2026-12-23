//! Checks of what falls, rolls and walks.

use atom_physics::{EYE, Ground, MOST, Physics, Shape, Solid};
use glam::{DVec3, Vec3};

use super::{Outcome, Random, ground, world::stored};
use crate::{
    landscape::START,
    plants::models::Forms,
    solid::{Huge, Trunks, nth},
    terrain::SEA_METRES,
    world::World,
};

/// A level floor at height 0, with the posts and boxes given.
#[derive(Default)]
struct Floor {
    fixed: Vec<(DVec3, Shape)>,
    loaded: usize,
}

impl Ground for Floor {
    fn size(&self) -> f64 {
        8.0
    }

    fn load(&mut self, chunk: [i32; 3]) -> Option<Solid> {
        self.loaded += 1;
        let low = DVec3::from_array(chunk.map(|c| c as f64 * 8.0));
        let [a, b, c, d] =
            [[0.0, 0.0], [0.0, 8.0], [8.0, 8.0], [8.0, 0.0]].map(|[x, z]| [x, 0.0, z]);
        let inside = |p: DVec3| (p - low).min_element() >= 0.0 && (p - low).max_element() < 8.0;
        let fixed = self.fixed.iter().filter(|(p, _)| inside(*p));
        Some(Solid {
            triangles: if chunk[1] == 0 {
                vec![[a, b, c], [a, c, d]]
            } else {
                Vec::new()
            },
            fixed: fixed
                .map(|(p, s)| ((*p - low).as_vec3().to_array(), s.clone()))
                .collect(),
        })
    }
}

/// The huge world, for as long as it is needed.
struct Place {
    world: World,
    trunks: Trunks,
}

impl Place {
    fn new(changes: &str) -> Self {
        Self {
            world: World::new(&ground::world(changes)),
            trunks: Trunks::new(&Forms::default()),
        }
    }

    fn ground(&mut self, grown: bool) -> Huge<'_> {
        Huge {
            land: &mut self.world.land,
            plants: &mut self.trunks,
            grown,
        }
    }

    /// Height of the ground or water under a place.
    fn floor(&self, place: DVec3) -> f64 {
        let DVec3 { x, y, z } = place;
        self.world.land.terrain.floor(x, y, z).max(SEA_METRES)
    }

    fn top(&self, x: f64, z: f64) -> DVec3 {
        DVec3::new(x, self.floor(DVec3::new(x, 1e7, z)), z)
    }
}

const CRATE: Shape = Shape::Box([0.4; 3]);

fn wait(physics: &mut Physics, ground: &mut dyn Ground, seconds: u32) {
    for _ in 0..seconds * atom_physics::RATE {
        physics.step(ground, Vec3::ZERO);
    }
}

fn places(physics: &Physics) -> Vec<DVec3> {
    physics.loose().map(|t| t.position).collect()
}

/// It must be the same natively and in a browser, so the result is written here. A new
/// version of the simulation may change it.
const SAME: u64 = 0x8e1b_db5b_bfd2_7e01;

pub fn same() -> Outcome {
    let run = || {
        let mut floor = Floor::default();
        let mut physics = Physics::new(DVec3::ZERO);
        for i in 0..40 {
            let by = |k: usize| ((i * k % 11) as f64 - 5.0) * 0.16;
            let speed = Vec3::new((i % 5) as f32 - 2.0, 0.0, (i % 3) as f32);
            physics.throw(
                nth(i),
                DVec3::new(by(3), 1.0 + i as f64 * 0.4, by(7)),
                speed,
            );
        }
        wait(&mut physics, &mut floor, 5);
        physics.hash()
    };
    let hash = run();
    equal!(hash, run());
    ensure!(hash == SAME, "the result is {hash:#x}, not {SAME:#x}");
    Ok(format!("40 things after 300 steps: {hash:x}"))
}

pub fn stacks() -> Outcome {
    let mut floor = Floor::default();
    let mut physics = Physics::new(DVec3::ZERO);
    for i in 0..8 {
        physics.throw(
            CRATE,
            DVec3::new(3.0, 0.4 + 0.8 * i as f64, 3.0),
            Vec3::ZERO,
        );
    }
    wait(&mut physics, &mut floor, 10);
    for (i, p) in places(&physics).into_iter().enumerate() {
        let off = p - DVec3::new(3.0, 0.4 + 0.8 * i as f64, 3.0);
        ensure!(off.length() < 0.05, "crate {i} is off by {off}");
    }
    // Balls roll over the edges of chunks as if there were none.
    physics.clear();
    physics.throw(
        Shape::Ball(0.35),
        DVec3::new(1.0, 0.35, 1.0),
        Vec3::new(8.0, 0.0, 5.0),
    );
    let mut hop = 0.0f64;
    for _ in 0..240 {
        physics.step(&mut floor, Vec3::ZERO);
        hop = hop.max(places(&physics)[0].y - 0.35);
    }
    let gone = places(&physics)[0].x - 1.0;
    ensure!(gone > 8.0 && hop < 0.02, "{gone} m, with hops of {hop} m");
    // The oldest go when there are too many.
    for i in 0..MOST + 10 {
        physics.throw(CRATE, DVec3::new(i as f64, 1.0, 9.0), Vec3::ZERO);
    }
    equal!(physics.counts().0, MOST);
    Ok(format!(
        "8 crates stand after ten seconds, a ball rolls {gone:.1} m"
    ))
}

pub fn falling() -> Outcome {
    let mut random = Random(11);
    let (mut things, mut crates, mut resting, mut most) = (0, 0, 0, 0);
    for changes in [
        "",
        "size=1",
        "y=1",
        "mountains=2.5 red-rock=3",
        "size=1 subdivisions=0",
    ] {
        let mut place = Place::new(changes);
        for _ in 0..3 {
            let [x, z] = START.map(|c| c + random.below(1 << 16) as f64);
            let top = place.top(x, z);
            let mut physics = Physics::new(top);
            for i in 0..12 {
                let by = DVec3::new((i % 4) as f64, 2.0 + 4.0 * i as f64, (i / 4) as f64);
                // Some come down as fast as they are ever likely to.
                let speed = Vec3::Y * if i % 3 == 0 { -60.0 } else { 0.0 };
                physics.throw(nth(i), top + by, speed);
            }
            wait(&mut physics, &mut place.ground(true), 15);
            let before = places(&physics);
            wait(&mut physics, &mut place.ground(true), 1);
            for (i, now) in places(&physics).into_iter().enumerate() {
                // Deep in it is through it. Cells are up to a metre.
                let floor = place.floor(now + DVec3::Y * 1.5);
                ensure!(now.y > floor - 1.5, "{changes}: at {now}, under {floor}");
                things += 1;
                // Balls and barrels may still roll, and crates slide on steep ground.
                let near = |x: f64, z: f64| place.floor(now + DVec3::new(x, 1.5, z));
                let slope = [
                    near(1.0, 0.0) - near(-1.0, 0.0),
                    near(0.0, 1.0) - near(0.0, -1.0),
                ];
                if i % 3 == 0 && slope.iter().all(|s| s.abs() < 0.4) {
                    crates += 1;
                    resting += ((now - before[i]).length() < 0.05) as usize;
                }
            }
            most = most.max(physics.counts().1);
        }
    }
    ensure!(
        crates > 20 && resting * 10 >= crates * 9,
        "only {resting} of {crates} crates on gentle ground lie still"
    );
    Ok(format!(
        "{things} things, {resting} of {crates} crates on gentle ground lie still, at most {most} chunks at once"
    ))
}

pub fn far() -> Outcome {
    // One who walks a kilometre goes past where the origin moves.
    let mut floor = Floor::default();
    let start = DVec3::new(2_000_003.0, 0.0, 1_000_005.0);
    let mut physics = Physics::new(start);
    physics.throw(CRATE, start + DVec3::new(-3.0, 0.4, 0.0), Vec3::ZERO);
    physics.stand(&mut floor, Some(start));
    let (mut before, mut most) = (start, 0);
    let mut steps = 0;
    while before.x - start.x < 1000.0 {
        steps += 1;
        ensure!(steps < 4000, "only at {before}");
        physics.step(&mut floor, Vec3::X * 22.5);
        let feet = physics.feet().ok_or("nobody there")?;
        let went = feet.x - before.x;
        ensure!(
            steps < 60 || (went - 0.375).abs() < 0.07,
            "{went} m in step {steps}"
        );
        ensure!(
            feet.y.abs() < 0.05 && (feet.z - start.z).abs() < 0.05,
            "{feet}"
        );
        before = feet;
        most = most.max(physics.counts().1);
    }
    let crate_at = places(&physics)[0] - start;
    ensure!(
        (crate_at - DVec3::new(-3.0, 0.4, 0.0)).length() < 0.05,
        "the crate is at {crate_at}"
    );
    ensure!(
        most < 60 && floor.loaded > 200,
        "{most} chunks at once, {} in all",
        floor.loaded
    );
    Ok(format!(
        "1 km in {steps} steps, at most {most} of {} chunks at once",
        floor.loaded
    ))
}

pub fn pushing() -> Outcome {
    let mut physics = Physics::new(DVec3::ZERO);
    let mut floor = Floor {
        fixed: vec![(DVec3::new(9.0, 2.0, 2.0), Shape::Post(2.0, 0.3))],
        ..Floor::default()
    };
    let walk = |physics: &mut Physics, floor: &mut Floor, wish: Vec3, steps: usize| {
        (0..steps).for_each(|_| physics.step(floor, wish));
        physics.feet().unwrap()
    };
    // A crate in the way moves on.
    physics.stand(&mut floor, Some(DVec3::new(2.0, 0.0, 5.0)));
    physics.throw(CRATE, DVec3::new(4.0, 0.4, 5.0), Vec3::ZERO);
    walk(&mut physics, &mut floor, Vec3::X * 4.5, 120);
    let pushed = places(&physics)[0].x - 4.0;
    ensure!(pushed > 1.0, "the crate moved {pushed} m");
    // A trunk does not.
    physics.clear();
    physics.stand(&mut floor, Some(DVec3::new(5.0, 0.0, 2.0)));
    let feet = walk(&mut physics, &mut floor, Vec3::X * 4.5, 180);
    ensure!((8.2..8.6).contains(&feet.x), "at {feet}, with a trunk at 9");
    // And one can stand on a crate.
    physics.throw(CRATE, DVec3::new(2.0, 0.4, 9.0), Vec3::ZERO);
    physics.stand(&mut floor, Some(DVec3::new(2.0, 0.8, 9.0)));
    let feet = walk(&mut physics, &mut floor, Vec3::ZERO, 60);
    ensure!((feet.y - 0.8).abs() < 0.05 && physics.stands(), "{feet}");
    Ok(format!("a crate is pushed {pushed:.1} m, a trunk is not"))
}

pub fn trunks() -> Outcome {
    let mut place = Place::new("size=1");
    let (mut posts, mut hulls, mut widest) = (0, 0, 0.0f32);
    let at = place.top(2_193_000.0, 2_152_000.0);
    let mut ground = place.ground(true);
    let size = ground.size();
    let middle = (at / size).floor().as_ivec3();
    for x in -6..6 {
        for z in -6..6 {
            for y in -4..4 {
                let chunk = [middle.x + x, middle.y + y, middle.z + z];
                for (_, shape) in ground.load(chunk).into_iter().flat_map(|s| s.fixed) {
                    match shape {
                        Shape::Post(half, radius) => {
                            ensure!(half > radius && radius > 0.02, "{half} by {radius}");
                            widest = widest.max(radius);
                            posts += 1;
                        }
                        _ => hulls += 1,
                    }
                }
            }
        }
    }
    ensure!(
        posts > 10 && widest < 2.0,
        "{posts} trunks, up to {widest} m"
    );
    let none = |s: Solid| s.fixed.is_empty();
    let chunk = middle.to_array();
    ensure!(place.ground(false).load(chunk).is_none_or(none));
    Ok(format!(
        "{posts} trunks up to {:.1} m thick and {hulls} rocks",
        widest * 2.0
    ))
}

pub fn files() -> Outcome {
    // A world from a file, 64 m wide.
    let mut stored = stored(crate::scene::Scene::Terrain);
    let mut ground = crate::solid::File {
        stored: &mut stored,
        size: 64.0,
    };
    let mut physics = Physics::new(DVec3::splat(32.0));
    for i in 0..16 {
        let place = DVec3::new(
            20.0 + 6.0 * (i % 4) as f64,
            62.0,
            20.0 + 6.0 * (i / 4) as f64,
        );
        physics.throw(nth(i), place, Vec3::ZERO);
    }
    wait(&mut physics, &mut ground, 10);
    let low = places(&physics).iter().fold(64.0, |l: f64, p| l.min(p.y));
    ensure!(low > 0.0, "one fell through, to {low}");
    // Beyond its edge there is nothing, and what falls there is forgotten.
    physics.throw(CRATE, DVec3::new(70.0, 20.0, 32.0), Vec3::ZERO);
    wait(&mut physics, &mut ground, 6);
    equal!(physics.counts().0, 16);
    Ok(format!("16 things landed, the lowest at {low:.0} m"))
}

pub fn walking() -> Outcome {
    let mut random = Random(5);
    let mut far = 0.0f64;
    let level = DVec3::new(1.0, 0.0, 1.0);
    for changes in ["", "size=1", "y=1"] {
        let mut place = Place::new(changes);
        for _ in 0..8 {
            let [x, z] = START.map(|c| c + random.below(1 << 16) as f64);
            let start = place.top(x, z);
            let mut physics = Physics::new(start);
            physics.stand(&mut place.ground(false), Some(start));
            let mut feet = physics.feet().ok_or("nobody there")?;
            // On a circle, without functions that machines round differently.
            let t = random.below(200) as f32 / 100.0 - 1.0;
            let turn = Vec3::new(1.0 - t * t, 0.0, 2.0 * t) / (1.0 + t * t);
            let turn = if random.below(2) == 0 { turn } else { -turn };
            let (start, mut steady) = (feet, 0);
            for step in 0..300 {
                let up = (step % 90 == 0) as i32 as f32;
                physics.step(&mut place.ground(false), turn * 4.5 + Vec3::Y * up);
                let now = physics.feet().unwrap();
                // Feet are round and the surface is smooth, so a little is as it should be.
                let floor = place.floor(now + DVec3::Y * 0.5);
                ensure!(now.y > floor - 0.8, "{changes}: {now} is under {floor}");
                let gone = ((now - feet) * level).length();
                // Falls and slides down cliffs are faster.
                steady = if physics.stands() { steady + 1 } else { 0 };
                ensure!(steady < 20 || gone < 0.085, "{gone} m in a step");
                feet = now;
            }
            far = far.max(((feet - start) * level).length());
        }
    }
    // Five seconds.
    ensure!((22.0..22.7).contains(&far), "{far} m");

    // Straight at cliffs.
    let mut place = Place::new("mountains=2.5 red-rock=3");
    let (mut cliffs, mut tries) = (0, 0);
    while cliffs < 10 {
        tries += 1;
        ensure!(tries < 400_000, "only {cliffs} cliffs");
        let [x, z] = START.map(|c| c + random.below(1 << 18) as f64);
        let at = |ahead: f64| place.top(x, z - ahead).y;
        // Level ground, and then a wall higher than a jump.
        let level = (at(0.0) - at(1.0)).abs() < 0.3;
        if !level || (3..12).all(|i| at(i as f64 * 0.5) - at(i as f64 * 0.5 - 0.5) < 2.0) {
            continue;
        }
        let start = place.top(x, z);
        let mut physics = Physics::new(start);
        physics.stand(&mut place.ground(false), Some(start));
        let mut way = vec![start];
        for step in 0..600 {
            physics.step(&mut place.ground(false), Vec3::Z * -4.5);
            let feet = physics.feet().unwrap();
            way.push(feet);
            // One may slide along it, but in half a second not get up more than a slope.
            let by = feet - way[step.max(30) - 30];
            let most = 1.6 * (by * DVec3::new(1.0, 0.0, 1.0)).length() + 0.7;
            ensure!(by.y < most, "up a cliff at {x}, {z}: {by}");
        }
        cliffs += 1;
    }

    // A jump comes down again, and a fall ends on the ground.
    let mut floor = Floor::default();
    let mut physics = Physics::new(DVec3::ZERO);
    physics.stand(&mut floor, Some(DVec3::new(3.0, 0.0, 3.0)));
    wait(&mut physics, &mut floor, 1);
    let (mut top, mut last) = (0.0f64, 0.0);
    for step in 0..120 {
        physics.step(&mut floor, Vec3::Y * (step == 0) as i32 as f32);
        last = physics.feet().unwrap().y;
        top = top.max(last);
    }
    ensure!(
        (1.0..1.4).contains(&top) && last.abs() < 0.03,
        "{top}, then {last}"
    );
    Ok(format!(
        "{far:.1} m in five seconds, {cliffs} cliffs stop them, a jump is {top:.2} m high, eyes at {EYE} m"
    ))
}
