//! Checks of the models that plants are grown into.

use atom_render::models::Library;

use super::Outcome;
use crate::{
    grow::recipe::Recipe,
    plants::{
        DETAILS, Species, VARIANTS,
        models::{Forms, HABITS, Models},
    },
};

fn all(models: &mut Models) -> Result<Library, String> {
    let library = models.work(f64::INFINITY).ok_or("nothing was made")?;
    equal!(models.missing(), 0);
    equal!(
        library.ranges.len(),
        Species::ALL.len() * VARIANTS * DETAILS
    );
    Ok(library)
}

/// Triangles, lowest and highest of each detail of a species' variant.
fn measured(library: &Library, species: Species, variant: usize) -> Vec<(u32, f32, f32)> {
    let first = (species as usize * VARIANTS + variant) * DETAILS;
    let ranges = library.ranges[first..first + DETAILS].iter();
    let measure = ranges.map(|&(from, count)| {
        let indices = &library.indices[from as usize..(from + count) as usize];
        let heights = indices
            .iter()
            .map(|&i| library.vertices[i as usize].position[1]);
        let (low, high) = heights.fold((f32::MAX, f32::MIN), |(l, h), y| (l.min(y), h.max(y)));
        (count / 3, low, high)
    });
    measure.collect()
}

pub fn models() -> Outcome {
    let mut said = String::new();
    for smooth in [true, false] {
        let library = all(&mut Models::new(&Forms::default(), smooth))?;
        let reach = library.vertices.iter().map(|v| {
            let [x, y, z] = v.position;
            (x * x + y * y + z * z).sqrt()
        });
        ensure!(reach.fold(0.0, f32::max) <= library.tallest * 1.001);
        for habit in &HABITS {
            for variant in 0..VARIANTS {
                let details = measured(&library, habit.species, variant);
                let name = habit.name;
                ensure!(
                    details.windows(2).all(|w| w[1].0 <= w[0].0) && details[3].0 > 0,
                    "{name}: {details:?}"
                );
                ensure!(details[3].0 <= 50, "{name} from afar: {details:?}");
                for (_, low, high) in &details {
                    // Coarse cells round heights off.
                    ensure!(
                        (high / habit.height - 1.0).abs() < 0.2,
                        "{name}: {details:?}"
                    );
                    ensure!(*low < 0.0, "{name} floats: {details:?}");
                }
            }
        }
        let oak = measured(&library, Species::Oak, 0);
        let counts: Vec<_> = oak.iter().map(|d| d.0).collect();
        if smooth {
            said = format!("an oak has {counts:?} triangles");
        }
    }
    Ok(said)
}

pub fn choice() -> Outcome {
    let mut forms = Forms::default();
    let mut models = Models::new(&forms, true);
    let before = all(&mut models)?;
    forms.read("oak:artificial:1777")?;
    models.want(&forms, true);
    // Only the oaks are made again.
    equal!(models.missing(), VARIANTS);
    let after = all(&mut models)?;
    let same = |s| (0..VARIANTS).all(|v| measured(&before, s, v) == measured(&after, s, v));
    ensure!(!same(Species::Oak) && same(Species::Birch) && same(Species::Tuft));
    equal!(forms.get("oak")?.text(), "artificial:1777");
    ensure!(forms.read("elm:tree:1").is_err() && forms.read("oak:elm:1").is_err());
    // Any form may stand for any plant, also one that has not grown.
    for (seed, like) in ["table", "artificial", "branching", "grass", "bush"]
        .into_iter()
        .enumerate()
    {
        let mut recipe = Recipe::drawn(like, seed as u32).ok_or(like)?;
        for habit in &HABITS {
            recipe.steps = seed as _;
            forms.set(habit.name, recipe)?;
        }
        models.want(&forms, seed % 2 == 0);
        let library = all(&mut models)?;
        ensure!(
            library
                .vertices
                .iter()
                .all(|v| v.position.iter().all(|p| p.is_finite()))
        );
        ensure!(library.tallest < 100.0, "{like}: {} m", library.tallest);
    }
    Ok("an oak of crystals leaves the others as they are".into())
}
