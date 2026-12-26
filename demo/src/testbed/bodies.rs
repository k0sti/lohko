//! Checks of what falls, rolls and walks.

use glam::{DVec3, Vec3};
use lohko_physics::{EYE, Ground, MOST, Physics, Piece, Solid};

use super::{Outcome, Random, ground, world::stored};
use crate::{
    landscape::START,
    plants::models::Forms,
    scene::{LEAVES, PLANKS, WOOD, density},
    solid::Huge,
    terrain::SEA_METRES,
    things::{KINDS, Thing, Things},
    world::World,
};

/// A level floor at height 0, perhaps with a wall across it.
#[derive(Default)]
struct Floor {
    wall: Option<f32>,
    loaded: usize,
}

impl Ground for Floor {
    fn size(&self) -> f64 {
        8.0
    }

    fn load(&mut self, chunk: [i32; 3]) -> Option<Solid> {
        self.loaded += 1;
        let [a, b, c, d] =
            [[0.0, 0.0], [0.0, 8.0], [8.0, 8.0], [8.0, 0.0]].map(|[x, z]| [x, 0.0, z]);
        let mut triangles = Vec::new();
        if chunk[1] == 0 {
            triangles.extend([[a, b, c], [a, c, d]]);
            // Seen from where x is less.
            let x = self.wall.map(|x| x - chunk[0] as f32 * 8.0);
            if let Some(x) = x.filter(|x| (0.0..8.0).contains(x)) {
                let [a, b, c, d] =
                    [[0.0, 0.0], [0.0, 8.0], [4.0, 8.0], [4.0, 0.0]].map(|[y, z]| [x, y, z]);
                triangles.extend([[a, b, c], [a, c, d]]);
            }
        }
        Some(Solid { triangles })
    }
}

/// The huge world, for as long as it is needed.
struct Place {
    world: World,
}

impl Place {
    /// Bare ground, or with trees.
    fn new(changes: &str, grown: bool) -> Self {
        let forms = Forms::default();
        Self {
            world: World::grown(&ground::world(changes), grown.then_some(&forms)),
        }
    }

    fn ground(&mut self) -> Huge<'_> {
        Huge {
            land: &mut self.world.land,
            hard_water: false,
        }
    }

    /// Height of the ground under a place, be there water or not.
    fn floor(&self, place: DVec3) -> f64 {
        let DVec3 { x, y, z } = place;
        self.world.land.terrain.floor(x, y, z)
    }

    /// On the ground or the water.
    fn top(&self, x: f64, z: f64) -> DVec3 {
        DVec3::new(x, self.floor(DVec3::new(x, 1e7, z)).max(SEA_METRES), z)
    }
}

/// Kinds of [`Things`], half as high as this.
const CRATE: usize = 0;
const HALF: f64 = 0.375;
const BALL: usize = 1;
const RADIUS: f64 = 0.34;

/// Things to throw, by their numbers.
#[derive(Default)]
struct Hand(Things);

impl Hand {
    fn throw(&self, physics: &mut Physics, n: usize, place: DVec3, speed: Vec3) {
        let (kind, shape) = self.0.nth(n);
        physics.throw(kind, shape, place, speed);
    }
}

fn wait(physics: &mut Physics, ground: &mut dyn Ground, seconds: u32) {
    for _ in 0..seconds * lohko_physics::RATE {
        physics.step(ground, Vec3::ZERO);
    }
}

fn places(physics: &Physics) -> Vec<DVec3> {
    physics.loose().map(|t| t.position).collect()
}

/// It must be the same natively and in a browser, so the result is written here. A new
/// version of the simulation may change it.
const SAME: u64 = 0x8573_c13f_70f3_ff77;

