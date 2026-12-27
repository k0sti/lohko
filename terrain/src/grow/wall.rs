//! Forms to choose from: some of each kind, or others like one that somebody likes.

use super::{
    recipe::{Kind, Limit, Recipe},
    search::Wanted,
    species::{self, SPECIES},
};
use crate::landscape::hash;

/// How far numbers are from those of a form that others are like, of all that they may be.
const NEAR: f64 = 0.3;

/// New ones of a like, or of every species in turn if it is none. Each `turn` has others.
pub fn fresh(like: &str, turn: u32, count: u32) -> Vec<Recipe> {
    let first = turn.wrapping_mul(count);
    let all = SPECIES.len() as u32;
    let one = |i: u32| {
        let seed = first.wrapping_add(i);
        let each = SPECIES[(i % all) as usize].0;
        Recipe::drawn(like, seed).or_else(|| Recipe::drawn(each, seed))
    };
    (0..count).filter_map(one).collect()
}

/// It, and then others like it.
pub fn around(recipe: &Recipe, turn: u32, count: u32) -> Vec<Recipe> {
    let first = turn.wrapping_mul(count);
    let others = (1..count).map(|i| other(recipe, first.wrapping_add(i)));
    std::iter::once(*recipe).chain(others).collect()
}

/// Another plant with numbers near those of this one, and still of its kind.
fn other(recipe: &Recipe, id: u32) -> Recipe {
    let named: &[Limit] = species::limits(recipe.like)
        .or_else(|| Wanted::from_name(recipe.like).map(Wanted::limits))
        .unwrap_or_default();
    let draw = |salt: u32| hash(id as i32, salt as i32, 730) as f64 / u32::MAX as f64;
    let mut other = *recipe;
    for info in recipe.kind.table() {
        let limit = named.iter().find(|l| l.0 == info.key);
        // A species has more to say about some numbers than about others.
        if limit.is_none() && recipe.kind == Kind::Living && !named.is_empty() {
            continue;
        }
        let (min, max) = limit.map_or((info.min, info.max), |l| (l.1, l.2));
        let old = recipe.get(info.key).expect("its own number");
        // Somebody may have gone further than the species does.
        let (min, max) = (min.min(old), max.max(old));
        let by = (2.0 * draw(info.param as u32) - 1.0) * NEAR * (max - min);
        let set = other.set(info.key, (old + by).clamp(min, max));
        set.expect("between its limits");
    }
    let individual = (draw(100) * 999.0).round();
    other.set("individual", individual).expect("up to 999");
    other
}
