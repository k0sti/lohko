//! What a form grows from: a kind of rule, a seed, and numbers that the seed draws
//! but anyone may change. The panels and scripts take them from the tables here.

use super::{Form, Grows, branching::Branching, table::Table};
use crate::{
    landscape::hash,
    params::{Info, info},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// Cells pass on branches, which fork and bear leaves.
    #[default]
    Branching,
    /// Cells have one of a few states, and a random table gives the next.
    Table,
}

impl Kind {
    pub const ALL: [Self; 2] = [Self::Branching, Self::Table];

    pub fn name(self) -> &'static str {
        ["branching", "table"][self as usize]
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == name)
    }

    /// Its numbers, in the order of [`Gene`] or [`Knob`].
    pub fn table(self) -> &'static [Info<usize>] {
        match self {
            Self::Branching => &GENES,
            Self::Table => &KNOBS,
        }
    }
}

/// Numbers of the branching rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gene {
    Stems,
    Splay,
    Thickness,
    Taper,
    Levels,
    Forks,
    Along,
    Spread,
    Rise,
    Shrink,
    Cone,
    Leader,
    Twist,
    Order,
    LeafSize,
    LeafFlat,
    LeafLevels,
    LeafRough,
    Shade,
    Green,
}

/// Numbers of the table rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Knob {
    States,
    Density,
    Solid,
    Symmetry,
    Feedback,
    Period,
    Upward,
    Finest,
    Patches,
}

const GENE_COUNT: usize = Gene::Green as usize + 1;
const KNOB_COUNT: usize = Knob::Patches as usize + 1;
const BRANCHES: &str = "Branches";
const LEAVES: &str = "Leaves";
const RULE: &str = "Rule";

#[rustfmt::skip]
pub const GENES: [Info<usize>; GENE_COUNT] = [
    info((Gene::Stems as usize, "stems"), BRANCHES, ("Stems", "From the same foot."), [1.0, 10.0, 1.0, 1.0]),
    info((Gene::Splay as usize, "splay"), BRANCHES, ("Splay", "How far stems lean out."), [0.0, 1.0, 0.05, 0.1]),
    info((Gene::Thickness as usize, "thickness"), BRANCHES, ("Thickness", "Of a stem, against its length."), [0.01, 0.2, 0.01, 0.09]),
    info((Gene::Taper as usize, "taper"), BRANCHES, ("Taper", "Thickness at the end of a branch, against its start."), [0.2, 1.0, 0.05, 0.6]),
    info((Gene::Levels as usize, "levels"), BRANCHES, ("Levels", "Times that branches fork. Fewer if there would be over 2000 branches."), [0.0, 5.0, 1.0, 3.0]),
    info((Gene::Forks as usize, "forks"), BRANCHES, ("Forks", "Side branches of each branch."), [1.0, 16.0, 1.0, 3.0]),
    info((Gene::Along as usize, "along"), BRANCHES, ("Along", "0 has all forks at the end of a branch, 1 all the way along it."), [0.0, 1.0, 0.05, 0.3]),
    info((Gene::Spread as usize, "spread"), BRANCHES, ("Spread", "0 goes on straight, 1 turns off sideways."), [0.0, 1.0, 0.05, 0.55]),
    info((Gene::Rise as usize, "rise"), BRANCHES, ("Rise", "Bends branches up, or down below 0."), [-0.8, 0.8, 0.05, 0.2]),
    info((Gene::Shrink as usize, "shrink"), BRANCHES, ("Side length", "Of a side branch, against the branch it leaves."), [0.2, 0.95, 0.05, 0.65]),
    info((Gene::Cone as usize, "cone"), BRANCHES, ("Cone", "Side branches get shorter toward the end."), [0.0, 1.0, 0.05, 0.2]),
    info((Gene::Leader as usize, "leader"), BRANCHES, ("Leader", "Length of a branch that goes straight on; 0 is none."), [0.0, 0.95, 0.05, 0.5]),
    info((Gene::Twist as usize, "twist"), BRANCHES, ("Twist", "Turns from one side branch to the next."), [0.05, 0.5, 0.01, 0.38]),
    info((Gene::Order as usize, "order"), BRANCHES, ("Order", "0 is as in nature, 1 has no chance in it."), [0.0, 1.0, 0.05, 0.2]),
    info((Gene::LeafSize as usize, "leaf-size"), LEAVES, ("Leaf clusters", "Their radius, against a stem's length; 0 is none."), [0.0, 0.5, 0.02, 0.2]),
    info((Gene::LeafFlat as usize, "leaf-flat"), LEAVES, ("Cluster height", "Against the width."), [0.2, 1.6, 0.1, 0.8]),
    info((Gene::LeafLevels as usize, "leaf-levels"), LEAVES, ("Leafy levels", "How many of the last levels bear leaves."), [1.0, 3.0, 1.0, 1.0]),
    info((Gene::LeafRough as usize, "leaf-rough"), LEAVES, ("Roughness", "Of the clusters' surface."), [0.0, 0.8, 0.05, 0.3]),
    info((Gene::Shade as usize, "shade"), LEAVES, ("Shade", "Leaves under other leaves wither. Cells hear of them from their children."), [0.0, 1.0, 0.05, 0.3]),
    info((Gene::Green as usize, "green"), LEAVES, ("Green stems", "1 has them in the colour of leaves, as in grass."), [0.0, 1.0, 1.0, 0.0]),
];

