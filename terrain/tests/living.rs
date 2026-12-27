//! Plants of the living rule find their way by light and by what is around them.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use glam::Vec3;
use lohko::{Address, Link, Octree, Symmetry};
use lohko_terrain::{
    grow::{
        Grid, Grows, LEAF, OTHER, Refined,
        living::{Medium, Surroundings},
        local::{Local, Pace},
        recipe::{Kind, Recipe},
        viewer::{Aim, Ask, Picture, Viewer},
    },
    materials::{DIRT, STONE},
};

const DEPTH: u8 = 6;
const SIDE: usize = 1 << DEPTH;
const GROUND: usize = 20;

fn recipe(seed: u32) -> Recipe {
    let mut recipe = Recipe::usual(Kind::Living);
    recipe.seed = seed;
    recipe
}

fn grown(seed: u32, stone: impl Fn([usize; 3]) -> bool) -> Grid {
    let mut tree = Octree::new(Symmetry::None);
    let mut root = Link::EMPTY;
    let solids = [DIRT, STONE].map(|m| tree.solid(m));
    for i in 0..SIDE * SIDE * SIDE {
        let at = [i % SIDE, i / SIDE % SIDE, i / (SIDE * SIDE)];
        let solid = match () {
            _ if stone(at) => solids[1],
            _ if at[1] < GROUND => solids[0],
            _ => continue,
        };
        let address = Address::from_grid(at.map(|v| v as u64), DEPTH).unwrap();
        root = tree.set(root, &address, solid);
    }
    let mut form = recipe(seed).plant_in(Surroundings {
        tree: Arc::new(tree),
        root,
        medium: Medium::of,
        foot: Vec3::new(0.5, GROUND as f32 / SIDE as f32, 0.5),
    });
    assert!(form.run(200), "it never settles");
    form.grid(DEPTH)
}

fn wood(grid: &Grid) -> impl Iterator<Item = [usize; 3]> {
    grid.filled().filter(|(_, m)| *m < LEAF).map(|(at, _)| at)
}

fn count(places: impl Iterator<Item = [usize; 3]>, which: impl Fn([usize; 3]) -> bool) -> usize {
    places.filter(|at| which(*at)).count()
}

#[test]
fn a_seed_always_grows_the_same_and_others_differ() {
    let [a, b, c] = [1, 1, 2].map(|seed| recipe(seed).grow().grid(DEPTH));
    assert!(a == b);
    assert!(a != c);
}

#[test]
fn it_has_roots_in_the_ground_and_a_crown_above() {
    let grid = grown(3, |_| false);
    assert!(count(wood(&grid), |at| at[1] + 4 < GROUND) > 50);
    let leaves = grid.filled().filter(|(_, m)| (LEAF..OTHER).contains(m));
    let low = leaves.map(|(at, _)| at[1]).min().unwrap();
    assert!(low > GROUND, "leaves at {low}");
}

#[test]
fn roots_go_around_rock() {
    // Rock on one side of the foot, all the way down.
    let rock = |[x, y, _]: [usize; 3]| x >= SIDE / 2 + 6 && y < GROUND;
    let beyond = |[x, y, _]: [usize; 3]| x >= SIDE / 2 + 9 && y + 2 < GROUND;
    let free = count(wood(&grown(3, |_| false)), beyond);
    let blocked = count(wood(&grown(3, rock)), beyond);
    assert!(free > 20, "{free} without rock");
    assert_eq!(blocked, 0);
}

#[test]
fn branches_go_around_a_wall() {
    let wall = |[x, _, _]: [usize; 3]| x < SIDE / 2 - 8;
    let beyond = |[x, y, _]: [usize; 3]| x < SIDE / 2 - 11 && y > GROUND;
    assert!(count(wood(&grown(3, |_| false)), beyond) > 20);
    assert_eq!(count(wood(&grown(3, wall)), beyond), 0);
}