pub fn same() -> Outcome {
    let hand = Hand::default();
    let run = || {
        let mut floor = Floor::default();
        let mut physics = Physics::new(DVec3::ZERO);
        for i in 0..40 {
            let by = |k: usize| ((i * k % 11) as f64 - 5.0) * 0.16;
            let speed = Vec3::new((i % 5) as f32 - 2.0, 0.0, (i % 3) as f32);
            hand.throw(
                &mut physics,
                i,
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
    let hand = Hand::default();
    let mut floor = Floor::default();
    let mut physics = Physics::new(DVec3::ZERO);
    for i in 0..8 {
        hand.throw(
            &mut physics,
            CRATE,
            DVec3::new(3.0, HALF * (1 + 2 * i) as f64, 3.0),
            Vec3::ZERO,
        );
    }
    wait(&mut physics, &mut floor, 10);
    for (i, p) in places(&physics).into_iter().enumerate() {
        let off = p - DVec3::new(3.0, HALF * (1 + 2 * i) as f64, 3.0);
        ensure!(off.length() < 0.05, "crate {i} is off by {off}");
    }
    // Balls roll over the edges of chunks as if there were none.
    physics.clear();
    hand.throw(
        &mut physics,
        BALL,
        DVec3::new(1.0, RADIUS, 1.0),
        Vec3::new(8.0, 0.0, 5.0),
    );
    let mut hop = 0.0f64;
    for _ in 0..240 {
        physics.step(&mut floor, Vec3::ZERO);
        hop = hop.max(places(&physics)[0].y - RADIUS);
    }
    let gone = places(&physics)[0].x - 1.0;
    ensure!(gone > 8.0 && hop < 0.02, "{gone} m, with hops of {hop} m");
    // The oldest go when there are too many.
    for i in 0..MOST + 10 {
        hand.throw(
            &mut physics,
            CRATE,
            DVec3::new(i as f64, 1.0, 9.0),
            Vec3::ZERO,
        );
    }
    equal!(physics.counts().0, MOST);
    Ok(format!(
        "8 crates stand after ten seconds, a ball rolls {gone:.1} m"
    ))
}

pub fn falling() -> Outcome {
    let hand = Hand::default();
    let mut random = Random(11);
    let (mut things, mut crates, mut resting, mut most) = (0, 0, 0, 0);
    for changes in [
        "",
        "size=1",
        "y=1",
        "mountains=2.5 red-rock=3",
        "size=1 subdivisions=0",
    ] {
        let mut place = Place::new(changes, true);
        for _ in 0..3 {
            let [x, z] = START.map(|c| c + random.below(1 << 16) as f64);
            let top = place.top(x, z);
            let mut physics = Physics::new(top);
            for i in 0..12 {
                let by = DVec3::new((i % 4) as f64, 2.0 + 4.0 * i as f64, (i / 4) as f64);
                // Some come down as fast as they are ever likely to.
                let speed = Vec3::Y * if i % 3 == 0 { -60.0 } else { 0.0 };
                hand.throw(&mut physics, i, top + by, speed);
            }
            wait(&mut physics, &mut place.ground(), 15);
            let before = places(&physics);
            wait(&mut physics, &mut place.ground(), 1);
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
                // In a deep sea they are still on their way.
                let lands = now.y < floor + 3.0;
                if i % 3 == 0 && lands && slope.iter().all(|s| s.abs() < 0.4) {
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
    let hand = Hand::default();
    // One who walks a kilometre goes past where the origin moves.
    let mut floor = Floor::default();
    let start = DVec3::new(2_000_003.0, 0.0, 1_000_005.0);
    let mut physics = Physics::new(start);
    hand.throw(
        &mut physics,
        CRATE,
        start + DVec3::new(-3.0, HALF, 0.0),
        Vec3::ZERO,
    );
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
        (crate_at - DVec3::new(-3.0, HALF, 0.0)).length() < 0.05,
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
    let hand = Hand::default();
    let mut physics = Physics::new(DVec3::ZERO);
    let mut floor = Floor {
        wall: Some(9.0),
        ..Floor::default()
    };
    let walk = |physics: &mut Physics, floor: &mut Floor, wish: Vec3, steps: usize| {
        (0..steps).for_each(|_| physics.step(floor, wish));
        physics.feet().unwrap()
    };
    // A crate in the way moves on.
    physics.stand(&mut floor, Some(DVec3::new(2.0, 0.0, 5.0)));
    hand.throw(&mut physics, CRATE, DVec3::new(4.0, HALF, 5.0), Vec3::ZERO);
    walk(&mut physics, &mut floor, Vec3::X * 4.5, 120);
    let pushed = places(&physics)[0].x - 4.0;
    ensure!(pushed > 1.0, "the crate moved {pushed} m");
    // A wall does not.
    physics.clear();
    physics.stand(&mut floor, Some(DVec3::new(5.0, 0.0, 2.0)));
    let feet = walk(&mut physics, &mut floor, Vec3::X * 4.5, 180);
    ensure!((8.5..8.8).contains(&feet.x), "at {feet}, with a wall at 9");
    // And one can stand on a crate.
    hand.throw(&mut physics, CRATE, DVec3::new(2.0, HALF, 9.0), Vec3::ZERO);
    physics.stand(&mut floor, Some(DVec3::new(2.0, 2.0 * HALF, 9.0)));
    let feet = walk(&mut physics, &mut floor, Vec3::ZERO, 60);
    ensure!(
        (feet.y - 2.0 * HALF).abs() < 0.05 && physics.stands(),
        "{feet}"
    );
    Ok(format!("a crate is pushed {pushed:.1} m, a wall is not"))
}

/// Walk east over the same ground with and without trees: only trunks stop one.
pub fn trunks() -> Outcome {
    let start = [2_193_000.0, 2_152_000.0];
    let (mut stopped, mut free) = (0, 0);
    let mut places = [Place::new("size=1", true), Place::new("size=1", false)];
    for i in 0..12 {
        let [x, z] = [start[0], start[1] + 3.0 * i as f64];
        let [x, z] = places[0].world.land.clearing([x, z]);
        let mut went = [0.0; 2];
        for (place, went) in places.iter_mut().zip(&mut went) {
            let from = place.top(x, z);
            let mut physics = Physics::new(from);
            physics.stand(&mut place.ground(), Some(from));
            for _ in 0..600 {
                physics.step(&mut place.ground(), Vec3::X * 4.5);
            }
            let feet = physics.feet().ok_or("nobody there")?;
            let floor = place.floor(feet + DVec3::Y * 0.5);
            ensure!(feet.y > floor - 0.8, "{feet} is under {floor}");
            *went = feet.x - from.x;
        }
        ensure!(went[1] > 40.0, "{went:?} m on bare ground");
        if went[0] < went[1] - 3.0 {
            stopped += 1;
        } else {
            free += 1;
        }
    }
    ensure!(stopped > 2, "{stopped} stopped, {free} not");
    Ok(format!(
        "of 12 who walk through a jungle, trees stop or slow {stopped}"
    ))
}

pub fn files() -> Outcome {
    let hand = Hand::default();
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
        hand.throw(&mut physics, i, place, Vec3::ZERO);
    }
    wait(&mut physics, &mut ground, 10);
    let low = places(&physics).iter().fold(64.0, |l: f64, p| l.min(p.y));
    ensure!(low > 0.0, "one fell through, to {low}");
    // Beyond its edge there is nothing, and what falls there is forgotten.
    hand.throw(
        &mut physics,
        CRATE,
        DVec3::new(70.0, 20.0, 32.0),
        Vec3::ZERO,
    );
    wait(&mut physics, &mut ground, 6);
    equal!(physics.counts().0, 16);
    Ok(format!("16 things landed, the lowest at {low:.0} m"))
}

pub fn walking() -> Outcome {
    let mut random = Random(5);
    let mut far = 0.0f64;
    let level = DVec3::new(1.0, 0.0, 1.0);
    for changes in ["", "size=1", "y=1"] {
        let mut place = Place::new(changes, false);
        for _ in 0..8 {
            let [x, z] = START.map(|c| c + random.below(1 << 16) as f64);
            let start = place.top(x, z);
            let mut physics = Physics::new(start);
            physics.stand(&mut place.ground(), Some(start));
            let mut feet = physics.feet().ok_or("nobody there")?;
            // On a circle, without functions that machines round differently.
            let t = random.below(200) as f32 / 100.0 - 1.0;
            let turn = Vec3::new(1.0 - t * t, 0.0, 2.0 * t) / (1.0 + t * t);
            let turn = if random.below(2) == 0 { turn } else { -turn };
            let (start, mut steady) = (feet, 0);
            for step in 0..300 {
                let up = (step % 90 == 0) as i32 as f32;
                physics.step(&mut place.ground(), turn * 4.5 + Vec3::Y * up);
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
    let mut place = Place::new("mountains=2.5 red-rock=3", false);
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
        physics.stand(&mut place.ground(), Some(start));
        let mut way = vec![start];
        for step in 0..600 {
            physics.step(&mut place.ground(), Vec3::Z * -4.5);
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

/// What things are to physics follows from their cells.
pub fn cells() -> Outcome {
    let mut told = Vec::new();
    for kind in 0..KINDS {
        let thing = Thing::new(kind);
        let (pieces, weight) = (thing.pieces(), thing.weight());
        let whole = match (&pieces[..], kind % 3) {
            ([Piece::Box(low, high)], 0) => {
                let sides = [0, 1, 2].map(|a| high[a] - low[a]);
                sides.iter().product::<f32>() * density(PLANKS)
            }
            ([Piece::Ball(radius)], 1) => {
                let right = [RADIUS, 0.27][kind / 3] as f32;
                ensure!((radius - right).abs() < 0.01, "{radius} m, not {right}");
                weight.mass
            }
            ([Piece::Hull(points)], 2) => {
                ensure!(points.len() < 100, "{} points", points.len());
                weight.mass
            }
            _ => return Err(format!("kind {kind} has {} pieces", pieces.len())),
        };
        ensure!(
            (weight.mass / whole - 1.0).abs() < 0.01,
            "kind {kind} weighs {} kg, not {whole}",
            weight.mass
        );
        let off = Vec3::from_array(weight.centre).length();
        ensure!(off < 0.01, "kind {kind} is heavier on one side by {off} m");
        told.push(weight.mass as u32);
    }
    // A ball's volume and turning are known.
    let ball = Thing::made(|p| 0.4 - p.length(), |_| WOOD).weight();
    let volume = ball.mass / density(WOOD);
    ensure!(
        (volume / 0.26808 - 1.0).abs() < 0.03,
        "a ball of {volume} m³"
    );
    let turning = ball.inertia[1][1] / (0.4 * ball.mass * 0.16);
    ensure!(
        (turning - 1.0).abs() < 0.03,
        "it turns {turning} times as hard"
    );

    // Hollows stay: a table is a board and four legs, and leaves on it stop nothing.
    let table = Thing::made(
        |p| {
            let board = 0.0625 - (p.y - 0.1875).abs();
            let legs = (0.125 - p.y).min(0.0625 - (p.x.abs() - 0.375).abs());
            let legs = legs.min(0.0625 - (p.z.abs() - 0.375).abs());
            let leaves = (p.y - 0.25).min(0.375 - p.y);
            let wide = 0.4375 - p.x.abs().max(p.z.abs());
            board.max(legs).max(leaves).min(wide)
        },
        |p| if p.y > 0.25 { LEAVES } else { WOOD },
    );
    let pieces = table.pieces();
    let volume = |p: &Piece| match p {
        Piece::Box(low, high) => (0..3).map(|a| high[a] - low[a]).product::<f32>(),
        _ => f32::MAX,
    };
    let volume: f32 = pieces.iter().map(volume).sum();
    let right = 0.875 * 0.875 * 0.125 + 4.0 * 0.125 * 0.125 * 0.625;
    ensure!(
        pieces.len() < 10 && (volume - right).abs() < 1e-4,
        "{} pieces of {volume} m³, not {right}",
        pieces.len()
    );
    let top = pieces.iter().map(|p| match p {
        Piece::Box(_, high) => high[1],
        _ => f32::MAX,
    });
    equal!(top.fold(f32::MIN, f32::max), 0.25);
    // One can lie under it.
    let (mut floor, mut physics) = (Floor::default(), Physics::new(DVec3::ZERO));
    let shape = std::rc::Rc::new(table.shape().ok_or("no shape")?);
    physics.throw(0, &shape, DVec3::new(3.0, 0.5, 3.0), Vec3::ZERO);
    wait(&mut physics, &mut floor, 2);
    let y = places(&physics)[0].y;
    ensure!((y - 0.5).abs() < 0.02, "the table is at {y}");
    Ok(format!("{told:?} kg; a table has {} pieces", pieces.len()))
}

/// Whatever is thrown on level ground comes to rest.
pub fn resting() -> Outcome {
    let hand = Hand::default();
    let mut random = Random(17);
    let (mut most, mut thrown) = (0, 0);
    for n in 0..KINDS {
        for _ in 0..40 {
            let mut some = |most: u32| random.below(most) as f64 / 100.0;
            let place = DVec3::new(some(800), 0.5 + some(300), some(800));
            let speed = DVec3::new(some(400), 0.0, some(400)).as_vec3() * (thrown % 3) as f32;
            let (mut floor, mut physics) = (Floor::default(), Physics::new(DVec3::ZERO));
            hand.throw(&mut physics, n, place, speed);
            let mut before = place;
            let mut seconds = 0;
            loop {
                wait(&mut physics, &mut floor, 1);
                seconds += 1;
                let now = places(&physics)[0];
                if (now - before).length() < 0.001 {
                    break;
                }
                ensure!(
                    seconds < 60,
                    "kind {n} still goes {} m a second, thrown from {place} at {speed}",
                    (now - before).length()
                );
                before = now;
            }
            most = most.max(seconds);
            thrown += 1;
        }
    }
    Ok(format!("{thrown} throws, the longest took {most} s"))
}

/// A sea with a floor `deep` metres under its surface at height 0.
struct Sea {
    floor: Floor,
    deep: f64,
}

impl Ground for Sea {
    fn size(&self) -> f64 {
        8.0
    }

    fn load(&mut self, chunk: [i32; 3]) -> Option<Solid> {
        self.floor
            .load([chunk[0], chunk[1] + (self.deep / 8.0) as i32, chunk[2]])
    }

    fn liquid(&mut self, place: DVec3) -> Option<f64> {
        (place.y < 0.0).then_some(0.0)
    }
}

pub fn water() -> Outcome {
    let hand = Hand::default();
    let mut sea = Sea {
        floor: Floor::default(),
        deep: 16.0,
    };
    // All sink, not much faster than one runs, and come to rest on the floor.
    let mut physics = Physics::new(DVec3::ZERO);
    for i in 0..KINDS {
        let place = DVec3::new(2.0 * i as f64, 3.0, 3.0);
        hand.throw(&mut physics, i, place, Vec3::ZERO);
    }
    wait(&mut physics, &mut sea, 3);
    let before = places(&physics);
    wait(&mut physics, &mut sea, 1);
    for (a, b) in before.iter().zip(places(&physics)) {
        let fell = a.y - b.y;
        ensure!((2.2..2.7).contains(&fell), "{fell} m in a second");
    }
    for _ in 0..12 {
        wait(&mut physics, &mut sea, 1);
    }
    let before = places(&physics);
    wait(&mut physics, &mut sea, 1);
    for (a, b) in before.iter().zip(places(&physics)) {
        ensure!((-15.8..-15.5).contains(&b.y), "one is at {b}");
        ensure!((*a - b).length() < 0.05, "one still moves at {b}");
    }
    // Who jumps in swims, with the head out.
    let mut physics = Physics::new(DVec3::ZERO);
    physics.stand(&mut sea, Some(DVec3::new(3.0, 2.0, 3.0)));
    wait(&mut physics, &mut sea, 5);
    let from = physics.feet().ok_or("nobody there")?;
    ensure!((-1.3..-0.9).contains(&from.y), "swims at {from}");
    for _ in 0..120 {
        physics.step(&mut sea, Vec3::X * 4.5);
    }
    let swam = physics.feet().ok_or("nobody there")? - from;
    ensure!((3.5..4.6).contains(&swam.x), "swam {swam} in two seconds");

    // The same in the huge world, off a coast.
    let mut place = Place::new("", false);
    let mut random = Random(3);
    let (mut sunk, mut waded) = (0, 0);
    for _ in 0..200_000 {
        if sunk >= 8 {
            break;
        }
        let [x, z] = START.map(|c| c + random.below(1 << 19) as f64);
        let top = place.top(x, z);
        let deep = top.y - place.floor(top);
        if !(3.0..30.0).contains(&deep) || place.world.land.water(top - DVec3::Y).is_none() {
            continue;
        }
        sunk += 1;
        let mut physics = Physics::new(top);
        hand.throw(&mut physics, sunk, top + DVec3::Y * 2.0, Vec3::ZERO);
        physics.stand(&mut place.ground(), Some(top + DVec3::X * 4.0));
        wait(&mut physics, &mut place.ground(), 18);
        let at = places(&physics)[0];
        // Hard water carries it.
        let mut hard = place.ground();
        hard.hard_water = true;
        let mut carried = Physics::new(top);
        hand.throw(&mut carried, sunk, top + DVec3::Y * 2.0, Vec3::ZERO);
        wait(&mut carried, &mut hard, 3);
        let high = places(&carried)[0].y - SEA_METRES;
        ensure!((0.0..1.0).contains(&high), "{high} m over hard water");
        let floor = place.floor(at);
        ensure!(
            (at.y - floor).abs() < 1.5,
            "at {at} over a floor of {floor}, {deep} m deep"
        );
        let feet = physics.feet().ok_or("nobody there")?;
        let under = SEA_METRES - feet.y;
        ensure!(under < 1.3, "the swimmer is {under} m under");
        waded += physics.stands() as usize;
    }
    equal!(sunk, 8);
    Ok(format!(
        "things sink 2.5 m a second to the sea floor, and {} of 8 swim over it",
        sunk - waded
    ))
}
