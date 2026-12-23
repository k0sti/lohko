//! A rule that knows nothing of plants: a cell has one of a few states, and a table
//! filled at random gives it from the parent's state, the cell's octant and depth,
//! and how many of its children were filled.

use super::{
    Cell, Input, Look, OTHER, PALETTE, Rule, chance,
    recipe::{Knob, Recipe},
};
use crate::landscape::hash;

pub struct Table {
    seed: u32,
    individual: u32,
    states: u32,
    density: f32,
    solid: f32,
    symmetry: u32,
    feedback: f32,
    period: u32,
    upward: f32,
    finest: u8,
    patches: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// 0 is empty.
    state: u8,
    /// State of the coarser cell that gives the colour.
    color: u8,
}

const START: State = State { state: 1, color: 1 };
const EMPTY: State = State { state: 0, color: 0 };

impl Table {
    pub fn new(recipe: &Recipe) -> Self {
        let knob = |k| recipe.knob(k);
        Self {
            seed: recipe.seed,
            individual: recipe.individual,
            states: knob(Knob::States) as u32,
            density: knob(Knob::Density),
            solid: knob(Knob::Solid),
            symmetry: knob(Knob::Symmetry) as u32,
            feedback: knob(Knob::Feedback),
            period: knob(Knob::Period) as u32,
            upward: knob(Knob::Upward),
            finest: knob(Knob::Finest) as u8,
            patches: knob(Knob::Patches) as u8,
        }
    }

    /// The octant of the cell that this one mirrors.
    fn octant(&self, cell: Cell) -> u32 {
        let last = (1u32 << cell.depth) - 1;
        // Distance from the middle of the cube, outwards.
        let fold = |v: u32| if v > last / 2 { v } else { last - v };
        let mut at = cell.at;
        if self.symmetry >= 1 {
            at = [fold(at[0]), at[1], fold(at[2])];
        }
        if self.symmetry == 2 && at[0] < at[2] {
            at.swap(0, 2);
        }
        if self.symmetry == 3 {
            at[1] = fold(at[1]);
            at.sort_unstable();
        }
        (0..3).map(|a| (at[a] & 1) << a).sum()
    }

    fn is_solid(&self, state: u8) -> bool {
        // One stays open, or most tables would end at once.
        state > 1 && chance(hash(state as i32, 1, self.seed), 11) < self.solid
    }
}

impl Rule for Table {
    type Value = State;

    fn next(
        &self,
        Input {
            parent,
            children,
            cell,
            ..
        }: Input<State>,
    ) -> State {
        let Some(parent) = parent else {
            return START;
        };
        if parent.state == 0 {
            return EMPTY;
        }
        let octant = self.octant(cell);
        let level = cell.depth as u32 % self.period;
        let entry = hash(
            (parent.state as u32 | octant << 8 | level << 16) as i32,
            self.individual as i32,
            self.seed.wrapping_add(1),
        );
        // Quarters of the children that are filled, for the entries that care.
        let heard = children.filter(|_| chance(entry, 1) < self.feedback);
        let filled = heard.map_or(0, |c| {
            1 + c.iter().filter(|s| s.state > 0).count() as u32 / 3
        });
        let up = self.symmetry < 3 && octant >> 1 & 1 == 1;
        let lean = if self.symmetry == 3 {
            0.0
        } else if up {
            -self.upward
        } else {
            self.upward
        };
        if chance(entry, 2 + filled) >= self.density + 0.4 * lean {
            return EMPTY;
        }
        let state = 1 + (chance(entry, 20 + filled) * self.states as f32) as u8;
        let color = if cell.depth <= self.patches {
            state
        } else {
            parent.color
        };
        State { state, color }
    }

    fn look(&self, value: &State, cell: Cell) -> Look {
        if value.state == 0 {
            return Look::Empty;
        }
        let colors = PALETTE.len() as u32 - OTHER as u32;
        let color = hash(value.color as i32, 0, self.seed) % colors;
        let material = OTHER + color as u16;
        if cell.depth >= self.finest || self.is_solid(value.state) {
            Look::Full(material)
        } else {
            Look::Open(Some(material))
        }
    }
}