fn tiered(seed: u32) -> Recipe {
    let text = format!("living:{seed}");
    let mut recipe = Recipe::parse(&text).unwrap();
    for info in Kind::Living.table() {
        recipe.set(info.key, info.default).unwrap();
    }
    for (key, value) in [
        ("form-depth", 4.0),
        ("years", 8.0),
        ("stride", 0.075),
        ("leaf-size", 0.1),
        ("clumps", 6.0),
    ] {
        recipe.set(key, value).unwrap();
    }
    recipe
}

fn refine(form: &mut dyn Grows) {
    let mut turns = 0;
    while form.refine() != Refined::Done {
        turns += 1;
        assert!(turns < 100_000, "it never gets done");
    }
}

#[test]
fn clumps_grow_the_same_in_any_order_and_go_away_again() {
    let plant = || tiered(7).grow();
    let far = plant().grid(7);
    let mut at_once = plant();
    at_once.want(&|_, _| true);
    refine(&mut *at_once);
    let close = at_once.grid(7);
    assert!(close != far);
    // From one side, then only from the other, then all.
    let mut walked = plant();
    walked.want(&|low, _| low.x > 0.5);
    refine(&mut *walked);
    let half = walked.grid(7);
    assert!(half != far && half != close);
    walked.want(&|low, _| low.x <= 0.5);
    refine(&mut *walked);
    walked.want(&|_, _| true);
    refine(&mut *walked);
    assert!(walked.grid(7) == close);
    walked.want(&|_, _| false);
    refine(&mut *walked);
    assert!(walked.grid(7) == far);
}

#[test]
fn limbs_stay_and_clumps_keep_to_their_room() {
    let mut form = tiered(7).grow();
    let far = form.grid(7);
    form.want(&|_, _| true);
    refine(&mut *form);
    let close = form.grid(7);
    let lost = far
        .filled()
        .filter(|(at, m)| *m < LEAF && close.get(*at).is_none_or(|m| m >= LEAF));
    assert_eq!(lost.count(), 0, "wood of limbs is gone");
    let [a, b] = [&far, &close].map(|g| g.filled().map(|(at, _)| at).collect::<Vec<_>>());
    let near = |at: &[usize; 3]| {
        let around = |v: usize| v.saturating_sub(4)..(v + 5).min(far.side());
        around(at[2])
            .any(|z| around(at[1]).any(|y| around(at[0]).any(|x| far.get([x, y, z]).is_some())))
    };
    let astray = b.iter().filter(|at| !near(at)).count();
    assert!(
        astray * 100 < b.len(),
        "{astray} of {} are far out",
        b.len()
    );
    assert!(b.len() * 3 > a.len(), "{} of {}", b.len(), a.len());
}

#[test]
fn as_an_octree_and_as_voxels_clumps_are_the_same() {
    let mut form = tiered(3).grow();
    form.want(&|low, _| low.z > 0.4);
    refine(&mut *form);
    let grid = form.grid(7);
    let (tree, root) = form.tree(7);
    for i in 0..1usize << 21 {
        let at = [i & 127, i >> 7 & 127, i >> 14];
        let address = Address::from_grid(at.map(|v| v as u64), 7).unwrap();
        let material = tree.material(tree.get(root, &address));
        assert_eq!(material, grid.get(at), "at {at:?}");
    }
}

#[test]
fn walking_closer_grows_only_what_is_near() {
    let mut local = Local::new(tiered(7));
    let count = |local: &Local| -> usize {
        let status = local.status();
        let cells = status.split(" cells hear").next().unwrap();
        cells.rsplit(' ').next().unwrap().parse().unwrap()
    };
    let mut sizes = Vec::new();
    // Far away, beside it, inside of its crown, and far again.
    for eye in [
        Vec3::new(0.5, 0.5, 6.0),
        Vec3::new(0.5, 0.7, 1.05),
        Vec3::new(0.5, 0.7, 0.5),
        Vec3::new(0.5, 0.5, 6.0),
    ] {
        local.aim(eye, 16.0, 7, true);
        // A little in each frame, as when it is drawn.
        while !local.complete() {
            local.work(8.0);
        }
        assert!(local.complete());
        sizes.push(count(&local));
    }
    assert!(sizes[0] < sizes[1] && sizes[1] < sizes[2], "{sizes:?}");
    assert_eq!(sizes[2], sizes[3], "what has grown is kept");
}

