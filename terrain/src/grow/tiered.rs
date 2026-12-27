//! Plants that go on growing where somebody looks closely. The limbs grow first, in large
//! cells, and each leafy end stands for all that would grow there. From close, that grows
//! as a form of its own, in a small cube on the cells of the large one, and is shown
//! instead of the leaves.
//!
//! The limbs never change, and a clump depends only on them. So it does not matter from where
//! or in which order one looks, and what is left behind comes back as it was.

use glam::Vec3;
use lohko::{Link, Node, Octree, Paste};

use super::{
    Cell, DEEPEST, Form, Grid, Grows, Refined,
    living::{CLUMP_DEPTH, CORNERS, Clump, Living},
    recipe::Recipe,
};

struct Place {
    id: usize,
    level: u8,
    corner: [u32; 3],
    /// Kept once it has begun.
    form: Form<Living>,
    grown: bool,
    wanted: bool,
    shown: bool,
}

impl Place {
    fn new(clump: Clump) -> Self {
        Self {
            id: clump.id,
            level: clump.level,
            corner: clump.corner,
            form: Form::new(clump.rule, CLUMP_DEPTH),
            grown: false,
            wanted: false,
            shown: false,
        }
    }

    /// One step. True when it is grown.
    fn go_on(&mut self) -> bool {
        self.grown = !self.form.step() || self.form.steps() >= Recipe::LIVING_STEPS;
        self.grown
    }

    fn low(&self) -> Vec3 {
        Vec3::from_array(self.corner.map(|v| v as f32)) / (1u32 << CORNERS) as f32
    }

    /// Does its cube reach into a cell?
    fn touches(&self, cell: Cell) -> bool {
        let wide = 1 << (CORNERS - cell.depth);
        let size = 1 << (CORNERS - self.level);
        (0..3).all(|a| {
            let low = cell.at[a] * wide;
            low < self.corner[a] + size && self.corner[a] < low + wide
        })
    }

    fn size(&self) -> f32 {
        1.0 / (1u32 << self.level) as f32
    }
}

pub struct Tiered {
    limbs: Form<Living>,
    /// None until the limbs are done.
    places: Option<Vec<Place>>,
}

impl Tiered {
    pub fn new(limbs: Form<Living>) -> Self {
        Self {
            limbs,
            places: None,
        }
    }

    fn places(&mut self) -> &mut Vec<Place> {
        let limbs = &self.limbs;
        self.places
            .get_or_insert_with(|| Living::nests(limbs).into_iter().map(Place::new).collect())
    }

    fn shown(&self) -> impl DoubleEndedIterator<Item = &Place> {
        self.places.iter().flatten().filter(|p| p.shown)
    }
}

impl Grows for Tiered {
    fn step(&mut self) -> bool {
        let more = self.limbs.step();
        if more {
            // They are of a younger plant.
            self.places = None;
            self.limbs.rule.hidden.clear();
        }
        more
    }

    fn run(&mut self, steps: u32) -> bool {
        (0..steps).any(|_| !self.step())
    }

    fn steps(&self) -> u32 {
        self.limbs.steps()
    }

    fn cells(&self) -> usize {
        let begun = self.places.iter().flatten();
        self.limbs.len() + begun.map(|p| p.form.len()).sum::<usize>()
    }

    fn part(&self, cell: Cell, depth: u8, smooth: bool, tree: &mut Octree) -> Link {
        let limbs = self.limbs.part(cell, depth, smooth, tree);
        let shown: Vec<&Place> = self.shown().collect();
        join(limbs, &shown, cell, (depth, smooth), tree)
    }

    fn grid(&self, depth: u8) -> Grid {
        let mut grid = self.limbs.grid(depth);
        // Those that come later are above others, as in the octree.
        for place in self.shown().rev() {
            // Not coarser than its corner can be told.
            let depth = depth.max(CORNERS);
            let clump = place.form.grid(depth - place.level);
            for (at, material) in clump.filled() {
                let corner = place.corner.map(|v| (v as usize) << (depth - CORNERS));
                let at = [0, 1, 2].map(|a| (corner[a] + at[a]) >> (depth - grid.depth));
                grid.add(at, material);
            }
        }
        grid
    }

