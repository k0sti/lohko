//! What a form grows from: a kind of rule, a seed, and numbers that the seed draws
//! but anyone may change. The panels and scripts take them from the tables here.

use super::{
    Form, Grows,
    branching::Branching,
    living::{Living, Surroundings},
    rules::Rule,
    search::{Measures, PRESETS, Wanted},
    species,
    table::Table,
    tiered::Tiered,
};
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
    /// Buds grow towards light and through what they find around them.
    Living,
}

impl Kind {
    pub const ALL: [Self; 3] = [Self::Branching, Self::Table, Self::Living];

    pub fn name(self) -> &'static str {
        ["branching", "table", "living"][self as usize]
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == name)
    }

    /// Its numbers, in the order of [`Gene`], [`Knob`] or [`Habit`].
    pub fn table(self) -> &'static [Info<usize>] {
        match self {
            Self::Branching => &GENES,
            Self::Table => &KNOBS,
            Self::Living => &HABITS,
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

/// Numbers of the living rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Habit {
    Years,
    Stride,
    Vigour,
    Leading,
    Angle,
    Rise,
    Seek,
    Wander,
    Clear,
    Shed,
    Twig,
    LeafSize,
    LeafFlat,
    LeafYears,
    LeafRough,
    Shade,
    Soil,
    Roots,
    Cling,
    Clumps,
    LimbLeading,
    LeadUntil,
    TwigAngle,
    LimbRise,
    TwigRise,
    LimbLength,
    TwigLength,
    Straight,
    Sag,
    Stems,
    Splay,
}

const GENE_COUNT: usize = Gene::Green as usize + 1;
const KNOB_COUNT: usize = Knob::Patches as usize + 1;
const HABIT_COUNT: usize = Habit::Splay as usize + 1;
const BRANCHES: &str = "Branches";
const LEAVES: &str = "Leaves";
const RULE: &str = "Rule";
const GROWTH: &str = "Growth";
const AROUND: &str = "Surroundings";
const PARTS: &str = "Trunk, limbs and twigs";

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

