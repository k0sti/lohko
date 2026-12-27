//! What each kind of rule does, step by step, for people: who does it, as a function, and
//! in words. Both interfaces show it with the numbers of the form at hand. A change to a rule
//! needs its place here; a test makes sure that every number is in some step.

use super::recipe::Kind;

pub struct Step {
    /// Who works it out. Steps of the same are together.
    pub by: &'static str,
    pub title: &'static str,
    /// `{key}` stands for a number of the recipe.
    pub formula: &'static str,
    pub says: &'static str,
}

pub struct Rule {
    /// In a few words.
    pub says: &'static str,
    /// Where it is in the code.
    pub file: &'static str,
    /// In the order that they are done.
    pub steps: &'static [Step],
}

const fn step(
    by: &'static str,
    title: &'static str,
    formula: &'static str,
    says: &'static str,
) -> Step {
    Step {
        by,
        title,
        formula,
        says,
    }
}

const SEED: &str = "The seed";
const BUD: &str = "Each bud, in the cell that it is in";
const PLANT: &str = "The whole plant, once a year";
const CELLS: &str = "All cells, in every step";
const BRANCH: &str = "Each branch";
const CELL: &str = "Each cell, from its parent";

#[rustfmt::skip]
const LIVING: [Step; 16] = [
    step(SEED, "Foot",
        "{stems} stems, leaning out by {splay}\nground at {soil} of the cube\nindividual {individual}",
        "One stem alone leans a third as much. Four roots start around the foot. Individuals have the same numbers and other chances."),
    step(BUD, "Light",
        "light = 1 − {shade} · leaves above",
        "Children tell their parent how leafy they are, and parents tell children how much is over them. Root tips have 1 in soil and 0.3 out of it."),
    step(BUD, "Way straight on",
        "along + (1 − {straight}) · turns\n   + {rise} · up\nturns = {seek} · to the light\n   + {wander} · chance",
        "Of the trunk. Limbs and twigs turn fully, and rise by their own numbers."),
    step(BUD, "Way to the side",
        "limb = (1 − {angle}) · along\n   + {angle} · across + turns + {limb-rise} · up\ntwig = (1 − {twig-angle}) · along\n   + {twig-angle} · across + turns + {twig-rise} · up",
        "Each side bud is 0.38 of a turn around from the one before, as in most plants."),
    step(BUD, "Room",
        "of 27 ways, the nearest with room\n   + {cling} beside rock",
        "Shoots keep out of soil and rock, and roots out of rock. Between ways that are as near, those along rock win if the plant clings."),
    step(PLANT, "Shed",
        "a side branch dies if\nits light < {shed} · its pieces of wood",
        "When it is over 3 years old. It costs more than it brings."),
    step(PLANT, "Vigour",
        "crown = {vigour} · light of all its buds\nroots = {roots} · crown",
        "All that the plant has to grow with this year."),
    step(PLANT, "Share",
        "straight on : to the side =\n   {leading} · light : (1 − {leading}) · light\nlimbs {limb-leading}, and the trunk too\n   after {lead-until} of its years",
        "Vigour goes up from the foot, and is shared so wherever wood forks. Light is that of all buds further on. This decides between a tall plant and a broad one."),
    step(PLANT, "Grow",
        "a bud with vigour of 1 or more grows\n{stride} · (0.5 + 0.25 · vigour)\nlimbs {limb-length} of it, twigs {twig-length}\nno side buds below {clear}",
        "Vigour over 3 adds no more. Limbs have side buds from half of that height."),
    step(PLANT, "Wood",
        "radius = {twig} · twigs that it bears ^ ⅜",
        "Nearly as if all twigs went on as threads down to the foot. It never gets thinner."),
    step(PLANT, "Leaves",
        "radius = {leaf-size} · (0.75 to 1.25)\nheight = {leaf-flat} · width\non wood younger than {leaf-years} years",
        "And on ends that rest in the light."),
    step(PLANT, "Sag",
        "limbs go down by {sag}\n   · (0.08 + 0.25 · load) ÷ (1 + age ÷ 2)",
        "What a limb bears goes along. Load is from 0 to 1, by how thick the limb is."),
    step(PLANT, "Fit",
        "if it gets out of the cube:\nall of it · 0.86 ÷ (its size ÷ the cube's)",
        "So it is made smaller, and never cut off. It grows on in the new size."),
    step(CELLS, "News",
        "buds feel in cells of level {form-depth}\na year when all buds have told, {years} in all\nat most {steps} steps",
        "What buds feel goes up one level in each step, and what has grown comes down at once."),
    step(CELLS, "What is seen",
        "a cell is wood or leaves if a piece is in it\nleaves are rough by {leaf-rough}\nand wither by {shade} · leaves above ÷ 2",
        "Cells that a surface goes through open into eight."),
    step(CELLS, "From close",
        "each leafy end grows {clumps} years more",
        "By the same rule, in finer cells, once somebody comes near. 0 is none."),
];