    fn want(&mut self, near: &dyn Fn(Vec3, f32) -> bool) {
        for place in self.places() {
            place.wanted = near(place.low(), place.size());
        }
    }

    fn refine(&mut self) -> Refined {
        let places = self.places();
        #[cfg(not(target_arch = "wasm32"))]
        {
            // Clumps know nothing of each other, so many can grow at once.
            let young = places.iter_mut().filter(|p| p.wanted && !p.grown);
            let young: Vec<_> = young.take(super::threads()).collect();
            if !young.is_empty() {
                super::each(young, |place| while !place.go_on() {});
                return Refined::Working;
            }
        }
        let Some(place) = places.iter_mut().find(|p| p.wanted != p.shown) else {
            return Refined::Done;
        };
        if place.wanted && !place.grown {
            place.go_on();
            return Refined::Working;
        }
        place.shown = place.wanted;
        let (id, shown) = (place.id, place.shown);
        let corners = [place.low(), place.low() + place.size()];
        let hidden = &mut self.limbs.rule.hidden;
        hidden.resize(hidden.len().max(id + 1), false);
        hidden[id] = shown;
        Refined::Changed(corners)
    }
}

/// Limbs with the clumps that reach into a cell. All meet in cells of [`CORNERS`].
fn join(
    limbs: Link,
    places: &[&Place],
    cell: Cell,
    (depth, smooth): (u8, bool),
    tree: &mut Octree,
) -> Link {
    let near: Vec<&Place> = places.iter().copied().filter(|p| p.touches(cell)).collect();
    if near.is_empty() {
        return limbs;
    }
    if cell.depth < CORNERS {
        let parts = tree.split(limbs);
        let parts =
            std::array::from_fn(|i| join(parts[i], &near, cell.child(i), (depth, smooth), tree));
        return tree.branch(parts);
    }
    // In units of the cells that were asked for, or their surfaces would be cut up.
    let wide = depth.min(DEEPEST).saturating_sub(CORNERS);
    // Limbs on top, as leaves do not go into wood, and then those that come later.
    let mut all = limbs;
    for place in near.into_iter().rev() {
        if matches!(tree.node(all), Node::Solid(_)) {
            break;
        }
        let inner = Cell {
            depth: CORNERS - place.level,
            at: [0, 1, 2].map(|a| cell.at[a] - place.corner[a]),
        };
        let fine = depth.max(CORNERS) - place.level;
        let under = place.form.part(inner, fine, smooth, tree);
        if under != Link::EMPTY {
            let how = Paste::Add { detail: 0 };
            let both = tree.paste(under, wide, all, wide, [0; 3], how);
            all = both.unwrap_or(all);
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grow::recipe::LIKES;

    #[test]
    fn clumps_are_not_cut_off_by_their_cubes() {
        for like in ["oak", "willow", "acacia"] {
            assert!(LIKES.contains(&like));
            let recipe = Recipe::drawn(like, 1).unwrap();
            let mut limbs = Form::new(Living::new(&recipe, None), recipe.form_depth);
            limbs.run(recipe.steps);
            let places: Vec<_> = Living::nests(&limbs).into_iter().map(Place::new).collect();
            assert!(places.len() > 20, "{} in {like}", places.len());
            let (mut cut, mut all) = (0, 0);
            for mut place in places.into_iter().step_by(7) {
                while !place.go_on() {}
                let grid = place.form.grid(6);
                let last = grid.side() - 1;
                for (at, _) in grid.filled() {
                    all += 1;
                    cut += at.iter().any(|v| *v == 0 || *v == last) as usize;
                }
            }
            println!("{like}: {cut} of {all} cells at the sides");
            assert!(
                cut * 500 < all,
                "{cut} of {all} cells of {like} are cut off"
            );
        }
    }
}
