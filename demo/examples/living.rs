//! Draws plants of the living rule among things, with the ground cut open to show roots:
//!
//!     living FILE [SEED] [--set KEY=VALUE]
//!     living FILE SEED clumps [--set KEY=VALUE]
//!
//! With `clumps`, one plant as it is from afar, with its right half grown on as from close,
//! and all of it. Otherwise from the left: open ground, rocks in the ground, under a ledge, and ivy on a pillar.

use std::{error::Error, sync::Arc, time::Instant};

use glam::Vec3;
use lohko::{Link, Octree, Symmetry};
use lohko_demo::grow::{
    Refined,
    living::{Medium, Surroundings},
    picture::picture,
    recipe::{Kind, Recipe},
};
use lohko_terrain::materials::{DIRT, GRASS, STONE};

const TILE: usize = 480;
const DEPTH: u8 = 7;
/// Height of the ground.
const GROUND: f32 = 0.3;

fn build(what: impl Fn(Vec3) -> Option<u16>) -> (Octree, Link) {
    fn part(
        tree: &mut Octree,
        what: &dyn Fn(Vec3) -> Option<u16>,
        levels: u8,
        low: Vec3,
        size: f32,
    ) -> Link {
        if levels == 0 {
            return what(low + size / 2.0).map_or(Link::EMPTY, |m| tree.solid(m));
        }
        let half = size / 2.0;
        let children = std::array::from_fn(|i| {
            let by = Vec3::new((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2) as f32);
            part(tree, what, levels - 1, low + by * half, half)
        });
        tree.branch(children)
    }
    let mut tree = Octree::new(Symmetry::None);
    let root = part(&mut tree, &what, 6, Vec3::ZERO, 1.0);
    (tree, root)
}

fn ground(p: Vec3) -> Option<u16> {
    (p.y < GROUND).then_some(if p.y > GROUND - 0.03 { GRASS } else { DIRT })
}

fn scene(n: usize, p: Vec3) -> Option<u16> {
    let ball = |x: f32, y: f32, z: f32, r: f32| (p - Vec3::new(x, y, z)).length() < r;
    let stone = match n {
        1 => {
            ball(0.36, 0.2, 0.52, 0.09) || ball(0.68, 0.24, 0.56, 0.12) || ball(0.5, 0.06, 0.6, 0.1)
        }
        2 => p.x < 0.32 && p.y < 0.92 || p.x < 0.56 && (0.72..0.92).contains(&p.y),
        3 => (p.x - 0.5).abs() < 0.11 && (p.z - 0.4).abs() < 0.11 && p.y < 0.85,
        _ => false,
    };
    if stone { Some(STONE) } else { ground(p) }
}

/// One plant from afar, half of it grown on, and all of it.
fn clumps(file: &str, recipe: Recipe) -> Result<(), Box<dyn Error>> {
    const LARGE: usize = 720;
    let start = Instant::now();
    let since = || start.elapsed().as_secs_f64() * 1e3;
    let mut form = recipe.grow();
    println!("limbs: {:.0} ms, {} cells", since(), form.cells());
    let mut pixels = vec![0u8; 3 * LARGE * LARGE * 4];
    for n in 0..3 {
        let begin = since();
        form.want(&|low, size| n > 0 && low.x + size / 2.0 > [1.0, 0.5, 0.0][n]);
        let (mut count, mut longest) = (0, 0.0f64);
        loop {
            let begin = since();
            match form.refine() {
                Refined::Done => break,
                Refined::Working => {}
                Refined::Changed(_) => count += 1,
            }
            longest = longest.max(since() - begin);
        }
        let (ms, cells) = (since() - begin, form.cells());
        let filled = form.grid(7).filled().count();
        println!(
            "{count} clumps: {ms:.0} ms, longest step {longest:.1} ms, {cells} cells, {filled} voxels"
        );
        for (row, line) in picture(&form.grid(8), LARGE, 0.0)
            .chunks(LARGE * 4)
            .enumerate()
        {
            let at = (row * 3 + n) * LARGE * 4;
            pixels[at..at + LARGE * 4].copy_from_slice(line);
        }
    }
    save(file, 3 * LARGE, LARGE, &pixels)
}

fn save(file: &str, wide: usize, high: usize, pixels: &[u8]) -> Result<(), Box<dyn Error>> {
    let file = std::io::BufWriter::new(std::fs::File::create(file)?);
    let mut encoder = png::Encoder::new(file, wide as u32, high as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header()?.write_image_data(pixels)?;
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut changes = Vec::new();
    while let Some(at) = args.iter().position(|a| a == "--set") {
        args.remove(at);
        let change = args.remove(at);
        let (key, value) = change.split_once('=').ok_or("--set takes KEY=VALUE")?;
        changes.push((key.to_string(), value.parse::<f64>()?));
    }
    let file = args
        .first()
        .ok_or("see the top of demo/examples/living.rs")?;
    let seed = args.get(1).map_or(Ok(1), |s| s.parse())?;
    if args.get(2).is_some_and(|a| a == "clumps") {
        let mut recipe = Recipe::usual(Kind::Living);
        recipe.seed = seed;
        for (key, value) in [
            ("form-depth", 4.0),
            ("years", 8.0),
            ("stride", 0.075),
            ("leaf-size", 0.1),
            ("clumps", 6.0),
        ] {
            recipe.set(key, value)?;
        }
        for (key, value) in &changes {
            recipe.set(key, *value)?;
        }
        return clumps(file, recipe);
    }
    let mut pixels = vec![0u8; 4 * TILE * TILE * 4];
    for n in 0..4 {
        let mut recipe = Recipe::usual(Kind::Living);
        recipe.seed = seed;
        if n == 3 {
            for (key, value) in [
                ("cling", 1.5),
                ("rise", 0.3),
                ("clear", 0.0),
                ("leaf-size", 0.03),
                ("leaf-years", 6.0),
                ("twig", 0.003),
                ("shed", 0.0),
            ] {
                recipe.set(key, value)?;
            }
        }
        for (key, value) in &changes {
            recipe.set(key, *value)?;
        }
        let (tree, root) = build(|p| scene(n, p));
        let tree = Arc::new(tree);
        let z = if n == 3 { 0.56 } else { 0.5 };
        let mut form = recipe.plant_in(Surroundings {
            tree: tree.clone(),
            root,
            medium: Medium::of,
            foot: Vec3::new(0.5, GROUND, z),
        });
        let start = Instant::now();
        let settled = form.run(recipe.steps);
        let ms = start.elapsed().as_secs_f64() * 1e3;
        let mut grid = form.grid(DEPTH);
        let (steps, cells) = (form.steps(), form.cells());
        println!("{n}: {ms:.0} ms, {steps} steps, {cells} cells, settled: {settled}");
        let cut = grid.side() / 2;
        grid.lay(&tree, root, |[_, _, z], material| match material {
            STONE => Some(11),
            _ if z >= cut => None,
            GRASS => Some(5),
            _ => Some(3),
        });
        for (row, line) in picture(&grid, TILE, 0.0).chunks(TILE * 4).enumerate() {
            let at = (row * 4 + n) * TILE * 4;
            pixels[at..at + TILE * 4].copy_from_slice(line);
        }
    }
    save(file, 4 * TILE, TILE, &pixels)
}
