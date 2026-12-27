//! One form to look at while it grows. Cells are made as finely as they can be seen, a
//! few at a time, so that whoever draws it is never held up for long.

#[cfg(not(target_arch = "wasm32"))]
use std::collections::HashMap;

use glam::Vec3;
use lohko::{Link, Octree, Symmetry};

use super::{
    Cell, Grows, Refined,
    recipe::Recipe,
    search::{DEPTH, Measures},
};
use crate::now_ms;

/// The cube is made in parts, two to this along each side.
const PARTS: u8 = 3;
/// Forms grow on where cells are smaller than those of this depth.
const FINE: u8 = 6;
/// Parts that are made before looking at the time again.
#[cfg(not(target_arch = "wasm32"))]
const AT_ONCE: usize = 32;
#[cfg(target_arch = "wasm32")]
const AT_ONCE: usize = 1;
/// Nodes that may be left over from parts that are no longer shown.
const LEFT_OVER: usize = 500_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    Paused,
    /// Step after step, each of them shown.
    Steady,
    /// To the end, and then shown.
    Fast,
}

pub struct Local {
    recipe: Recipe,
    form: Box<dyn Grows>,
    pub pace: Pace,
    /// Nothing changes any more.
    settled: bool,
    /// Once it has all its steps.
    measures: Option<Measures>,
    last_step: f64,
    /// The form has changed since `parts` were made.
    changed: bool,
    /// It may have finer growth to do.
    coarse: bool,
    /// Eye, detail and depth that were last asked for.
    seen: (Vec3, f32, u8),
    level: u8,
    smooth: bool,
    parts: Vec<Part>,
    tree: Octree,
    root: Link,
    /// Nodes when the tree was last made from nothing.
    clean: Option<usize>,
}

#[derive(Clone, Copy)]
struct Part {
    /// How deep its cells go, and should.
    is: Option<u8>,
    wanted: u8,
    link: Link,
}

impl Local {
    pub fn new(recipe: Recipe) -> Self {
        Self {
            recipe,
            form: recipe.plant(),
            pace: Pace::Fast,
            settled: false,
            measures: None,
            last_step: 0.0,
            changed: true,
            coarse: true,
            seen: (Vec3::ZERO, 0.0, 0),
            level: 0,
            smooth: false,
            parts: Vec::new(),
            tree: Octree::new(Symmetry::None),
            root: Link::EMPTY,
            clean: None,
        }
    }

    pub fn recipe(&self) -> Recipe {
        self.recipe
    }

    /// Back to a single cell. What was grown is shown until something else is.
    pub fn reset(&mut self) {
        self.form = self.recipe.plant();
        (self.settled, self.measures) = (false, None);
        (self.changed, self.pace, self.coarse) = (true, Pace::Paused, true);
    }

    /// One step, also past the last.
    pub fn step(&mut self) {
        self.pace = Pace::Paused;
        self.settled = !self.form.step();
        (self.changed, self.coarse) = (true, true);
        self.measure();
    }

    /// Has it got all its steps?
    pub fn grown(&self) -> bool {
        self.settled || self.form.steps() >= self.recipe.steps
    }

    fn measure(&mut self) {
        self.measures = self.grown().then(|| Measures::of(&self.form.grid(DEPTH)));
    }

    pub fn tree(&self) -> (&Octree, Link) {
        (&self.tree, self.root)
    }

    /// Does the tree show the form as it is, with the cells that were asked for?
    pub fn complete(&self) -> bool {
        self.pace != Pace::Fast
            && !self.changed
            && !(self.coarse && self.grown())
            && self.parts.iter().all(|p| p.is == Some(p.wanted))
    }

    /// Ask for cells down to `depth`, split when nearer to the eye than `detail` times
    /// their size, or all with 0. `smooth` ones have a surface.
    pub fn aim(&mut self, eye: Vec3, detail: f32, depth: u8, smooth: bool) {
        let level = PARTS.min(depth);
        if (level, smooth) != (self.level, self.smooth) || self.parts.is_empty() {
            (self.level, self.smooth) = (level, smooth);
            let part = Part {
                is: None,
                wanted: level,
                link: Link::EMPTY,
            };
            self.parts = vec![part; 1 << (3 * level)];
        }
        let size = |level: u8| 1.0 / (1u32 << level) as f32;
        for (i, part) in self.parts.iter_mut().enumerate() {
            let low = Vec3::from_array(place(i, level).map(|v| v as f32)) * size(level);
            let away = eye.distance(eye.clamp(low, low + size(level)));
            let splits = |d: u8| detail <= 0.0 || away < detail * size(d);
            part.wanted = (level..depth).find(|&d| !splits(d)).unwrap_or(depth);
        }
        self.seen = (eye, detail, depth);
        self.coarse = true;
    }