#[rustfmt::skip]
const BRANCHING: [Step; 10] = [
    step(SEED, "Foot",
        "{stems} stems, leaning out by {splay}\nindividual {individual}",
        "One stem alone leans a quarter as much. Individuals have the same numbers and other chances."),
    step(SEED, "Fit",
        "stem = the longest with which\nall of it is in the cube",
        "All other sizes are against the length of a stem."),
    step(BRANCH, "Fork",
        "{levels} times over, into {forks} to the side\nand one straight on, {leader} as long",
        "Fewer times if there would be over 2000 branches."),
    step(BRANCH, "Where",
        "from its end, back by up to\n   0.9 · {along} of its length\neach {twist} of a turn after the last",
        "The last fork is always at the end."),
    step(BRANCH, "Way",
        "(1 − {spread}) · along\n   + {spread} · across + {rise} · up",
        "Of a side branch. The one straight on only bends a little."),
    step(BRANCH, "Size",
        "length · {shrink} · (1 − {cone} · place)\nradius = {thickness} · stem at the foot,\n   {taper} of it at the end",
        "Place is from 0 at the start of the branch that it leaves to 1 at its end. Side branches are thinner than what they leave."),
    step(BRANCH, "Chance",
        "all of these · (1 ± (1 − {order}) · chance)",
        "With order at 1 all forks are alike."),
    step(BRANCH, "Leaves",
        "radius = {leaf-size} · stem · (0.8 to 1.2)\nheight = {leaf-flat} · width\non the last {leaf-levels} levels of forks",
        "Clusters stand at the ends of branches."),
    step(CELLS, "Pass on",
        "a cell has the branches that reach into it\nlarge ones come apart into their forks\ndown to level {form-depth}, {steps} steps at most",
        "So no cell knows the whole plant. Finer cells only listen."),
    step(CELLS, "What is seen",
        "leaves are rough by {leaf-rough}\nand wither by {shade} · leaves above\ngreen stems: {green}",
        "Children tell how leafy they are, and parents how much is over a cell."),
];

#[rustfmt::skip]
const TABLE: [Step; 7] = [
    step(SEED, "Table",
        "table[state, octant, level mod {period}]\nis full of chance, for {states} states\nindividual {individual}",
        "The seed and the individual fill it. The cube starts with state 1."),
    step(CELL, "Octant",
        "which of eight the cell is,\nmirrored by symmetry {symmetry}",
        "0 is not at all, 1 sideways, 2 also across the diagonal, 3 as a cube."),
    step(CELL, "Children",
        "{feedback} of the table also asks\nhow many children are filled",
        "Those of the step before."),
    step(CELL, "Filled",
        "chance < {density} ± 0.4 · {upward}",
        "Plus for lower cells and minus for upper ones, but neither with symmetry 3. Below an empty cell all is empty."),
    step(CELL, "State",
        "1 + chance · {states}\n{solid} of states are full, and do not open",
        "The others open into eight, which get their states from this one."),
    step(CELLS, "How far",
        "cells open down to level {finest}\nchildren are heard to level {form-depth}\nat most {steps} steps",
        "Cells at the finest level are full."),
    step(CELLS, "Colour",
        "by the state at level {patches}",
        "Cells below it have their parent's."),
];