#[rustfmt::skip]
pub const HABITS: [Info<usize>; HABIT_COUNT] = [
    info((Habit::Years as usize, "years"), GROWTH, ("Years", "Times that buds grow, once they all know their light."), [4.0, 20.0, 1.0, 13.0]),
    info((Habit::Stride as usize, "stride"), GROWTH, ("Stride", "What a bud grows in a year, against the cube."), [0.03, 0.12, 0.005, 0.045]),
    info((Habit::Vigour as usize, "vigour"), GROWTH, ("Vigour", "That the plant gets for the light on a bud. A bud grows with 1."), [0.6, 4.0, 0.1, 2.0]),
    info((Habit::Leading as usize, "leading"), BRANCHES, ("Leading", "Share of vigour that goes straight on in the trunk. Much makes it tall, little makes a broad crown."), [0.3, 0.8, 0.01, 0.54]),
    info((Habit::Angle as usize, "angle"), BRANCHES, ("Angle", "0 has limbs go on as the trunk does, 1 turns them off sideways."), [0.2, 1.0, 0.05, 0.65]),
    info((Habit::Rise as usize, "rise"), BRANCHES, ("Rise", "Bends the trunk up, or down below 0."), [-0.4, 0.6, 0.02, 0.12]),
    info((Habit::Seek as usize, "seek"), BRANCHES, ("Seek light", "How much buds turn to where there is less shade."), [0.0, 1.0, 0.05, 0.4]),
    info((Habit::Wander as usize, "wander"), BRANCHES, ("Wander", "Turns by chance."), [0.0, 0.6, 0.02, 0.24]),
    info((Habit::Clear as usize, "clear"), BRANCHES, ("Clear trunk", "No side branches below this height above the ground."), [0.0, 0.5, 0.02, 0.16]),
    info((Habit::Shed as usize, "shed"), BRANCHES, ("Shed", "Branches with less light than this for their size die."), [0.0, 0.6, 0.02, 0.2]),
    info((Habit::Twig as usize, "twig"), BRANCHES, ("Twigs", "Radius of the thinnest. The rest is as thick as all that it bears."), [0.002, 0.015, 0.001, 0.005]),
    info((Habit::LeafSize as usize, "leaf-size"), LEAVES, ("Leaf clusters", "Their radius; 0 is none."), [0.0, 0.2, 0.005, 0.075]),
    info((Habit::LeafFlat as usize, "leaf-flat"), LEAVES, ("Cluster height", "Against the width."), [0.2, 1.6, 0.1, 0.8]),
    info((Habit::LeafYears as usize, "leaf-years"), LEAVES, ("Leafy years", "How many years of growth bear leaves."), [1.0, 6.0, 1.0, 2.0]),
    info((Habit::LeafRough as usize, "leaf-rough"), LEAVES, ("Roughness", "Of the clusters' surface."), [0.0, 0.8, 0.05, 0.45]),
    info((Habit::Shade as usize, "shade"), LEAVES, ("Shade", "How much leaves above take from a bud, and wither leaves."), [0.0, 2.0, 0.05, 0.8]),
    info((Habit::Soil as usize, "soil"), AROUND, ("Soil", "Height of the ground in the cube, if nothing else is around; 0 leaves out roots."), [0.0, 0.4, 0.02, 0.22]),
    info((Habit::Roots as usize, "roots"), AROUND, ("Roots", "Vigour of roots, against that of the crown."), [0.0, 1.0, 0.05, 0.2]),
    info((Habit::Cling as usize, "cling"), AROUND, ("Cling", "How much shoots follow rock and other solid things, as ivy does."), [0.0, 2.0, 0.1, 0.0]),
    info((Habit::Clumps as usize, "clumps"), LEAVES, ("Clumps", "Years that each leafy end grows on, in finer cells, when seen from close; 0 is none."), [0.0, 9.0, 1.0, 0.0]),
    info((Habit::LimbLeading as usize, "limb-leading"), PARTS, ("Limbs leading", "As with the trunk. Much makes long limbs, little makes bushy ones."), [0.3, 0.8, 0.01, 0.54]),
    info((Habit::LeadUntil as usize, "lead-until"), PARTS, ("Trunk leads until", "Share of its years. After it, the trunk gives way to a spreading crown."), [0.0, 1.0, 0.05, 1.0]),
    info((Habit::TwigAngle as usize, "twig-angle"), PARTS, ("Twig angle", "At which twigs leave limbs."), [0.2, 1.0, 0.05, 0.65]),
    info((Habit::LimbRise as usize, "limb-rise"), PARTS, ("Limbs rise", "Bends limbs up, or down below 0."), [-1.0, 1.0, 0.05, 0.1]),
    info((Habit::TwigRise as usize, "twig-rise"), PARTS, ("Twigs rise", "Bends twigs up, or down below 0, as a willow's."), [-1.0, 1.0, 0.05, 0.1]),
    info((Habit::LimbLength as usize, "limb-length"), PARTS, ("Limb length", "What limbs grow in a year, against the trunk."), [0.3, 1.5, 0.05, 1.0]),
    info((Habit::TwigLength as usize, "twig-length"), PARTS, ("Twig length", "What twigs grow in a year, against the trunk."), [0.3, 1.5, 0.05, 1.0]),
    info((Habit::Straight as usize, "straight"), PARTS, ("Straight trunk", "1 has it neither wander nor turn to the light."), [0.0, 1.0, 0.05, 0.0]),
    info((Habit::Sag as usize, "sag"), PARTS, ("Sag", "How far limbs go down under what they bear."), [0.0, 1.0, 0.05, 0.0]),
    info((Habit::Stems as usize, "stems"), PARTS, ("Stems", "From the same foot."), [1.0, 6.0, 1.0, 1.0]),
    info((Habit::Splay as usize, "splay"), PARTS, ("Splay", "How far stems lean out."), [0.0, 1.0, 0.05, 0.0]),
];

