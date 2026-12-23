//! Checks of the ways to see the huge scene: a cube of it, and walking.

use std::collections::HashMap;

use atom_render::{
    mesh::Mesh,
    stream::{Within, lod_size},
};
use glam::{DVec3, Vec3};

use super::{Outcome, Random, ground};
use crate::{
    landscape::{START, Terrain},
    terrain::WORLD_METRES,
    walk::{self, EYE, Walker},
    world::{Key, Sink, World},
};

/// Of each chunk: a checksum, and for each axis the area of its surface seen from that
/// side less that from the other, and the volume in it. Its corner is the origin.
#[derive(Default)]
struct Cut(HashMap<Key, (u64, DVec3, DVec3)>);

impl Sink for Cut {
    fn insert(&mut self, key: Key, mesh: &Mesh) {
        let (mut areas, mut volumes) = (DVec3::ZERO, DVec3::ZERO);
        for corners in mesh.surface().iter().flat_map(|p| p.triangles()) {
            let [a, b, c] = corners.map(|p| Vec3::from(p).as_dvec3());
            let area = (b - a).cross(c - a) / 2.0;
            areas += area;
            volumes += area * (a + b + c) / 3.0;
        }
        self.0.insert(key, (mesh.checksum(), areas, volumes));
    }

    fn remove(&mut self, key: Key) {
        self.0.remove(&key);
    }
}

/// The share of ground in the cube shown, if its surface is closed.
fn filled(world: &World, cut: &Cut) -> Result<f64, String> {
    let (low, side) = world.shown();
    let (mut areas, mut volumes) = (DVec3::ZERO, DVec3::ZERO);
    for key in &world.stream.drawn {
        if let Some((_, area, volume)) = cut.0.get(key) {
            let size = lod_size(WORLD_METRES, key.0);
            let corner = DVec3::from_array(key.1.map(f64::from)) * size - low;
            let scale = size / side;
            areas += *area * scale.powi(2);
            volumes += *volume * scale.powi(3) + *area * scale.powi(2) * corner / side;
        }
    }
    // Everything has an other side, and the volume is the same whichever way it is seen.
    ensure!(areas.abs().max_element() < 1e-3, "open: {areas}");
    let share = volumes.element_sum() / 3.0;
    ensure!(
        (volumes - share).abs().max_element() < 1e-3,
        "open: {volumes}"
    );
    Ok(share)
}

fn middle(world: &World, x: f64, z: f64) -> DVec3 {
    DVec3::new(
        x,
        walk::ground(&world.land.terrain, DVec3::new(x, 1e7, z)),
        z,
    )
}

pub fn cubes() -> Outcome {
    let mut said = Vec::new();
    for (changes, levels) in [
        ("size=1", 5),
        ("size=1", 8),
        ("size=1 subdivisions=0", 6),
        ("size=1 y=1", 8),
        ("", 14),
        ("", 22),
    ] {
        let (mut world, mut cut) = (World::new(&ground::world(changes)), Cut::default());
        let at = middle(&world, 2_193_000.0, 2_152_000.0);
        world.crop(Some((at, levels)), &mut cut);
        let (low, side) = world.shown();
        equal!(side, 2f64.powi(levels as i32));
        let inside = (at - low) / side;
        let half = |v: f64| levels == 22 || (0.3..0.7).contains(&v);
        ensure!(inside.to_array().into_iter().all(half), "{inside}");
        // From afar all chunks are of one size, and so are cells.
        world.update(at + DVec3::splat(8.0 * side), 96.0, f64::INFINITY, &mut cut);

        // Its chunks fill it exactly.
        let region = *world.stream.region().ok_or("no region")?;
        let within = |k: &Key| matches!(region.find(*k), Within::Inside(_));
        ensure!(world.stream.drawn.iter().all(within));
        let volume: f64 = world
            .stream
            .drawn
            .iter()
            .map(|k| lod_size(1.0, k.0).powi(3))
            .sum();
        equal!(volume, (side / WORLD_METRES).powi(3));

        // About half of it is ground, with all its sides.
        let share = filled(&world, &cut)?;
        ensure!((0.2..0.8).contains(&share), "{share}");
        said.push(format!("{:.0}%", share * 100.0));
    }
    Ok(format!("ground fills {}", said.join(", ")))
}