    /// Grow and make parts for about `budget_ms`. True when the tree has changed, and
    /// is complete.
    pub fn work(&mut self, budget_ms: f64) -> bool {
        let start = now_ms();
        let late = || now_ms() - start > budget_ms;
        let endless = budget_ms.is_infinite();
        while self.pace != Pace::Paused && !self.grown() {
            if self.pace == Pace::Steady && !endless {
                // Each step is shown for a moment, once its parts are made.
                if !self.complete() || now_ms() - self.last_step < 120.0 {
                    break;
                }
                self.last_step = now_ms();
            }
            self.settled = !self.form.step();
            self.changed = true;
            if self.grown() {
                self.measure();
            }
            if late() {
                break;
            }
        }
        if self.grown() && self.pace != Pace::Paused {
            self.pace = Pace::Paused;
        }
        if self.pace == Pace::Fast {
            return false;
        }

        if self.coarse && self.grown() {
            // Where cells are finer than those that the form was grown in.
            let (eye, detail, depth) = self.seen;
            self.form.want(&|low, size| {
                let away = eye.distance(eye.clamp(low, low + size));
                depth > FINE && (detail <= 0.0 || away < detail / (1u32 << FINE) as f32)
            });
        }
        while self.coarse && self.grown() {
            match self.form.refine() {
                Refined::Done => self.coarse = false,
                Refined::Working => {}
                Refined::Changed([low, high]) => {
                    let size = 1.0 / (1u32 << self.level) as f32;
                    for (i, part) in self.parts.iter_mut().enumerate() {
                        let at = Vec3::from_array(place(i, self.level).map(|v| v as f32)) * size;
                        if at.cmplt(high).all() && (at + size).cmpgt(low).all() {
                            part.is = None;
                        }
                    }
                }
            }
            // Parts are made once for all that has grown, not for each.
            if self.coarse && late() {
                return false;
            }
        }

        let left_over = |clean: usize| self.tree.len() > 2 * clean + LEFT_OVER;
        if self.changed || self.clean.is_some_and(left_over) {
            self.tree = Octree::new(Symmetry::None);
            self.parts.iter_mut().for_each(|p| p.is = None);
            (self.changed, self.clean) = (false, None);
        }
        let mut made = false;
        loop {
            let missing = self.parts.iter().enumerate();
            let missing = missing.filter(|(_, p)| p.is != Some(p.wanted));
            let some: Vec<_> = missing.map(|(i, p)| (i, p.wanted)).take(AT_ONCE).collect();
            if some.is_empty() {
                break;
            }
            if made && late() {
                return false;
            }
            self.make(some);
            made = true;
        }
        if !made {
            return false;
        }
        self.root = self.join(Cell::ROOT);
        self.clean = self.clean.or(Some(self.tree.len()));
        true
    }

    /// These parts, each down to a depth.
    #[cfg(target_arch = "wasm32")]
    fn make(&mut self, parts: Vec<(usize, u8)>) {
        for (i, depth) in parts {
            let at = place(i, self.level);
            let cell = Cell {
                depth: self.level,
                at,
            };
            let link = self.form.part(cell, depth, self.smooth, &mut self.tree);
            (self.parts[i].is, self.parts[i].link) = (Some(depth), link);
        }
    }

    /// The same on threads, each part in an octree of its own first.
    #[cfg(not(target_arch = "wasm32"))]
    fn make(&mut self, parts: Vec<(usize, u8)>) {
        let (form, level, smooth) = (&*self.form, self.level, self.smooth);
        let made = super::each(parts, |(i, depth)| {
            let mut tree = Octree::new(Symmetry::None);
            let at = place(i, level);
            let link = form.part(Cell { depth: level, at }, depth, smooth, &mut tree);
            (i, depth, tree, link)
        });
        for (i, depth, tree, link) in made {
            let link = self.tree.copy(&tree, link, &mut HashMap::new());
            let link = link.expect("no part of a form contains itself");
            (self.parts[i].is, self.parts[i].link) = (Some(depth), link);
        }
    }

    fn join(&mut self, cell: Cell) -> Link {
        if cell.depth == self.level {
            let [x, y, z] = cell.at.map(|v| v as usize);
            return self.parts[(z << self.level | y) << self.level | x].link;
        }
        let children = std::array::from_fn(|i| self.join(cell.child(i)));
        self.tree.branch(children)
    }

    /// For people, with ` | ` between parts.
    pub fn status(&self) -> String {
        let state = match (self.settled, self.pace) {
            (true, _) => ", settled",
            (_, Pace::Paused) => "",
            _ => ", growing",
        };
        let score = self.measures.map_or("not grown yet".into(), |m| {
            format!("score {:.2}", self.recipe.score(&m))
        });
        format!(
            "{} | step {} of {}{state} | {} cells hear their children | {score}",
            self.recipe.text(),
            self.form.steps(),
            self.recipe.steps,
            self.form.cells(),
        )
    }
}

fn place(part: usize, level: u8) -> [u32; 3] {
    let last = (1 << level) - 1;
    [0, 1, 2].map(|a| (part >> (a * level) & last) as u32)
}