fn aim(x: f32, y: f32, z: f32) -> Ask {
    Ask::Aim(Aim {
        eye: Vec3::new(x, y, z),
        detail: 16.0,
        depth: 7,
        smooth: 1.0,
        tint_lod: false,
        outlines: false,
    })
}

#[test]
fn whoever_draws_is_not_held_up() {
    let mut viewer = Viewer::new(tiered(7));
    let mut last: Option<Picture> = None;
    for (x, y, z) in [(0.5, 0.5, 6.0), (0.5, 0.7, 1.05), (0.5, 0.7, 0.5)] {
        viewer.ask(aim(x, y, z));
        let start = Instant::now();
        let mut longest = 0.0f64;
        let picture = loop {
            let frame = Instant::now();
            let picture = viewer.work(8.0);
            longest = longest.max(frame.elapsed().as_secs_f64() * 1e3);
            // One of an earlier aim may still come.
            if let Some(picture) = picture
                && picture.eye == Vec3::new(x, y, z)
            {
                break picture;
            }
            assert!(start.elapsed().as_secs() < 60, "no picture");
            std::thread::sleep(Duration::from_millis(2));
        };
        println!(
            "{x}, {y}, {z}: {:.0} ms, of which the mesh {:.0}, {} triangles, longest wait {longest:.2} ms",
            start.elapsed().as_secs_f64() * 1e3,
            picture.mesh_ms,
            picture.mesh.indices.len() / 3,
        );
        assert!(longest < 50.0, "held up for {longest} ms");
        assert!(last.is_none_or(|l| l.mesh.cells < picture.mesh.cells));
        last = Some(picture);
    }
}

#[test]
fn a_picture_is_the_same_whether_one_waits_or_not() {
    let shot = |eyes: &[[f32; 3]]| {
        let mut viewer = Viewer::new(tiered(3));
        for [x, y, z] in eyes {
            viewer.ask(aim(*x, *y, *z));
            viewer.work(0.0);
            std::thread::sleep(Duration::from_millis(30));
        }
        let picture = viewer.work(f64::INFINITY);
        picture.expect("one was asked for").mesh
    };
    let last = [0.5, 0.6, 1.1];
    let a = shot(&[last]);
    // Passing by other places on the way.
    let b = shot(&[[0.5, 0.5, 5.0], [1.2, 0.6, 0.5], [0.4, 0.6, 1.0], last]);
    assert!(!a.indices.is_empty());
    assert_eq!((a.cells, a.indices.len()), (b.cells, b.indices.len()));
    assert!(a.indices == b.indices);
    assert!(
        a.vertices
            .iter()
            .zip(&b.vertices)
            .all(|(a, b)| a.position == b.position)
    );
}

#[test]
fn growth_can_be_stepped_and_started_again() {
    let mut viewer = Viewer::new(tiered(3));
    viewer.ask(aim(0.5, 0.5, 3.0));
    let grown = viewer.work(f64::INFINITY).unwrap().mesh.cells;
    viewer.ask(Ask::Reset);
    let single = viewer.work(f64::INFINITY).unwrap().mesh.cells;
    assert_eq!(viewer.pace(), Pace::Paused);
    for _ in 0..12 {
        viewer.ask(Ask::Step);
    }
    let young = viewer.work(f64::INFINITY).unwrap().mesh.cells;
    assert!(
        viewer.status().contains("step 12 of"),
        "{}",
        viewer.status()
    );
    assert!(
        single < young && young < grown,
        "{single}, {young}, {grown}"
    );
    viewer.ask(Ask::Run);
    assert_eq!(viewer.pace(), Pace::Steady);
    assert_eq!(viewer.work(f64::INFINITY).unwrap().mesh.cells, grown);
}
