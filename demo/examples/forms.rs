//! Searches seeds for grown forms and draws them side by side:
//!
//!     forms FILE WANTED FROM TO [COUNT] [--depth N]
//!     forms FILE presets [--depth N]
//!     forms FILE KIND,KIND,... SEED,SEED,... [--depth N] [--set KEY=VALUE]
//!
//! WANTED is tree, conifer, bush, grass or artificial, and KIND any of these, a species such as
//! oak, or branching, table or living to draw from everything that the rule can make.

use std::{error::Error, time::Instant};

use lohko_demo::grow::{
    picture::picture,
    recipe::Recipe,
    search::{Found, Measures, PRESETS, Wanted, search},
};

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
        let seeds = rest.first().ok_or(usage)?;
        let mut recipes = Vec::new();
        for seed in seeds.split(',') {
            for what in what.split(',') {
                let mut recipe = Recipe::drawn(what, seed.parse()?).ok_or(usage)?;
                for (key, value) in &changes {
                    recipe.set(key, *value)?;
                }
                recipes.push((recipe, None));
            }
        }
        recipes
    };
    if recipes.is_empty() {
        return Err("nothing found".into());
    }

    let columns = recipes.len().min(if recipes.len() > 8 { 6 } else { 4 });
    let rows = recipes.len().div_ceil(columns);
    let mut pixels = vec![0u8; columns * rows * TILE * TILE * 4];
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
        let picture = picture(&grid, TILE, recipe.ground());
        for (row, line) in picture.chunks(TILE * 4).enumerate() {
            let at = ((n / columns * TILE + row) * columns + n % columns) * TILE * 4;
            pixels[at..at + TILE * 4].copy_from_slice(line);
        }
    }
    let file = std::io::BufWriter::new(std::fs::File::create(file)?);
    let mut encoder = png::Encoder::new(file, (columns * TILE) as u32, (rows * TILE) as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header()?.write_image_data(&pixels)?;
    Ok(())
}