impl Kind {
    pub fn rule(self) -> Rule {
        match self {
            Self::Branching => Rule {
                says: "Branches fork a set number of times, each time in the same way.",
                file: "terrain/src/grow/branching.rs",
                steps: &BRANCHING,
            },
            Self::Table => Rule {
                says: "Each cell looks up its state in a table of chance, by its parent's.",
                file: "terrain/src/grow/table.rs",
                steps: &TABLE,
            },
            Self::Living => Rule {
                says: "Buds grow to where there is light. Nothing says where branches go. All species have this one rule, and differ only in their numbers.",
                file: "terrain/src/grow/living.rs",
                steps: &LIVING,
            },
        }
    }
}

/// A part of a formula.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece<'a> {
    Text(&'a str),
    /// The key of a number.
    Number(&'a str),
}

/// A line of a formula in parts.
pub fn pieces(line: &str) -> impl Iterator<Item = Piece<'_>> {
    let parts = line.split('{').flat_map(|part| match part.split_once('}') {
        Some((key, text)) => [Piece::Number(key), Piece::Text(text)],
        None => [Piece::Text(part), Piece::Text("")],
    });
    parts.filter(|p| *p != Piece::Text(""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grow::recipe::Recipe;

    #[test]
    fn steps_have_all_numbers_of_their_rule_and_no_others() {
        for kind in Kind::ALL {
            let steps = kind.rule().steps;
            let mut said: Vec<_> = steps
                .iter()
                .flat_map(|s| pieces(s.formula))
                .filter_map(|p| match p {
                    Piece::Number(key) => Some(key),
                    Piece::Text(_) => None,
                })
                .collect();
            said.sort_unstable();
            said.dedup();
            let recipe = Recipe::usual(kind);
            let mut all: Vec<_> = recipe.numbers().map(|i| i.key).collect();
            all.sort_unstable();
            assert_eq!(said, all, "{}", kind.name());
            // Those of one are together, as they have one heading.
            let mut by: Vec<_> = steps.iter().map(|s| s.by).collect();
            by.dedup();
            let headings = by.len();
            by.sort_unstable();
            by.dedup();
            assert_eq!(by.len(), headings);
        }
    }

    #[test]
    fn recipes_know_where_their_numbers_are_from() {
        let mut birch = Recipe::drawn("birch", 3).unwrap();
        let of = |r: &Recipe, key| r.origin(key).unwrap();
        assert_eq!(of(&birch, "clear").limits, Some([0.14, 0.26]));
        assert_eq!(of(&birch, "soil").limits, Some([0.12, 0.12]));
        // As usual, whatever the seed.
        assert_eq!(of(&birch, "cling").limits, None);
        assert_eq!(of(&birch, "steps").limits, None);
        for info in birch.numbers() {
            let from = of(&birch, info.key);
            assert_eq!(Some(from.drawn), birch.get(info.key));
            let [min, max] = from.limits.unwrap_or([info.min, info.max]);
            let half = info.step / 2.0 + 1e-9;
            assert!(
                (min - half..=max + half).contains(&from.drawn),
                "{}",
                info.key
            );
        }
        let drawn = birch.get("clear").unwrap();
        birch.set("clear", 0.4).unwrap();
        assert_eq!(of(&birch, "clear").drawn, drawn);
        // Rules by their own name draw from all that there is.
        let any = Recipe::drawn("living", 3).unwrap();
        assert_eq!(of(&any, "clear").limits, Some([0.0, 0.5]));
        assert_eq!(of(&any, "individual").limits, None);
    }
}