pub fn moved() -> Outcome {
    let new = || (World::new(&ground::world("size=1")), Cut::default());
    let ((mut a, mut there), (mut b, mut fresh)) = (new(), new());
    let at = middle(&a, 2_193_000.0, 2_152_000.0);
    let eye = at + DVec3::splat(200.0);
    let mut kept = 0;
    // To the side, to another size, to all of the world and back.
    for (by, levels) in [(0.0, 8), (70.0, 8), (70.0, 7), (0.0, 0), (140.0, 8)] {
        let before = there.0.len();
        let cube = (levels > 0).then_some((at + DVec3::X * by, levels));
        a.crop(cube, &mut there);
        kept = kept.max(if before > 0 && levels == 8 {
            there.0.len()
        } else {
            0
        });
        a.update(eye, 32.0, f64::INFINITY, &mut there);
    }
    b.crop(Some((at + DVec3::X * 140.0, 8)), &mut fresh);
    b.update(eye, 32.0, f64::INFINITY, &mut fresh);
    equal!(a.stream.drawn, b.stream.drawn);
    let of = |cut: &Cut, key| cut.0.get(key).map(|c| c.0);
    ensure!(
        b.stream
            .drawn
            .iter()
            .all(|k| of(&there, k) == of(&fresh, k))
    );
    ensure!(kept > 0, "nothing was kept");
    Ok(format!(
        "{} chunks alike, {kept} of them kept on a move",
        b.stream.drawn.len()
    ))
}

pub fn walking() -> Outcome {
    let mut random = Random(5);
    let mut far = 0.0f64;
    for changes in ["", "size=1", "y=1"] {
        let terrain = Terrain::new(&ground::world(changes));
        for _ in 0..12 {
            let [x, z] = START.map(|c| c + random.below(1 << 16) as f64);
            let mut eyes = DVec3::new(x, 0.0, z);
            eyes.y = walk::ground(&terrain, DVec3::new(x, 1e7, z)) + EYE;
            let (mut walker, start) = (Walker::default(), eyes);
            let yaw = random.below(628) as f32 / 100.0;
            for step in 0..300 {
                let before = eyes;
                let up = (step % 90 == 0) as i32 as f32;
                eyes = walker.go(&terrain, eyes, yaw, Vec3::new(0.0, up, 1.0), 1.0 / 60.0);
                let feet = eyes - DVec3::Y * EYE;
                ensure!(
                    feet.y >= walk::ground(&terrain, feet) - 1e-6,
                    "in the ground"
                );
                let gone = (eyes - before) * DVec3::new(1.0, 0.0, 1.0);
                ensure!(gone.length() < 0.08, "{} m in a step", gone.length());
                ensure!(eyes.y - before.y < 0.25, "up {} m", eyes.y - before.y);
            }
            let gone = ((eyes - start) * DVec3::new(1.0, 0.0, 1.0)).length();
            far = far.max(gone);
        }
    }
    // Five seconds.
    ensure!((far - 22.5).abs() < 0.1, "{far} m");

    // Straight at cliffs.
    let terrain = Terrain::new(&ground::world("mountains=2.5 red-rock=3"));
    let (mut cliffs, mut tries) = (0, 0);
    while cliffs < 10 {
        tries += 1;
        ensure!(tries < 400_000, "only {cliffs} cliffs");
        let [x, z] = START.map(|c| c + random.below(1 << 18) as f64);
        let at = |ahead: f64| walk::ground(&terrain, DVec3::new(x, 1e7, z - ahead));
        // Level ground, and then a wall higher than a jump.
        let level = (at(0.0) - at(1.0)).abs() < 0.3;
        if !level || (3..12).all(|i| at(i as f64 * 0.5) - at(i as f64 * 0.5 - 0.5) < 2.0) {
            continue;
        }
        let mut eyes = DVec3::new(x, at(0.0) + EYE, z);
        let mut walker = Walker::default();
        for _ in 0..600 {
            eyes = walker.go(&terrain, eyes, 0.0, Vec3::Z, 1.0 / 60.0);
        }
        ensure!(
            z - eyes.z < 6.0,
            "through a cliff at {x}, {z}: {}",
            z - eyes.z
        );
        cliffs += 1;
    }

    // A jump comes down again, and a fall ends on the ground.
    let terrain = Terrain::new(&ground::world("flat"));
    let floor = walk::ground(&terrain, DVec3::new(START[0], 1e7, START[1])) + EYE;
    let (mut walker, mut eyes) = (Walker::default(), DVec3::new(START[0], floor, START[1]));
    let mut heights = Vec::new();
    for step in 0..120 {
        let wish = Vec3::Y * (step == 0) as i32 as f32;
        eyes = walker.go(&terrain, eyes, 0.0, wish, 1.0 / 60.0);
        heights.push(eyes.y - floor);
    }
    let top = heights.iter().fold(0.0, |t: f64, h| t.max(*h));
    ensure!(
        (1.0..1.4).contains(&top) && heights[119] == 0.0,
        "{top}, then {}",
        heights[119]
    );
    eyes.y += 50.0;
    (0..300).for_each(|_| eyes = walker.go(&terrain, eyes, 0.0, Vec3::ZERO, 1.0 / 60.0));
    equal!(eyes.y, floor);
    Ok(format!(
        "22.5 m in five seconds, {cliffs} cliffs stop them, a jump is {top:.2} m high"
    ))
}
