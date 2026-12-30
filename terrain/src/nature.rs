//! Where land comes from: anything that can tell the ground under a square of the world,
//! given the ground under the larger square that holds it.
//!
//! [`Terrain`] is the one there is. It works out each place from the seed, and has no use
//! for the larger square. Something that learned to grow land would begin from it.

use std::{collections::HashMap, rc::Rc, sync::Arc};

use lohko_render::chunk::MARGIN;

use crate::{
    inlay::Inlay,
    landscape::{Climate, Profile, Terrain},
    params::Params,
    terrain::{CHUNK_CELLS, CHUNK_LEVELS, METRE, cell_size},
};

/// Samples along a sheet: at the corners from -[`MARGIN`] to [`CHUNK_CELLS`] + [`MARGIN`].
pub const ROW: i32 = CHUNK_CELLS as i32 + 2 * MARGIN + 1;

/// Which sample is at a corner.
pub fn sample(i: i32, j: i32) -> usize {
    ((j + MARGIN) * ROW + i + MARGIN) as usize
}

/// A column of chunks, seen from above.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Square {
    pub lod: u8,
    pub at: [u32; 2],
}

impl Square {
    /// The one that holds it. None for the whole world.
    pub fn parent(self) -> Option<Self> {
        let lod = self.lod.checked_sub(1)?;
        let at = self.at.map(|v| v / 2);
        Some(Self { lod, at })
    }

    /// Where one of its corners is among those of its parent: at one, or halfway between two.
    pub fn on_parent(self, corner: [i32; 2]) -> [f64; 2] {
        let half = f64::from(CHUNK_CELLS) / 2.0;
        [0, 1].map(|a| f64::from(self.at[a] % 2) * half + f64::from(corner[a]) / 2.0)
    }

    /// Between two corners, in finest cells.
    pub fn step(self) -> i32 {
        cell_size(self.lod + CHUNK_LEVELS)
    }

    /// Between two corners, in metres.
    pub fn spacing(self) -> f64 {
        f64::from(self.step()) / f64::from(METRE)
    }

    /// Where it begins, in finest cells.
    pub fn origin(self) -> [i32; 2] {
        self.at.map(|v| v as i32 * cell_size(self.lod))
    }

    /// Where a corner is, in metres. In the margin that may be outside the world.
    pub fn place(self, corner: [i32; 2]) -> [f64; 2] {
        let origin = self.origin();
        [0, 1].map(|a| f64::from(origin[a] + corner[a] * self.step()) / f64::from(METRE))
    }

    /// Where the samples of its sheet are, in their order.
    fn places(self) -> impl Fn(usize) -> [f64; 2] + Sync {
        move |n| {
            let n = n as i32;
            self.place([n % ROW, n / ROW].map(|v| v - MARGIN))
        }
    }
}

pub enum Relief {
    /// In metres from the bottom of the world.
    Heights(Vec<f64>),
    /// If ground may be over air. In steps as wide as the samples are apart.
    Profiles(Vec<Profile>),
}

/// The land under a square, at [`ROW`] times [`ROW`] corners: see [`sample`].
pub struct Sheet {
    pub relief: Relief,
    pub climates: Vec<Climate>,
}

pub trait Nature: Send + Sync {
    fn params(&self) -> &Params;

    /// The land under a square. Squares beside each other must agree where they overlap.
    /// `parent` is None for the whole world, and always if [`Self::hears_parent`] is false.
    fn sheet(&self, parent: Option<&Sheet>, square: Square) -> Sheet;

    /// As in [`Self::sheet`], with neighbours from the same terrain revision.
    fn sheet_near(&self, parent: Option<&Sheet>, square: Square, _: &Sheets) -> Sheet {
        self.sheet(parent, square)
    }

    /// Does a square need its parent? If not, parents are not worked out for it.
    fn hears_parent(&self) -> bool {
        false
    }

    /// As [`Terrain::ground`].
    fn ground(&self, x: f64, z: f64, step: f64) -> (f64, Climate);

    /// As [`Terrain::profile`].
    fn profile(&self, x: f64, z: f64, step: f64) -> (Profile, Climate);

    fn inlay(&self) -> Option<&Arc<dyn Inlay>> {
        None
    }
}

impl Nature for Terrain {
    fn params(&self) -> &Params {
        self.params()
    }

    fn sheet(&self, _: Option<&Sheet>, square: Square) -> Sheet {
        self.sheet_near(None, square, &Sheets::new(0))
    }