/// Numbers that all kinds have, and no seed draws.
#[rustfmt::skip]
pub const COMMON: [Info<usize>; 3] = [
    info((0, "individual"), GROWTH, ("Individual", "Another plant of the same kind: the same numbers, other chances."), [0.0, 999.0, 1.0, 0.0]),
    info((1, "steps"), GROWTH, ("Steps", "It grows for this many, or until nothing changes."), [0.0, 200.0, 1.0, Recipe::STEPS as f64]),
    info((2, "form-depth"), GROWTH, ("Form depth", "Children are heard down to this level. Cells below it only listen, and do not change the shape."), [3.0, 6.0, 1.0, Recipe::FORM_DEPTH as f64]),
];

/// What seeds can be drawn as: something that is looked for, or anything that a kind of
/// rule can make.
pub const LIKES: [&str; 20] = [
    "oak",
    "birch",
    "willow",
    "poplar",
    "pine",
    "spruce",
    "acacia",
    "maple",
    "bonsai",
    "dead",
    "shrub",
    "cedar",
    "tree",
    "conifer",
    "bush",
    "grass",
    "artificial",
    "branching",
    "table",
    "living",
];

const MOST: usize = HABIT_COUNT;

/// A number's key, and the least and most that it is drawn as.
pub type Limit = (&'static str, f64, f64);

/// Where a number of a recipe is from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Origin {
    /// What it was before anyone changed it.
    pub drawn: f64,
    /// Between what the seed draws it. None if it is the same with all seeds.
    pub limits: Option<[f64; 2]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Recipe {
    pub kind: Kind,
    /// One of [`LIKES`].
    pub like: &'static str,
    /// Draws the numbers, and the table of a table rule.
    pub seed: u32,
    /// Another plant of the same kind: the same numbers, other chances.
    pub individual: u32,
    pub form_depth: u8,
    pub steps: u32,
    /// The first of these, as many as the kind has.
    pub(super) values: [f64; MOST],
}

impl Default for Recipe {
    fn default() -> Self {
        let (_, wanted, seed) = PRESETS[0];
        wanted.recipe(seed)
    }
}

impl Recipe {
    pub const STEPS: u32 = 40;
    /// Of the living rule, where a year takes several: news go up a level per step.
    pub const LIVING_STEPS: u32 = 160;
    pub const FORM_DEPTH: u8 = 5;

    /// With the numbers in the middle of what is likely, instead of drawn.
    pub fn usual(kind: Kind) -> Self {
        let mut values = [0.0; MOST];
        for info in kind.table() {
            values[info.param] = info.default;
        }
        Self {
            kind,
            like: kind.name(),
            seed: 0,
            individual: 0,
            form_depth: Self::FORM_DEPTH,
            steps: match kind {
                Kind::Living => Self::LIVING_STEPS,
                _ => Self::STEPS,
            },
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

    /// Take some numbers from another one, whose numbers are drawn from all that there are, to
    /// between their limits.
    pub(super) fn draw(&mut self, from: &Self, limits: &[Limit]) {
        for (key, min, max) in limits {
            let info = self.kind.table().iter().find(|i| i.key == *key);
            let info = info.expect("a number of the rule");
            let share = (from.values[info.param] - info.min) / (info.max - info.min);
            self.values[info.param] = info.nearest(min + share * (max - min));
        }
    }

    /// By one of [`LIKES`].
    pub fn drawn(like: &str, seed: u32) -> Option<Self> {
        match Wanted::from_name(like) {
            Some(wanted) => Some(wanted.recipe(seed)),
            None if species::limits(like).is_some() => species::recipe(like, seed),
            None => Some(Self::from_seed(Kind::from_name(like)?, seed, &[])),
        }
    }

    /// As one word: `LIKE:SEED`, then `,KEY=VALUE` for all that the seed did not draw.
    pub fn text(&self) -> String {
        let drawn = Self::drawn(self.like, self.seed).expect("one of the likes");
        let mut text = format!("{}:{}", self.like, self.seed);
        for key in self.numbers().map(|i| i.key) {
            let value = self.get(key).expect("its own number");
            if Some(value) != drawn.get(key) {
                text += &format!(",{key}={}", (value * 1e3).round() / 1e3);
            }
        }
        text
    }

    /// The other way around.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut words = text.split(',');
        let first = words.next().unwrap_or_default();
        let (like, seed) = first.split_once(':').ok_or("a form is LIKE:SEED")?;
        let number = |v: &str| v.parse::<f64>().map_err(|e| format!("{v}: {e}"));
        let seed = seed.parse().map_err(|e| format!("seed {seed}: {e}"))?;
        let mut recipe = Self::drawn(like, seed)
            .ok_or_else(|| format!("no {like}: try {}", LIKES.join(", ")))?;
        for word in words {
            let (key, value) = word.split_once('=').ok_or("changes are KEY=VALUE")?;
            recipe.set(key, number(value)?)?;
        }
        Ok(recipe)
    }

    /// All that can be set.
    pub fn numbers(&self) -> impl Iterator<Item = &'static Info<usize>> {
        COMMON.iter().chain(self.kind.table())
    }

    pub fn origin(&self, key: &str) -> Option<Origin> {
        let info = self.numbers().find(|i| i.key == key)?;
        let drawn = Self::drawn(self.like, self.seed)?.get(key)?;
        let all = Some([info.min, info.max]);
        let limits = if COMMON.iter().any(|i| i.key == key) {
            None
        } else if let Some(wanted) = Wanted::from_name(self.like) {
            let own = wanted.limits().iter().find(|l| l.0 == key);
            own.map(|l| [l.1, l.2]).or(all)
        } else if species::limits(self.like).is_some() {
            species::drawn_between(self.like, key)
        } else {
            all
        };
        Some(Origin { drawn, limits })
    }

    /// Where its numbers are from, in a sentence.
    pub fn says(&self) -> String {
        let (mut drawn, mut changed) = (0, 0);
        for key in self.numbers().map(|i| i.key) {
            let origin = self.origin(key).expect("its own number");
            drawn += origin.limits.is_some() as u32;
            changed += (self.get(key) != Some(origin.drawn)) as u32;
        }
        let changed = match changed {
            0 => "none is changed".into(),
            1 => "1 is changed".into(),
            n => format!("{n} are changed"),
        };
        format!(
            "Seed {} draws {drawn} numbers from those of \"{}\", and {changed}.",
            self.seed, self.like
        )
    }

    /// For the web page, as JSON: the sentence, and for each number its value, what it was
    /// drawn as and between what.
    pub fn origins(&self) -> String {
        let numbers: Vec<_> = self
            .numbers()
            .map(|i| {
                let Origin { drawn, limits } = self.origin(i.key).expect("its own number");
                let limits = limits.map_or("null".into(), |l| format!("{l:?}"));
                let value = self.get(i.key).expect("its own number");
                format!("{:?}:[{value},{drawn},{limits}]", i.key)
            })
            .collect();
        format!(
            "{{\"says\":{:?},\"numbers\":{{{}}}}}",
            self.says(),
            numbers.join(",")
        )
    }

    /// How much a form is like what it was drawn as. Without limits, the best of what
    /// the kind is searched for.
    pub fn score(&self, measures: &Measures) -> f32 {
        let wanted = Wanted::from_name(self.like);
        let any = Wanted::ALL.into_iter().filter(|w| match wanted {
            Some(wanted) => *w == wanted,
            None => w.kind() == self.kind,
        });
        any.map(|w| measures.score(w)).fold(0.0, f32::max)
    }

    pub fn gene(&self, gene: Gene) -> f32 {
        debug_assert_eq!(self.kind, Kind::Branching);
        self.values[gene as usize] as f32
    }

    pub fn knob(&self, knob: Knob) -> f32 {
        debug_assert_eq!(self.kind, Kind::Table);
        self.values[knob as usize] as f32
    }

    pub fn habit(&self, habit: Habit) -> f32 {
        debug_assert_eq!(self.kind, Kind::Living);
        self.values[habit as usize] as f32
    }

    pub fn get(&self, key: &str) -> Option<f64> {
        let info = self.numbers().find(|i| i.key == key)?;
        Some(match key {
            "individual" => self.individual as f64,
            "steps" => self.steps as f64,
            "form-depth" => self.form_depth as f64,
            _ => self.values[info.param],
        })
    }

    /// Set a number to the nearest allowed value.
    pub fn set(&mut self, key: &str, value: f64) -> Result<(), String> {
        let info = self.numbers().find(|i| i.key == key);
        let info = info.ok_or_else(|| format!("no {key} in a {} rule", self.kind.name()))?;
        if !(info.min..=info.max).contains(&value) {
            return Err(format!("{key} must be {} to {}", info.min, info.max));
        }
        let value = info.nearest(value);
        match key {
            "individual" => self.individual = value as u32,
            "steps" => self.steps = value as u32,
            "form-depth" => self.form_depth = value as u8,
            _ => self.values[info.param] = value,
        }
        Ok(())
    }

    /// Height of the ground that it grows in.
    pub fn ground(&self) -> f32 {
        match self.kind {
            Kind::Living => self.habit(Habit::Soil),
            _ => 0.0,
        }
    }

    /// Ready to grow, step by step.
    pub fn plant(&self) -> Box<dyn Grows> {
        match self.kind {
            Kind::Branching => Box::new(Form::new(Branching::new(self), self.form_depth)),
            Kind::Table => Box::new(Form::new(Table::new(self), self.form_depth)),
            Kind::Living => self.living(None),
        }
    }

    fn living(&self, around: Option<Surroundings>) -> Box<dyn Grows> {
        let form = Form::new(Living::new(self, around), self.form_depth);
        if self.habit(Habit::Clumps) > 0.0 {
            Box::new(Tiered::new(form))
        } else {
            Box::new(form)
        }
    }

    /// Ready to grow among other things, which only the living rule heeds.
    pub fn plant_in(&self, around: Surroundings) -> Box<dyn Grows> {
        match self.kind {
            Kind::Living => self.living(Some(around)),
            _ => self.plant(),
        }
    }

    /// After all its steps.
    pub fn grow(&self) -> Box<dyn Grows> {
        let mut form = self.plant();
        form.run(self.steps);
        form
    }
}

/// What a user interface needs, as JSON: likes with their kind, numbers and steps of each
/// kind, and presets with their text.
pub fn json() -> String {
    let likes = LIKES.map(|like| {
        let kind = Recipe::drawn(like, 0).expect("one of the likes").kind;
        format!("[{like:?},{:?}]", kind.name())
    });
    let numbers = Kind::ALL.map(|kind| {
        let all = COMMON.iter().chain(kind.table());
        let numbers: Vec<_> = all.map(|i| i.json(i.group)).collect();
        format!("{:?}:[{}]", kind.name(), numbers.join(","))
    });
    let rules = Kind::ALL.map(|kind| {
        let Rule { says, file, steps } = kind.rule();
        let steps: Vec<_> = steps
            .iter()
            .map(|s| {
                format!(
                    "{{\"by\":{:?},\"title\":{:?},\"formula\":{:?},\"says\":{:?}}}",
                    s.by, s.title, s.formula, s.says
                )
            })
            .collect();
        format!(
            "{:?}:{{\"says\":{says:?},\"file\":{file:?},\"steps\":[{}]}}",
            kind.name(),
            steps.join(",")
        )
    });
    let presets =
        PRESETS.map(|(name, wanted, seed)| format!("[{name:?},{:?}]", wanted.recipe(seed).text()));
    format!(
        "{{\"likes\":[{}],\"numbers\":{{{}}},\"rules\":{{{}}},\"presets\":[{}]}}",
        likes.join(","),
        numbers.join(","),
        rules.join(","),
        presets.join(",")
    )
}
