//! Checks of forms grown by a cellular automaton.

use atom::{Address, Node};

use super::Outcome;
use crate::grow::{
    Cell, Form, Grid, Grows, Input, Look, Rule,
    recipe::{Kind, Recipe},
    search::{Measures, PRESETS, Wanted, judge},
};

/// Writes down what cells hear: the root counts what comes up, others pass it down.
struct Echo;

impl Rule for Echo {
    type Value = [u32; 2];

    /// The step of the parent, and how deep it is below.
    fn next(&self, input: Input<Self::Value>) -> Self::Value {
        let deep = input.children.map(|c| c.iter().map(|v| v[1]).max());
        let below = deep.flatten().map_or(0, |d| d + 1);
        [input.parent.map_or(below, |p| p[0]), below]
    }

    fn look(&self, value: &Self::Value, _: Cell) -> Look {
        Look::Open(Some(value[0] as u16))
    }
}

pub fn steps() -> Outcome {
    let mut form = Form::new(Echo, 3);
    let mut heard = Vec::new();
    for step in 1..=7 {
        form.step();
        // Nothing grows deeper than one level per step, or than the form depth.
        let levels = step.min(3);
        let cells: usize = (0..=levels).map(|d| 8usize.pow(d)).sum();
        equal!(form.len(), cells);
        let grid = form.grid(3);
        heard.push(grid.get([0; 3]).unwrap());
        ensure!(grid.filled().all(|(_, m)| m == heard[heard.len() - 1]));
    }
    // A new level is heard of a level higher per step, and what the root makes of it
    // gets to every cell in the same step.
    equal!(heard, [0, 1, 1, 2, 2, 3, 3]);
    ensure!(!form.step(), "it has settled");
    Ok("one level per step, up and down".into())
}

/// Share of the voxels in either that are in both.
fn alike(a: &Grid, b: &Grid) -> f64 {
    let both = a.filled().filter(|(at, _)| b.get(*at).is_some()).count();
    let either = a.filled().count() + b.filled().count() - both;
    both as f64 / either.max(1) as f64
}

/// Voxels of half the depth, filled where at least half of what is in them is.
fn halved(grid: &Grid) -> Vec<bool> {
    let side = grid.side() / 2;
    let mut counts = vec![0u8; side * side * side];
    for ([x, y, z], _) in grid.filled() {
        counts[(z / 2 * side + y / 2) * side + x / 2] += 1;
    }
    counts.into_iter().map(|c| c >= 4).collect()
}

pub fn detail() -> Outcome {
    let mut least = 1.0f64;
    for (name, wanted, seed) in PRESETS.iter().filter(|p| p.1 != Wanted::Artificial) {
        let form = wanted.recipe(*seed).grow();
        let coarse = form.grid(5);
        let fine = halved(&form.grid(6));
        ensure!(form.grid(5) == coarse, "looking closer changed {name}");
        // Thin grass is mostly surface, which is where the two may differ.
        if *wanted == Wanted::Grass {
            continue;
        }
        let side = coarse.side();
        let same = |at: [usize; 3]| fine[(at[2] * side + at[1]) * side + at[0]];
        let both = coarse.filled().filter(|(at, _)| same(*at)).count();
        let all = coarse.filled().count() + fine.iter().filter(|f| **f).count() - both;
        let share = both as f64 / all as f64;
        ensure!(
            share > 0.7,
            "{name} is only {share:.2} alike a level deeper"
        );
        least = least.min(share);
    }
    Ok(format!(
        "at least {:.0}% alike a level deeper",
        least * 100.0
    ))
}

pub fn seeds() -> Outcome {
    let mut sum = 0u64;
    for kind in Kind::ALL {
        for seed in 0..12 {
            let recipe = Recipe::from_seed(kind, seed, &[]);
            let grid = recipe.grow().grid(5);
            ensure!(grid == recipe.grow().grid(5), "seed {seed} grew twice");
            for info in kind.table() {
                let value = recipe.get(info.key).unwrap();
                ensure!((info.min..=info.max).contains(&value), "{}", info.key);
            }
            for ([x, y, z], material) in grid.filled() {
                let voxel = (x | y << 8 | z << 16) as u64 | (material as u64) << 32;
                sum = (sum.rotate_left(5) ^ voxel).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            }
        }
    }
    let [a, b] = [0, 1].map(|individual| {
        let mut recipe = Wanted::Tree.recipe(PRESETS[0].2);
        recipe.individual = individual;
        recipe
    });
    let same = alike(&a.grow().grid(5), &b.grow().grid(5));
    ensure!(
        (0.1..0.9).contains(&same),
        "individuals are {same:.2} alike"
    );
    // The testbed compares this between native and web.
    Ok(format!("{sum:016x}"))
}

pub fn symmetry() -> Outcome {
    let mut filled = 0;
    for symmetry in 1..=3 {
        for seed in 0..40 {
            let mut recipe = Recipe::from_seed(Kind::Table, seed, &[]);
            recipe.set("symmetry", symmetry as f64)?;
            let grid = recipe.grow().grid(5);
            let last = grid.side() - 1;
            for ([x, y, z], material) in grid.filled() {
                let mut mirrors = vec![[last - x, y, z], [x, y, last - z]];
                if symmetry > 1 {
                    mirrors.push([z, y, x]);
                }
                if symmetry > 2 {
                    mirrors.extend([[y, x, z], [x, last - y, z]]);
                }
                for at in mirrors {
                    ensure!(
                        grid.get(at) == Some(material),
                        "seed {seed}, symmetry {symmetry}, {at:?}"
                    );
                }
                filled += 1;
            }
        }
    }
    ensure!(filled > 10_000);
    Ok(format!("{filled} voxels"))
}

pub fn trees() -> Outcome {
    let mut nodes = 0;
    for (name, wanted, seed) in PRESETS.iter().step_by(5) {
        let form = wanted.recipe(*seed).grow();
        let (grid, (tree, root)) = (form.grid(5), form.tree(5));
        for z in 0..32 {
            for (x, y) in (0..32).flat_map(|y| (0..32).map(move |x| (x, y))) {
                let address = Address::from_grid([x, y, z], 5).expect("inside");
                let cell = match tree.node(tree.get(root, &address)) {
                    Node::Empty => None,
                    Node::Solid(material) => Some(material),
                    other => return Err(format!("{name} has {other:?}")),
                };
                equal!(cell, grid.get([x, y, z].map(|v| v as usize)));
            }
        }
        nodes += tree.len();
    }
    Ok(format!("{nodes} nodes"))
}

pub fn presets() -> Outcome {
    let mut worst = (1.0f32, "");
    for (name, wanted, seed) in PRESETS {
        let found = judge(wanted.recipe(seed), wanted);
        ensure!(found.score > 0.25, "{name}: {found:?}");
        if found.score < worst.0 {
            worst = (found.score, name);
        }
        // Also as they are drawn.
        if wanted != Wanted::Artificial {
            let joined = Measures::of(&found.recipe.grow().grid(6)).joined;
            ensure!(joined > 0.98, "only {joined:.3} of {name} hangs together");
        }
    }
    Ok(format!("the least is {} with {:.2}", worst.1, worst.0))
}

#[cfg(test)]
#[test]
fn growth() {
    let results = [
        ("steps", steps()),
        ("detail", detail()),
        ("seeds", seeds()),
        ("symmetry", symmetry()),
        ("trees", trees()),
        ("presets", presets()),
    ];
    for (name, result) in &results {
        println!("{name}: {result:?}");
    }
    assert!(results.iter().all(|r| r.1.is_ok()));
}