    fn sheet_near(&self, _: Option<&Sheet>, square: Square, sheets: &Sheets) -> Sheet {
        let (place, step) = (square.places(), square.spacing());
        let count = (ROW * ROW) as usize;
        if self.params().is_deep() || self.bulges(step) {
            let lines = in_parallel(count, |n| {
                let [x, z] = place(n);
                self.profile(x, z, step)
            });
            let (profiles, climates) = lines.into_iter().unzip();
            return Sheet {
                relief: Relief::Profiles(profiles),
                climates,
            };
        }
        let neighbour = |axis: usize, delta| {
            let mut key = square;
            key.at[axis] = key.at[axis].checked_add_signed(delta)?;
            let sheet = sheets.kept.get(&key)?;
            let Relief::Heights(h) = &sheet.relief else {
                return None;
            };
            Some((h, &sheet.climates))
        };
        let [west, east] = [-1, 1].map(|d| neighbour(0, d));
        let [north, south] = [-1, 1].map(|d| neighbour(1, d));
        let row = ROW as usize;
        let width = CHUNK_CELLS as usize;
        // Neighbours start one chunk apart. Both margins and the boundary coincide.
        let grounds = (0..count).map(|n| {
            let (x, z) = (n % row, n / row);
            if x < row - width
                && let Some((h, c)) = west
            {
                return (h[n + width], c[n + width]);
            }
            if x >= width
                && let Some((h, c)) = east
            {
                return (h[n - width], c[n - width]);
            }
            if z < row - width
                && let Some((h, c)) = north
            {
                return (h[n + width * row], c[n + width * row]);
            }
            if z >= width
                && let Some((h, c)) = south
            {
                return (h[n - width * row], c[n - width * row]);
            }
            let [x, z] = place(n);
            self.ground(x, z, step)
        });
        let (heights, climates) = grounds.unzip();
        Sheet {
            relief: Relief::Heights(heights),
            climates,
        }
    }

    fn ground(&self, x: f64, z: f64, step: f64) -> (f64, Climate) {
        self.ground(x, z, step)
    }

    fn profile(&self, x: f64, z: f64, step: f64) -> (Profile, Climate) {
        self.profile(x, z, step)
    }

    fn inlay(&self) -> Option<&Arc<dyn Inlay>> {
        self.inlay.as_ref()
    }
}

/// Sheets that were made, for all columns under and over the same ground, and for the squares
/// inside them. Use a fresh cache for each revision of the generator.
pub struct Sheets {
    kept: HashMap<Square, Rc<Sheet>>,
    pub(crate) most: usize,
}

impl Sheets {
    /// Keeps at most so many.
    pub fn new(most: usize) -> Self {
        let kept = HashMap::new();
        Self { kept, most }
    }

    pub fn get(&mut self, nature: &dyn Nature, square: Square) -> Rc<Sheet> {
        if let Some(sheet) = self.kept.get(&square) {
            return sheet.clone();
        }
        let parent = square.parent().filter(|_| nature.hears_parent());
        // Held here, as those that are kept may go away meanwhile.
        let parent = parent.map(|p| self.get(nature, p));
        let sheet = Rc::new(nature.sheet_near(parent.as_deref(), square, self));
        if self.kept.len() >= self.most {
            self.kept.clear();
        }
        self.kept.insert(square, sheet.clone());
        sheet
    }
}

/// A sheet without keeping any, its parents first if they are heard.
pub fn alone(nature: &dyn Nature, square: Square) -> Sheet {
    let parent = square.parent().filter(|_| nature.hears_parent());
    let parent = parent.map(|p| alone(nature, p));
    nature.sheet(parent.as_ref(), square)
}