#[rustfmt::skip]
pub const KNOBS: [Info<usize>; KNOB_COUNT] = [
    info((Knob::States as usize, "states"), RULE, ("States", "That a cell can have, besides empty."), [1.0, 16.0, 1.0, 6.0]),
    info((Knob::Density as usize, "density"), RULE, ("Density", "Share of the table that is not empty."), [0.2, 0.95, 0.05, 0.6]),
    info((Knob::Solid as usize, "solid"), RULE, ("Solid states", "Share of states that are full, and do not open."), [0.0, 0.6, 0.05, 0.15]),
    info((Knob::Symmetry as usize, "symmetry"), RULE, ("Symmetry", "0 none, 1 mirrored sideways, 2 also across the diagonal, 3 as a cube."), [0.0, 3.0, 1.0, 2.0]),
    info((Knob::Feedback as usize, "feedback"), RULE, ("Feedback", "Share of the table that depends on how many children are filled."), [0.0, 1.0, 0.05, 0.3]),
    info((Knob::Period as usize, "period"), RULE, ("Period", "Levels with tables of their own, before they repeat."), [1.0, 6.0, 1.0, 2.0]),
    info((Knob::Upward as usize, "upward"), RULE, ("Upward", "Lower cells are filled more often than upper ones."), [0.0, 1.0, 0.05, 0.2]),
    info((Knob::Finest as usize, "finest"), RULE, ("Finest level", "Cells do not open below it. Fewer levels make plain blocks."), [3.0, 10.0, 1.0, 6.0]),
    info((Knob::Patches as usize, "patches"), RULE, ("Colour level", "Cells below it have their parent's colour."), [1.0, 6.0, 1.0, 3.0]),
];

const MOST: usize = GENE_COUNT;

/// A number's key, and the least and most that it is drawn as.
pub type Limit = (&'static str, f64, f64);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Recipe {
    pub kind: Kind,
    /// Draws the numbers, and the table of a table rule.
    pub seed: u32,
    /// Another plant of the same kind: the same numbers, other chances.
    pub individual: u32,
    pub form_depth: u8,
    pub steps: u32,
    /// The first of these, as many as the kind has.
    values: [f64; MOST],
}

impl Default for Recipe {
    fn default() -> Self {
        Self::usual(Kind::default())
    }
}

impl Recipe {
    pub const STEPS: u32 = 40;
    pub const FORM_DEPTH: u8 = 5;

    /// With the numbers in the middle of what is likely, instead of drawn.
    pub fn usual(kind: Kind) -> Self {
        let mut values = [0.0; MOST];
        for info in kind.table() {
            values[info.param] = info.default;
        }
        Self {
            kind,
            seed: 0,
            individual: 0,
            form_depth: Self::FORM_DEPTH,
            steps: Self::STEPS,
            values,
        }
    }

    /// All numbers as the seed draws them. `limits` narrow what some are drawn from.
    pub fn from_seed(kind: Kind, seed: u32, limits: &[Limit]) -> Self {
        let mut recipe = Self {
            seed,
            ..Self::usual(kind)
        };
        for info in kind.table() {
            let draw = hash(seed as i32, info.param as i32, 700 + kind as u32);
            let share = draw as f64 / u32::MAX as f64;
            let limit = limits.iter().find(|l| l.0 == info.key);
            let (min, max) = limit.map_or((info.min, info.max), |l| (l.1, l.2));
            recipe.values[info.param] = info.nearest(min + share * (max - min));
        }
        recipe
    }

    pub fn gene(&self, gene: Gene) -> f32 {
        debug_assert_eq!(self.kind, Kind::Branching);
        self.values[gene as usize] as f32
    }

    pub fn knob(&self, knob: Knob) -> f32 {
        debug_assert_eq!(self.kind, Kind::Table);
        self.values[knob as usize] as f32
    }

    pub fn get(&self, key: &str) -> Option<f64> {
        let info = self.kind.table().iter().find(|i| i.key == key)?;
        Some(self.values[info.param])
    }

    /// Set a number to the nearest allowed value.
    pub fn set(&mut self, key: &str, value: f64) -> Result<(), String> {
        let info = self.kind.table().iter().find(|i| i.key == key);
        let info = info.ok_or_else(|| format!("no {key} in a {} rule", self.kind.name()))?;
        if !(info.min..=info.max).contains(&value) {
            return Err(format!("{key} must be {} to {}", info.min, info.max));
        }
        self.values[info.param] = info.nearest(value);
        Ok(())
    }

    /// Ready to grow, step by step.
    pub fn plant(&self) -> Box<dyn Grows> {
        match self.kind {
            Kind::Branching => Box::new(Form::new(Branching::new(self), self.form_depth)),
            Kind::Table => Box::new(Form::new(Table::new(self), self.form_depth)),
        }
    }

    /// After all its steps.
    pub fn grow(&self) -> Box<dyn Grows> {
        let mut form = self.plant();
        form.run(self.steps);
        form
    }
}

/// Both kinds and their numbers for a user interface, as JSON.
pub fn json() -> String {
    let kinds = Kind::ALL.map(|kind| {
        let numbers: Vec<_> = kind.table().iter().map(|i| i.json(i.group)).collect();
        format!(
            "{{\"kind\":{:?},\"numbers\":[{}]}}",
            kind.name(),
            numbers.join(",")
        )
    });
    format!("[{}]", kinds.join(","))
}
