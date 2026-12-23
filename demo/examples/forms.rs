//! Searches seeds for grown forms and draws them side by side:
//!
//!     forms FILE WANTED FROM TO [COUNT] [--depth N]
//!     forms FILE presets [--depth N]
//!     forms FILE KIND SEED,SEED,... [--depth N] [--set KEY=VALUE]
//!
//! WANTED is tree, conifer, bush, grass or artificial, and KIND any of these, or
//! branching or table to draw from everything that the rule can make.

use std::{error::Error, time::Instant};

use atom_demo::grow::{
    Grid, PALETTE,
    recipe::{Kind, Recipe},
    search::{Found, Measures, PRESETS, Wanted, search},
};
use glam::Vec3;

const TILE: usize = 320;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut option = |name: &str| {
        let at = args.iter().position(|a| a == name)?;
        args.remove(at);
        (at < args.len()).then(|| args.remove(at))
    };
    let depth: u8 = option("--depth").map_or(Ok(7), |d| d.parse())?;
    let mut changes = Vec::new();
    while let Some(change) = option("--set") {
        let (key, value) = change.split_once('=').ok_or("--set takes KEY=VALUE")?;
        changes.push((key.to_string(), value.parse::<f64>()?));
    }
    let usage = "see the top of demo/examples/forms.rs";
    let [file, what, rest @ ..] = &args[..] else {
        return Err(usage.into());
    };
    let start = Instant::now();
    let recipes: Vec<(Recipe, Option<Found>)> = if what == "presets" {
        let recipe = |p: &(&str, Wanted, u32)| (p.1.recipe(p.2), None);
        PRESETS.iter().map(recipe).collect()
    } else if rest.len() > 1
        && let Some(wanted) = Wanted::from_name(what)
    {
        let number = |i: usize| rest.get(i).ok_or(usage).map(|s| s.parse::<u32>());
        let seeds = number(0)??..number(1)??;
        let keep = rest.get(2).map_or(Ok(16), |s| s.parse())?;
        let count = seeds.len();
        let found = search(wanted, seeds, keep);
        println!("{count} seeds in {:.1} s", start.elapsed().as_secs_f64());
        found.into_iter().map(|f| (f.recipe, Some(f))).collect()
    } else {
        let draw = |seed| match Wanted::from_name(what) {
            Some(wanted) => Some(wanted.recipe(seed)),
            None => Some(Recipe::from_seed(Kind::from_name(what)?, seed, &[])),
        };
        let seeds = rest.first().ok_or(usage)?;
        let mut recipes = Vec::new();
        for seed in seeds.split(',') {
            let mut recipe = draw(seed.parse()?).ok_or(usage)?;
            for (key, value) in &changes {
                recipe.set(key, *value)?;
            }
            recipes.push((recipe, None));
        }
        recipes
    };
    if recipes.is_empty() {
        return Err("nothing found".into());
    }

    let columns = recipes.len().min(if recipes.len() > 8 { 6 } else { 4 });
    let rows = recipes.len().div_ceil(columns);
    let mut pixels = vec![0u8; columns * rows * TILE * TILE * 3];
    for (n, (recipe, found)) in recipes.iter().enumerate() {
        let start = Instant::now();
        let grid = recipe.grow().grid(depth);
        let ms = start.elapsed().as_secs_f64() * 1e3;
        match found {
            Some(f) => println!(
                "{:2}: seed {:6} score {:.2} {ms:.0} ms",
                n + 1,
                recipe.seed,
                f.score
            ),
            None => println!(
                "{:2}: seed {:6} {ms:.0} ms {:?}",
                n + 1,
                recipe.seed,
                Measures::of(&grid)
            ),
        }
        let picture = draw(&grid);
        for (row, line) in picture.chunks(TILE * 3).enumerate() {
            let at = ((n / columns * TILE + row) * columns + n % columns) * TILE * 3;
            pixels[at..at + TILE * 3].copy_from_slice(line);
        }
    }
    let file = std::io::BufWriter::new(std::fs::File::create(file)?);
    let mut encoder = png::Encoder::new(file, (columns * TILE) as u32, (rows * TILE) as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.write_header()?.write_image_data(&pixels)?;
    Ok(())
}

/// By following a ray per pixel through the voxels, with shadows from the sun.
fn draw(grid: &Grid) -> Vec<u8> {
    let side = grid.side() as f32;
    let eye = Vec3::new(1.35, 0.95, 2.1) * side;
    let ahead = (Vec3::new(0.5, 0.45, 0.5) * side - eye).normalize();
    let right = ahead.cross(Vec3::Y).normalize();
    let up = right.cross(ahead);
    let sun = Vec3::new(0.35, 0.8, 0.5).normalize();
    let light = |at: Vec3, normal: Vec3| {
        let lit = normal.dot(sun).max(0.0);
        let shadow = lit > 0.0 && march(grid, at + normal * 0.01, sun).is_some();
        0.5 + 0.12 * normal.y + if shadow { 0.0 } else { 0.55 * lit }
    };
    let mut pixels = Vec::with_capacity(TILE * TILE * 3);
    for (y, x) in (0..TILE).flat_map(|y| (0..TILE).map(move |x| (y, x))) {
        let [u, v] = [x as f32, TILE as f32 - y as f32].map(|p| (p / TILE as f32 - 0.5) * 0.72);
        let ray = (ahead + right * u + up * v).normalize();
        let color = if let Some((at, normal, material)) = march(grid, eye, ray) {
            let light = light(at, normal);
            PALETTE[material as usize].map(|c| c as f32 * light)
        } else {
            let at = eye + ray * (-eye.y / ray.y);
            let ground = ray.y < 0.0 && (at / side - 0.5).abs().max_element() < 0.75;
            if ground {
                let light = light(at, Vec3::Y);
                [128.0, 160.0, 92.0].map(|c| c * light)
            } else {
                [186.0, 206.0, 226.0]
            }
        };
        pixels.extend(color.map(|c| c.min(255.0) as u8));
    }
    pixels
}

/// The first voxel on a ray: where it is hit, on which side, and its material.
fn march(grid: &Grid, from: Vec3, ray: Vec3) -> Option<(Vec3, Vec3, u16)> {
    let side = grid.side() as f32;
    let inverse = ray.recip();
    let (a, b) = (-from * inverse, (Vec3::splat(side) - from) * inverse);
    let (enter, leave) = (a.min(b), a.max(b));
    let start = enter.max_element().max(0.0);
    if start >= leave.min_element() {
        return None;
    }
    let begin = from + ray * start;
    let mut cell = begin.floor().clamp(Vec3::ZERO, Vec3::splat(side - 1.0));
    let mut axis = (0..3).find(|&a| enter[a] == start).unwrap_or(1);
    let step = ray.signum();
    let mut t = start;
    loop {
        if let Some(material) = grid.get(cell.to_array().map(|v| v as usize)) {
            let mut normal = Vec3::ZERO;
            normal[axis] = -step[axis];
            return Some((from + ray * t, normal, material));
        }
        let next = (cell + step.max(Vec3::ZERO) - from) * inverse;
        axis = (0..3).min_by(|&a, &b| next[a].total_cmp(&next[b]))?;
        t = next[axis];
        cell[axis] += step[axis];
        if cell[axis] < 0.0 || cell[axis] >= side {
            return None;
        }
    }
}