/// The results for 0 to `count`, on several threads where there are any.
pub(crate) fn in_parallel<T: Send>(count: usize, make: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let threads = if cfg!(target_arch = "wasm32") {
        1
    } else {
        // More would mostly wait for each other: a column takes a few milliseconds.
        std::thread::available_parallelism().map_or(1, |n| n.get().min(8))
    };
    if threads == 1 {
        return (0..count).map(make).collect();
    }
    let make = &make;
    std::thread::scope(|scope| {
        let parts: Vec<_> = (0..threads)
            .map(|t| {
                let range = count * t / threads..count * (t + 1) / threads;
                scope.spawn(move || range.map(make).collect::<Vec<_>>())
            })
            .collect();
        let parts = parts.into_iter().map(|p| p.join());
        parts
            .flat_map(|p| p.expect("making ground does not panic"))
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn corners_are_where_the_parent_has_them() {
        for at in [[6, 9], [7, 8]] {
            let square = Square { lod: 12, at };
            let parent = square.parent().unwrap();
            let at = [3, 4];
            assert_eq!(parent, Square { lod: 11, at });
            for corner in [[0, 0], [-2, 34], [32, 16]] {
                let on = square.on_parent(corner).map(|v| v as i32);
                assert_eq!(square.place(corner), parent.place(on));
            }
            let inside = |v: &f64| (-2.0..=34.0).contains(v);
            assert!(square.on_parent([-2, 34]).iter().all(inside));
        }
        let whole = Square { lod: 0, at: [0, 0] };
        assert_eq!(whole.parent(), None);
    }

    #[test]
    fn a_sheet_of_today_is_the_ground_at_its_corners() {
        let terrain = Terrain::new(&Params::default());
        let at = [65_700, 65_700];
        let square = Square { lod: 17, at };
        let sheet = alone(&terrain, square);
        let Relief::Heights(heights) = &sheet.relief else {
            panic!("there are no overhangs");
        };
        for corner in [[-2, -2], [0, 31], [34, 34]] {
            let [x, z] = square.place(corner);
            let (height, _) = terrain.ground(x, z, square.spacing());
            let of = heights[sample(corner[0], corner[1])];
            assert_eq!(of.to_bits(), height.to_bits());
        }
    }

    #[test]
    fn only_same_size_neighbours_supply_the_shared_strip() {
        let terrain = Terrain::new(&Params::default());
        let square = Square {
            lod: 17,
            at: [65_700; 2],
        };
        let row = ROW as usize;
        let width = CHUNK_CELLS as usize;
        for axis in 0..2 {
            for delta in [-1, 1] {
                let mut sheets = Sheets::new(4);
                let mut key = square;
                key.at[axis] = key.at[axis].checked_add_signed(delta).unwrap();
                // Label each sample to distinguish copying from recomputing.
                let labels = 0..row * row;
                let labelled = Rc::new(Sheet {
                    relief: Relief::Heights(labels.clone().map(|i| -(i as f64) - 1.).collect()),
                    climates: labels
                        .map(|i| Climate {
                            above: i as f32,
                            ..Climate::default()
                        })
                        .collect(),
                });
                sheets.kept.insert(key, labelled.clone());
                key.at[axis] = square.at[axis].checked_add_signed(-delta).unwrap();
                key.lod += 1;
                sheets.kept.insert(key, labelled);
                let sheet = sheets.get(&terrain, square);
                let Relief::Heights(h) = &sheet.relief else {
                    unreachable!()
                };
                for (i, &height) in h.iter().enumerate() {
                    let mut at = [i % row, i / row];
                    let other = at[axis] as i32 - delta * width as i32;
                    if (0..ROW).contains(&other) {
                        at[axis] = other as usize;
                        let j = at[1] * row + at[0];
                        assert_eq!(height, -(j as f64) - 1.);
                        assert_eq!(sheet.climates[i].above, j as f32);
                    } else {
                        assert!(height >= 0.);
                    }
                }
            }
        }
    }

    /// Counts what is asked of it, and writes on each sheet whose it is.
    struct Counting {
        terrain: Terrain,
        hears: bool,
        count: AtomicUsize,
    }

    impl Counting {
        fn new(hears: bool) -> Self {
            Self {
                terrain: Terrain::new(&Params::default()),
                hears,
                count: AtomicUsize::new(0),
            }
        }

        fn count(&self) -> usize {
            self.count.load(Ordering::Relaxed)
        }
    }

    fn name(square: Square) -> Vec<f64> {
        let [x, z] = square.at.map(f64::from);
        vec![square.lod.into(), x, z]
    }

    impl Nature for Counting {
        fn params(&self) -> &Params {
            self.terrain.params()
        }

        fn sheet(&self, parent: Option<&Sheet>, square: Square) -> Sheet {
            self.count.fetch_add(1, Ordering::Relaxed);
            let heard = parent.map(|p| match &p.relief {
                Relief::Heights(name) => name.clone(),
                Relief::Profiles(_) => panic!("it makes none"),
            });
            let right = square.parent().filter(|_| self.hears).map(name);
            assert_eq!(heard, right);
            Sheet {
                relief: Relief::Heights(name(square)),
                climates: Vec::new(),
            }
        }

        fn hears_parent(&self) -> bool {
            self.hears
        }

        fn ground(&self, x: f64, z: f64, step: f64) -> (f64, Climate) {
            self.terrain.ground(x, z, step)
        }

        fn profile(&self, x: f64, z: f64, step: f64) -> (Profile, Climate) {
            self.terrain.profile(x, z, step)
        }
    }

    #[test]
    fn a_sheet_is_made_once() {
        let (nature, mut sheets) = (Counting::new(false), Sheets::new(1024));
        let at = [65_700, 65_700];
        let square = Square { lod: 17, at };
        let [a, b] = [(); 2].map(|()| sheets.get(&nature, square));
        assert!(Rc::ptr_eq(&a, &b));
        // And no parent was made.
        assert_eq!(nature.count(), 1);
    }

    #[test]
    fn parents_come_first_even_if_few_are_kept() {
        let (nature, mut sheets) = (Counting::new(true), Sheets::new(3));
        let at = [200, 300];
        sheets.get(&nature, Square { lod: 9, at });
        assert_eq!(nature.count(), 10);
        assert!(sheets.kept.len() <= 3);
    }

    #[test]
    fn neighbours_share_their_parent() {
        let (nature, mut sheets) = (Counting::new(true), Sheets::new(1024));
        for x in [200, 201] {
            let at = [x, 300];
            sheets.get(&nature, Square { lod: 9, at });
        }
        assert_eq!(nature.count(), 11);
    }
}
