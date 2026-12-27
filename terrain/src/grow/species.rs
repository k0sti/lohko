//! Kinds of trees and shrubs for the living rule. Each says between what its numbers are drawn,
//! so that any seed gives a good plant of its kind. Numbers that it does not name are as usual.

use super::recipe::{Kind, Limit, Recipe};

/// Of [`super::recipe::LIKES`].
pub type Species = (&'static str, &'static [Limit]);

#[rustfmt::skip]
pub const SPECIES: [Species; 12] = [
    ("oak", &[
        ("years", 11.0, 15.0), ("stride", 0.055, 0.07), ("vigour", 1.8, 2.4),
        ("leading", 0.5, 0.6), ("limb-leading", 0.46, 0.56), ("lead-until", 0.1, 0.4),
        ("angle", 0.6, 0.85), ("twig-angle", 0.5, 0.75), ("rise", 0.1, 0.3), ("limb-rise", 0.05, 0.18),
        ("wander", 0.3, 0.56), ("clear", 0.12, 0.2), ("sag", 0.0, 0.3), ("twig", 0.005, 0.006),
        ("leaf-size", 0.06, 0.085), ("leaf-flat", 0.6, 0.9), ("shed", 0.06, 0.2),
    ]),
    ("birch", &[
        ("years", 11.0, 14.0), ("stride", 0.065, 0.075), ("stems", 1.0, 3.0), ("splay", 0.1, 0.3),
        ("leading", 0.6, 0.68), ("limb-leading", 0.55, 0.65), ("lead-until", 0.7, 1.0),
        ("angle", 0.35, 0.55), ("twig-angle", 0.4, 0.6), ("rise", 0.3, 0.5), ("limb-rise", 0.1, 0.25), ("twig-rise", -0.4, -0.15),
        ("limb-length", 0.6, 0.8), ("twig-length", 0.5, 0.8), ("straight", 0.6, 0.9), ("wander", 0.1, 0.3),
        ("clear", 0.14, 0.26), ("sag", 0.1, 0.4), ("twig", 0.003, 0.004),
        ("leaf-size", 0.035, 0.05), ("leaf-flat", 0.9, 1.4), ("shed", 0.1, 0.25),
    ]),
    ("willow", &[
        ("years", 13.0, 16.0), ("stride", 0.05, 0.06), ("vigour", 2.2, 3.0),
        ("leading", 0.5, 0.6), ("limb-leading", 0.6, 0.7), ("lead-until", 0.1, 0.3),
        ("angle", 0.5, 0.7), ("twig-angle", 0.4, 0.6), ("rise", 0.2, 0.4), ("limb-rise", 0.1, 0.2), ("twig-rise", -1.0, -0.7),
        ("twig-length", 0.8, 1.1), ("wander", 0.1, 0.3), ("seek", 0.1, 0.3), ("shade", 0.2, 0.4),
        ("clear", 0.16, 0.24), ("sag", 0.4, 0.8), ("twig", 0.004, 0.005),
        ("leaf-size", 0.03, 0.045), ("leaf-flat", 1.2, 1.6), ("leaf-years", 4.0, 6.0), ("shed", 0.0, 0.1),
    ]),
    ("poplar", &[
        ("years", 13.0, 16.0), ("stride", 0.06, 0.07),
        ("leading", 0.6, 0.7), ("limb-leading", 0.6, 0.7), ("lead-until", 0.9, 1.0),
        ("angle", 0.25, 0.4), ("twig-angle", 0.3, 0.4), ("rise", 0.4, 0.6), ("limb-rise", 0.6, 0.9), ("twig-rise", 0.4, 0.8),
        ("limb-length", 0.45, 0.6), ("twig-length", 0.4, 0.6), ("straight", 0.8, 1.0), ("wander", 0.05, 0.15), ("seek", 0.0, 0.2),
        ("clear", 0.04, 0.12), ("twig", 0.003, 0.004), ("shade", 0.2, 0.4),
        ("leaf-size", 0.04, 0.05), ("leaf-flat", 1.1, 1.5), ("leaf-years", 2.0, 4.0), ("shed", 0.0, 0.04),
    ]),
    ("pine", &[
        ("years", 12.0, 16.0), ("stride", 0.06, 0.07), ("vigour", 1.8, 2.4),
        ("leading", 0.62, 0.7), ("limb-leading", 0.52, 0.6), ("lead-until", 0.6, 0.85),
        ("angle", 0.8, 1.0), ("twig-angle", 0.5, 0.8), ("rise", 0.3, 0.5), ("limb-rise", 0.0, 0.2),
        ("limb-length", 0.6, 0.85), ("twig-length", 0.5, 0.7), ("straight", 0.5, 0.9), ("wander", 0.2, 0.4),
        ("clear", 0.26, 0.42), ("sag", 0.0, 0.2), ("twig", 0.004, 0.005), ("shed", 0.2, 0.4),
        ("leaf-size", 0.05, 0.07), ("leaf-flat", 0.35, 0.55), ("leaf-years", 1.0, 2.0),
    ]),
    ("spruce", &[
        ("years", 17.0, 20.0), ("stride", 0.042, 0.048), ("vigour", 2.4, 3.0),
        ("leading", 0.66, 0.74), ("limb-leading", 0.56, 0.62), ("lead-until", 1.0, 1.0),
        ("angle", 0.85, 1.0), ("twig-angle", 0.4, 0.6), ("rise", 0.5, 0.6), ("limb-rise", -0.15, 0.05), ("twig-rise", -0.3, 0.0),
        ("limb-length", 0.4, 0.5), ("twig-length", 0.4, 0.55), ("straight", 1.0, 1.0), ("wander", 0.02, 0.12), ("seek", 0.0, 0.1),
        ("clear", 0.08, 0.12), ("sag", 0.1, 0.35), ("twig", 0.003, 0.004), ("shade", 0.1, 0.3), ("shed", 0.0, 0.05),
        ("leaf-size", 0.032, 0.042), ("leaf-flat", 0.5, 0.8), ("leaf-years", 4.0, 6.0),
    ]),
    ("acacia", &[
        ("years", 10.0, 13.0), ("stride", 0.07, 0.08), ("stems", 1.0, 2.0), ("splay", 0.2, 0.5),
        ("leading", 0.5, 0.6), ("limb-leading", 0.44, 0.54), ("lead-until", 0.2, 0.4),
        ("angle", 0.5, 0.7), ("twig-angle", 0.6, 0.9), ("rise", 0.2, 0.4), ("limb-rise", 0.1, 0.25), ("twig-rise", -0.05, 0.05),
        ("wander", 0.1, 0.3), ("clear", 0.2, 0.32), ("sag", 0.1, 0.3), ("shade", 1.0, 1.6), ("shed", 0.3, 0.5),
        ("leaf-size", 0.07, 0.09), ("leaf-flat", 0.2, 0.35), ("leaf-years", 1.0, 1.0),
    ]),
    ("maple", &[
        ("years", 11.0, 14.0), ("stride", 0.055, 0.065), ("vigour", 2.0, 2.8),
        ("leading", 0.52, 0.6), ("limb-leading", 0.48, 0.54), ("lead-until", 0.3, 0.6),
        ("angle", 0.4, 0.55), ("twig-angle", 0.4, 0.6), ("rise", 0.3, 0.45), ("limb-rise", 0.2, 0.35), ("twig-rise", 0.1, 0.2),
        ("wander", 0.05, 0.2), ("clear", 0.1, 0.2), ("shade", 0.4, 0.7),
        ("leaf-size", 0.055, 0.075), ("leaf-flat", 0.8, 1.2), ("leaf-years", 2.0, 3.0), ("twig", 0.0035, 0.0045),
    ]),
    ("bonsai", &[
        ("years", 11.0, 15.0), ("stride", 0.05, 0.06), ("vigour", 1.6, 2.2), ("splay", 0.4, 1.0),
        ("leading", 0.5, 0.6), ("limb-leading", 0.5, 0.6), ("lead-until", 0.1, 0.5),
        ("angle", 0.8, 1.0), ("twig-angle", 0.5, 0.8), ("rise", 0.0, 0.16), ("limb-rise", -0.05, 0.1),
        ("wander", 0.5, 0.6), ("clear", 0.1, 0.18), ("sag", 0.2, 0.6), ("twig", 0.007, 0.009), ("shed", 0.1, 0.3),
        ("leaf-size", 0.06, 0.08), ("leaf-flat", 0.3, 0.5), ("leaf-years", 1.0, 1.0),
    ]),
    ("dead", &[
        ("years", 8.0, 10.0), ("stride", 0.085, 0.105), ("vigour", 1.2, 1.6),
        ("leading", 0.5, 0.64), ("limb-leading", 0.5, 0.6), ("lead-until", 0.2, 0.8),
        ("angle", 0.5, 0.9), ("twig-angle", 0.5, 0.9), ("rise", 0.05, 0.3), ("limb-rise", 0.0, 0.3),
        ("wander", 0.4, 0.6), ("clear", 0.12, 0.28), ("twig", 0.005, 0.007), ("shed", 0.2, 0.5),
        ("leaf-size", 0.0, 0.0), ("clumps", 0.0, 0.0), ("shade", 0.8, 0.8),
    ]),
    ("shrub", &[
        ("years", 7.0, 10.0), ("stride", 0.07, 0.085), ("stems", 3.0, 6.0), ("splay", 0.5, 1.0),
        ("leading", 0.46, 0.56), ("limb-leading", 0.44, 0.54), ("lead-until", 0.0, 0.5),
        ("angle", 0.5, 0.8), ("rise", 0.05, 0.25), ("wander", 0.2, 0.4), ("clear", 0.0, 0.0), ("shade", 0.3, 0.6),
        ("twig", 0.005, 0.006), ("leaf-size", 0.08, 0.11), ("leaf-flat", 0.7, 1.0), ("leaf-years", 2.0, 4.0),
    ]),
    ("cedar", &[
        ("years", 13.0, 16.0), ("stride", 0.05, 0.06), ("vigour", 2.0, 2.6),
        ("leading", 0.58, 0.66), ("limb-leading", 0.6, 0.7), ("lead-until", 0.5, 0.9), ("stems", 1.0, 2.0), ("splay", 0.0, 0.1),
        ("angle", 0.7, 0.9), ("twig-angle", 0.5, 0.7), ("rise", 0.4, 0.6), ("limb-rise", 0.0, 0.12), ("twig-rise", 0.0, 0.2),
        ("limb-length", 0.7, 1.0), ("twig-length", 0.4, 0.6), ("straight", 0.4, 0.8), ("wander", 0.2, 0.4),
        ("clear", 0.08, 0.16), ("sag", 0.2, 0.5), ("shed", 0.05, 0.15),
        ("leaf-size", 0.06, 0.075), ("leaf-flat", 0.3, 0.45), ("leaf-years", 2.0, 3.0),
    ]),
];

/// What all of them have, unless they say otherwise.
const ALL: [Limit; 4] = [
    ("soil", 0.12, 0.12),
    ("roots", 0.1, 0.2),
    ("clumps", 5.0, 5.0),
    ("leaf-rough", 0.35, 0.55),
];

/// Between what a number of a species is drawn. None if it is as usual.
pub(super) fn drawn_between(name: &str, key: &str) -> Option<[f64; 2]> {
    let own = limits(name)?.iter().chain(&ALL);
    own.into_iter().find(|l| l.0 == key).map(|l| [l.1, l.2])
}

pub fn limits(name: &str) -> Option<&'static [Limit]> {
    SPECIES.iter().find(|s| s.0 == name).map(|s| s.1)
}

/// One of a species, by its name.
pub fn recipe(name: &str, seed: u32) -> Option<Recipe> {
    let (name, limits) = SPECIES.iter().find(|s| s.0 == name)?;
    let drawn = Recipe::from_seed(Kind::Living, seed, &[]);
    let mut recipe = Recipe {
        like: name,
        seed,
        ..Recipe::usual(Kind::Living)
    };
    for limits in [&ALL, *limits] {
        recipe.draw(&drawn, limits);
    }
    Some(recipe)
}
