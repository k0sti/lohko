//! An octree of numbers, for the blocks of a node. It changes in place, and a copy costs nothing
//! until one of the two changes.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

pub(crate) type Corner = [i32; 3];

/// The root is `2^21` units wide at most, with 0 in its middle.
const HIGHEST: u8 = 21;
/// Places go from `-FAR` up to `FAR`.
pub(crate) const FAR: i32 = 1 << (HIGHEST - 1);
pub(crate) const EMPTY: u16 = 0;
/// Where land was dug away. `EMPTY` is as the land was.
pub(crate) const AIR: u16 = u16::MAX - 1;

#[derive(Clone, Debug, PartialEq)]
enum Cell {
    /// The same number everywhere in it.
    One(u16),
    /// In octant order: bits 0, 1 and 2 for high x, y and z. Never eight times the same number.
    Many(Arc<[Cell; 8]>),
}

/// The lowest corner of the cell of a level that holds a place.
pub(crate) fn corner(at: Corner, level: u8) -> Corner {
    at.map(|v| v >> level << level)
}

/// Is this the lowest corner of a cell that can be?
pub(crate) fn is_cell(at: Corner, level: u8) -> bool {
    let fits = |v: i32| (-FAR..FAR).contains(&v);
    level < HIGHEST && at.into_iter().all(fits) && corner(at, level) == at
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(into = "Written", try_from = "Written")]
pub(crate) struct Grid {
    level: u8,
    root: Cell,
}

impl Default for Grid {
    fn default() -> Self {
        Self {
            level: 4,
            root: Cell::One(EMPTY),
        }
    }
}

/// The level of the root, and all cells from the top: a number, or -1 for one with eight in it.
#[derive(Clone, Serialize, Deserialize)]
struct Written(u8, Vec<i32>);

impl From<Grid> for Written {
    fn from(grid: Grid) -> Self {
        fn write(cell: &Cell, out: &mut Vec<i32>) {
            match cell {
                Cell::One(n) => out.push((*n).into()),
                Cell::Many(cells) => {
                    out.push(-1);
                    cells.iter().for_each(|c| write(c, out));
                }
            }
        }
        let mut out = Vec::new();
        write(&grid.root, &mut out);
        Self(grid.level, out)
    }
}

impl TryFrom<Written> for Grid {
    type Error = &'static str;

    fn try_from(Written(level, cells): Written) -> Result<Self, Self::Error> {
        fn read(from: &mut impl Iterator<Item = i32>, level: u8) -> Option<Cell> {
            match from.next()? {
                -1 if level > 0 => {
                    let mut cells = [const { Cell::One(EMPTY) }; 8];
                    for cell in &mut cells {
                        *cell = read(from, level - 1)?;
                    }
                    Some(joined(cells))
                }
                n => Some(Cell::One(n.try_into().ok()?)),
            }
        }
        let mut cells = cells.into_iter();
        let root = read(&mut cells, level).filter(|_| (1..=HIGHEST).contains(&level));
        match (root, cells.next()) {
            (Some(root), None) => Ok(Self { level, root }),
            _ => Err("the blocks are broken"),
        }
    }
}

fn joined(cells: [Cell; 8]) -> Cell {
    match &cells[0] {
        Cell::One(n) if cells.iter().all(|c| *c == Cell::One(*n)) => Cell::One(*n),
        _ => Cell::Many(Arc::new(cells)),
    }
}

/// What a shape says of a cell: all of it, nothing, or some.
pub(crate) type Within = Option<bool>;

impl Grid {
    /// The number everywhere in a cell. None if there are several.
    pub fn get(&self, at: Corner, level: u8) -> Option<u16> {
        let half = 1i32 << (self.level - 1);
        if (0..3).any(|a| at[a] >= half || at[a] + (1 << level) <= -half) {
            return Some(EMPTY);
        }
        if at.iter().any(|v| *v < -half) {
            // It has the root in it, and more.
            return (self.root == Cell::One(EMPTY)).then_some(EMPTY);
        }
        let at = at.map(|v| (v + half) as u32);
        let (mut cell, mut here) = (&self.root, self.level);
        loop {
            match cell {
                Cell::One(n) => return Some(*n),
                Cell::Many(_) if here <= level => return None,
                Cell::Many(cells) => {
                    here -= 1;
                    let bit = |a: usize| (at[a] >> here & 1) << a;
                    cell = &cells[(bit(0) | bit(1) | bit(2)) as usize];
                }
            }
        }
    }

    /// Doubles the root until it holds the places from `low` up to but not including `high`.
    pub fn grow(&mut self, low: Corner, high: Corner) {
        let inside = |level: u8| {
            let half = 1i32 << (level - 1);
            low.iter().all(|v| *v >= -half) && high.iter().all(|v| *v <= half)
        };
        while !inside(self.level) && self.level < HIGHEST {
            self.level += 1;
            let old = std::mem::replace(&mut self.root, Cell::One(EMPTY));
            let old = match old {
                Cell::One(EMPTY) => continue,
                Cell::One(n) => [const { Cell::One(EMPTY) }; 8].map(|_| Cell::One(n)),
                Cell::Many(cells) => Arc::unwrap_or_clone(cells),
            };
            // Each of the eight goes to the corner that touches the middle.
            let mut octant = 0;
            self.root = joined(old.map(|cell| {
                let mut cells = [const { Cell::One(EMPTY) }; 8];
                cells[7 ^ octant] = cell;
                octant += 1;
                joined(cells)
            }));
        }
    }

    /// The same as `set` for each of these in turn. Those beside each other go down together, so that
    /// many in a good order take a fraction of the time.
    pub fn set_all(&mut self, all: &[(Corner, u8, u16)]) {
        let Some(&(first, ..)) = all.first() else {
            return;
        };
        let (mut low, mut high) = (first, first);
        for (at, level, _) in all {
            for a in 0..3 {
                low[a] = low[a].min(at[a]);
                high[a] = high[a].max(at[a] + (1 << level));
            }
        }
        self.grow(low, high);
        let half = 1i32 << (self.level - 1);
        fn put(cell: &mut Cell, mut all: &[(Corner, u8, u16)], here: u8, half: i32) {
            // What was before one that fills all of this is gone.
            if let Some(last) = all.iter().rposition(|(_, level, _)| *level == here) {
                *cell = Cell::One(all[last].2);
                all = &all[last + 1..];
            }
            if let Cell::One(n) = *cell {
                if all.iter().all(|(.., number)| *number == n) {
                    return;
                }
                *cell = Cell::Many(Arc::new(
                    [const { Cell::One(EMPTY) }; 8].map(|_| Cell::One(n)),
                ));
            }
            let Cell::Many(cells) = cell else {
                unreachable!("it was split")
            };
            let below = here - 1;
            let octant = |(at, ..): &(Corner, u8, u16)| {
                let bit = |a: usize| ((at[a] + half) as u32 >> below & 1) << a;
                (bit(0) | bit(1) | bit(2)) as usize
            };
            let own = Arc::make_mut(cells);
            for some in all.chunk_by(|a, b| octant(a) == octant(b)) {
                put(&mut own[octant(&some[0])], some, below, half);
            }
            if let one @ Cell::One(_) = own[0].clone()
                && own.iter().all(|c| *c == one)
            {
                *cell = one;
            }
        }
        put(&mut self.root, all, self.level, half);
    }

    pub fn set(&mut self, at: Corner, level: u8, number: u16) {
        let end = at.map(|v| v + (1 << level));
        self.grow(at, end);
        let half = 1i32 << (self.level - 1);
        let at = at.map(|v| (v + half) as u32);
        fn put(cell: &mut Cell, at: [u32; 3], here: u8, level: u8, number: u16) {
            if here == level {
                *cell = Cell::One(number);
                return;
            }
            if let Cell::One(n) = *cell {
                if n == number {
                    return;
                }
                *cell = Cell::Many(Arc::new(
                    [const { Cell::One(EMPTY) }; 8].map(|_| Cell::One(n)),
                ));
            }
            let Cell::Many(cells) = cell else {
                unreachable!("it was split")
            };
            let below = here - 1;
            let bit = |a: usize| (at[a] >> below & 1) << a;
            let cells = Arc::make_mut(cells);
            put(
                &mut cells[(bit(0) | bit(1) | bit(2)) as usize],
                at,
                below,
                level,
                number,
            );
            let one = Cell::One(number);
            if cells.iter().all(|c| *c == one) {
                *cell = one;
            }
        }
        put(&mut self.root, at, self.level, level, number);
    }

    /// Changes all cells of a level that a shape takes. `within` is asked about larger cells too.
    /// What it takes must be from `low` up to but not including `high`.
    pub fn fill(
        &mut self,
        [low, high]: [Corner; 2],
        level: u8,
        within: &dyn Fn(Corner, u8) -> Within,
        to: &dyn Fn(Option<u16>) -> Option<u16>,
    ) {
        struct Fill<'a> {
            level: u8,
            within: &'a dyn Fn(Corner, u8) -> Within,
            to: &'a dyn Fn(Option<u16>) -> Option<u16>,
        }
        fn go(f: &Fill, cell: &mut Cell, at: Corner, here: u8, mut sure: bool) {
            if !sure {
                match (f.within)(at, here) {
                    Some(false) => return,
                    Some(true) => sure = true,
                    None => {}
                }
            }
            let one = match cell {
                Cell::One(n) => Some(*n),
                Cell::Many(_) => None,
            };
            if sure && (one.is_some() || here == f.level) {
                if let Some(number) = (f.to)(one) {
                    *cell = Cell::One(number);
                }
                return;
            }
            if here == f.level {
                return;
            }
            let mut cells = match cell {
                Cell::One(n) => {
                    let n = *n;
                    [const { Cell::One(EMPTY) }; 8].map(|_| Cell::One(n))
                }
                Cell::Many(cells) => {
                    let empty = Arc::new([const { Cell::One(EMPTY) }; 8]);
                    Arc::unwrap_or_clone(std::mem::replace(cells, empty))
                }
            };
            for (i, cell) in cells.iter_mut().enumerate() {
                go(f, cell, octant(at, here - 1, i), here - 1, sure);
            }
            *cell = joined(cells);
        }
        self.grow(low, high);
        let (level, half) = (level.min(self.level), 1i32 << (self.level - 1));
        let fill = Fill { level, within, to };
        go(&fill, &mut self.root, [-half; 3], self.level, false);
    }

    /// Gives each cell with one number that touches a box, as large as it is stored. Nothing is
    /// said of what is outside the root, or of cells of a level that have several numbers.
    pub fn each(&self, [low, high]: [Corner; 2], level: u8, f: &mut dyn FnMut(Corner, u8, u16)) {
        fn go(
            cell: &Cell,
            (at, here): (Corner, u8),
            (low, high): (Corner, Corner),
            level: u8,
            f: &mut dyn FnMut(Corner, u8, u16),
        ) {
            let size = 1i32 << here;
            if (0..3).any(|a| at[a] >= high[a] || at[a] + size <= low[a]) {
                return;
            }
            match cell {
                Cell::One(n) => f(at, here, *n),
                Cell::Many(_) if here <= level => {}
                Cell::Many(cells) => {
                    for (i, cell) in cells.iter().enumerate() {
                        let at = octant(at, here - 1, i);
                        go(cell, (at, here - 1), (low, high), level, f);
                    }
                }
            }
        }
        let half = 1i32 << (self.level - 1);
        if let Cell::One(_) = self.root {
            // The root itself is no cell: its corner is in the middle of one of its size.
            for i in 0..8 {
                let at = (octant([-half; 3], self.level - 1, i), self.level - 1);
                go(&self.root, at, (low, high), level, f);
            }
            return;
        }
        go(&self.root, ([-half; 3], self.level), (low, high), level, f);
    }

    /// Does this hold for all numbers in a cell?
    pub fn all(&self, at: Corner, level: u8, is: &dyn Fn(u16) -> bool) -> bool {
        type Bounds = (Corner, Corner);
        fn go(cell: &Cell, (at, here): (Corner, u8), to: Bounds, is: &dyn Fn(u16) -> bool) -> bool {
            let size = 1i32 << here;
            let ((low, high), octants) = (to, 0..8);
            if (0..3).any(|a| at[a] >= high[a] || at[a] + size <= low[a]) {
                return true;
            }
            match cell {
                Cell::One(n) => is(*n),
                Cell::Many(cells) => octants
                    .into_iter()
                    .all(|i| go(&cells[i], (octant(at, here - 1, i), here - 1), to, is)),
            }
        }
        let half = 1i32 << (self.level - 1);
        let to = (at, at.map(|v| v + (1 << level)));
        let outside = (0..3).any(|a| at[a] < -half || to.1[a] > half);
        (!outside || is(EMPTY)) && go(&self.root, ([-half; 3], self.level), to, is)
    }

    /// Gives each cell that has another number than in an older grid, with the new one, as large as
    /// it is stored: some of it may have been the same. What the two share takes no time.
    pub fn changes(&self, old: &Self, f: &mut dyn FnMut(Corner, u8, u16)) {
        fn go(old: &Cell, new: &Cell, at: Corner, here: u8, f: &mut dyn FnMut(Corner, u8, u16)) {
            match (old, new) {
                (Cell::Many(a), Cell::Many(b)) if Arc::ptr_eq(a, b) => {}
                (Cell::One(a), Cell::One(b)) if a == b => {}
                (_, Cell::One(n)) => f(at, here, *n),
                (_, Cell::Many(cells)) => {
                    for (i, new) in cells.iter().enumerate() {
                        let old = match old {
                            Cell::One(_) => old,
                            Cell::Many(cells) => &cells[i],
                        };
                        go(old, new, octant(at, here - 1, i), here - 1, f);
                    }
                }
            }
        }
        let (mut old, mut new) = (old.clone(), self.clone());
        let half = 1i32 << (old.level.max(new.level) - 1);
        old.grow([-half; 3], [half; 3]);
        new.grow([-half; 3], [half; 3]);
        go(&old.root, &new.root, [-half; 3], new.level, f);
    }

    /// The same, but all of each cell that it gives is another number than before.
    pub fn differs(&self, old: &Self, f: &mut dyn FnMut(Corner, u8, u16)) {
        fn go(old: &Cell, new: &Cell, at: Corner, here: u8, f: &mut dyn FnMut(Corner, u8, u16)) {
            match (old, new) {
                (Cell::Many(a), Cell::Many(b)) if Arc::ptr_eq(a, b) => {}
                (Cell::One(a), Cell::One(b)) => {
                    if a != b {
                        f(at, here, *b);
                    }
                }
                _ => {
                    let part = |cell: &Cell, i: usize| match cell {
                        Cell::One(_) => cell.clone(),
                        Cell::Many(cells) => cells[i].clone(),
                    };
                    for i in 0..8 {
                        let (old, new) = (part(old, i), part(new, i));
                        go(&old, &new, octant(at, here - 1, i), here - 1, f);
                    }
                }
            }
        }
        let (mut old, mut new) = (old.clone(), self.clone());
        let half = 1i32 << (old.level.max(new.level) - 1);
        old.grow([-half; 3], [half; 3]);
        new.grow([-half; 3], [half; 3]);
        go(&old.root, &new.root, [-half; 3], new.level, f);
    }

    /// Is anything in a box but `EMPTY`? Land asks this for each of its cells.
    pub fn has(&self, [low, high]: [Corner; 2]) -> bool {
        /// The box is within the cell, and counted from its corner.
        fn go(mut cell: &Cell, mut here: u8, mut low: Corner, mut high: Corner) -> bool {
            // Most boxes are small, and stay in one part for nearly all of the way down.
            let (cells, half) = loop {
                let cells = match cell {
                    Cell::One(n) => return *n != EMPTY,
                    // Not everything in it is `EMPTY`, or it would be one.
                    Cell::Many(_) if low == [0; 3] && high == [1 << here; 3] => return true,
                    Cell::Many(cells) => cells,
                };
                let half = 1i32 << (here - 1);
                if (0..3).any(|a| low[a] < half && high[a] > half) {
                    break (cells, half);
                }
                let upper: [bool; 3] = std::array::from_fn(|a| low[a] >= half);
                for a in 0..3 {
                    if upper[a] {
                        low[a] -= half;
                        high[a] -= half;
                    }
                }
                let [x, y, z] = upper.map(usize::from);
                cell = &cells[x | y << 1 | z << 2];
                here -= 1;
            };
            // The box in the lower and in the upper half along an axis: nothing if it ends where it
            // begins.
            let side = |a: usize, up: usize| match up {
                0 => (low[a], high[a].min(half)),
                _ => ((low[a] - half).max(0), high[a] - half),
            };
            for z in 0..2 {
                let (z0, z1) = side(2, z);
                if z0 >= z1 {
                    continue;
                }
                for y in 0..2 {
                    let (y0, y1) = side(1, y);
                    if y0 >= y1 {
                        continue;
                    }
                    for x in 0..2 {
                        let (x0, x1) = side(0, x);
                        let cell = &cells[x | y << 1 | z << 2];
                        if x0 < x1 && go(cell, here - 1, [x0, y0, z0], [x1, y1, z1]) {
                            return true;
                        }
                    }
                }
            }
            false
        }
        let half = 1i32 << (self.level - 1);
        let low = low.map(|v| v.max(-half) + half);
        let high = high.map(|v| v.min(half) + half);
        (0..3).all(|a| low[a] < high[a]) && go(&self.root, self.level, low, high)
    }

    /// Where something can be: outside of this all is empty.
    pub fn bounds(&self) -> [Corner; 2] {
        let half = 1i32 << (self.level - 1);
        [[-half; 3], [half; 3]]
    }

    /// Other numbers for the same.
    pub fn renumber(&mut self, to: &dyn Fn(u16) -> u16) {
        fn go(cell: &Cell, to: &dyn Fn(u16) -> u16) -> Cell {
            match cell {
                Cell::One(n) => Cell::One(match *n {
                    EMPTY | AIR => *n,
                    n => to(n),
                }),
                Cell::Many(cells) => joined(std::array::from_fn(|i| go(&cells[i], to))),
            }
        }
        self.root = go(&self.root, to);
    }
}

pub(crate) fn octant(at: Corner, level: u8, i: usize) -> Corner {
    [0, 1, 2].map(|a| at[a] + (((i >> a & 1) as i32) << level))
}

/// The cells of a level that are in a larger one and touch a box.
pub(crate) fn cells(
    at: Corner,
    size: u8,
    level: u8,
    [low, high]: [Corner; 2],
) -> impl Iterator<Item = Corner> {
    let step = 1i64 << level;
    let side = move |a: usize| {
        let from = corner(low, level)[a].max(at[a]) as i64;
        let to = (high[a] as i64).min(at[a] as i64 + (1i64 << size));
        (0..((to - from).max(0) + step - 1) / step).map(move |i| (from + i * step) as i32)
    };
    side(1).flat_map(move |y| side(2).flat_map(move |z| side(0).map(move |x| [x, y, z])))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn rolls() -> impl FnMut(u32) -> i32 {
        let mut x = 88_172_645_463_325_252u64;
        move |most| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % u64::from(most)) as i32
        }
    }

    #[test]
    fn changes_are_all_that_differs() {
        let mut roll = rolls();
        let mut grid = Grid::default();
        for round in 0..40 {
            let old = grid.clone();
            for _ in 0..roll(4) {
                let (level, wide) = (roll(3) as u8, 8 + 2 * round);
                let at = [0; 3].map(|_| roll(2 * wide as u32) - wide);
                grid.set(corner(at, level), level, roll(3) as u16);
            }
            for (a, b) in [(&old, &grid), (&grid, &old)] {
                let mut found = BTreeMap::new();
                b.changes(a, &mut |at, size, n| {
                    let all = cells(at, size, 0, [at, at.map(|v| v + (1 << size))]);
                    all.for_each(|at| assert_eq!(found.insert(at, n), None));
                });
                assert!(found.iter().all(|(at, n)| b.get(*at, 0) == Some(*n)));
                let all = [[-90; 3], [90; 3]];
                for at in cells([-128; 3], 8, 0, all) {
                    assert!(a.get(at, 0) == b.get(at, 0) || found.contains_key(&at));
                }
                assert!(old != grid || found.is_empty());
            }
        }
    }

    #[test]
    fn many_at_once_are_the_same_as_one_by_one() {
        let mut roll = rolls();
        let (mut one, mut many) = (Grid::default(), Grid::default());
        for round in 0..150 {
            let wide = 4 << (round % 6);
            let mut all = Vec::new();
            for _ in 0..roll(200) {
                let level = roll(4) as u8;
                let at = corner([0; 3].map(|_| roll(2 * wide) - wide as i32), level);
                all.push((at, level, roll(3) as u16));
            }
            if round % 2 == 0 {
                all.sort_unstable();
            }
            for (at, level, number) in &all {
                one.set(*at, *level, *number);
            }
            let before = (many.clone(), format!("{many:?}"));
            many.set_all(&all);
            assert_eq!(one, many, "{round}: {all:?}");
            assert_eq!(
                format!("{:?}", before.0),
                before.1,
                "a copy stays as it was"
            );
        }
    }

    #[test]
    fn it_holds_what_a_table_holds() {
        let mut roll = rolls();
        let (mut grid, mut table) = (Grid::default(), BTreeMap::new());
        let mut kept = Vec::new();
        for round in 0..3000 {
            let level = roll(3) as u8;
            let at = corner([0; 3].map(|_| roll(48) - 24), level);
            let number = roll(4) as u16;
            grid.set(at, level, number);
            for cell in cells(at, level, 0, [at, at.map(|v| v + (1 << level))]) {
                table.insert(cell, number);
            }
            if round % 500 == 0 {
                kept.push((grid.clone(), table.clone()));
            }
        }
        kept.push((grid.clone(), table));
        for (grid, table) in &kept {
            for (at, number) in table {
                assert_eq!(grid.get(*at, 0), Some(*number), "{at:?}");
            }
            let mut count = 0;
            grid.each(grid.bounds(), 0, &mut |_, level, n| {
                count += if n == EMPTY { 0 } else { 1usize << (level * 3) };
            });
            assert_eq!(count, table.values().filter(|n| **n != EMPTY).count());
            let text = serde_json::to_string(grid).unwrap();
            assert_eq!(*grid, serde_json::from_str::<Grid>(&text).unwrap());
        }
        for broken in [
            "[4,[-1,1]]",
            "[4,[1,1]]",
            "[40,[1]]",
            "[0,[1]]",
            "[4,[70000]]",
        ] {
            assert!(serde_json::from_str::<Grid>(broken).is_err(), "{broken}");
        }
    }

    #[test]
    fn it_has_something_where_a_cell_is_not_empty() {
        let mut roll = rolls();
        let mut grid = Grid::default();
        for _ in 0..400 {
            let level = roll(4) as u8;
            let at = corner([0; 3].map(|_| roll(48) - 24), level);
            grid.set(at, level, [EMPTY, EMPTY, AIR, 5][roll(4) as usize]);
            for _ in 0..20 {
                let low = [0; 3].map(|_| roll(80) - 40);
                let high = low.map(|v| v + roll(12));
                let side = |a: usize| low[a]..high[a];
                let mut all = side(0)
                    .flat_map(|x| side(1).flat_map(move |y| side(2).map(move |z| [x, y, z])));
                let has = all.any(|at| grid.get(at, 0) != Some(EMPTY));
                assert_eq!(grid.has([low, high]), has, "{low:?} {high:?}");
            }
            let all = grid.bounds();
            assert_eq!(grid.has(all), grid.root != Cell::One(EMPTY));
        }
    }

    #[test]
    fn large_cells_are_seen_from_all_sides() {
        let mut grid = Grid::default();
        grid.set([-32, 0, 0], 5, 7);
        assert_eq!(grid.get([-1, 31, 31], 0), Some(7));
        assert_eq!(grid.get([-32, 0, 0], 5), Some(7));
        assert_eq!(grid.get([-64, 0, 0], 6), None);
        assert_eq!(grid.get([0, 0, 0], 5), Some(EMPTY));
        assert_eq!(grid.get([FAR - 1, 0, 0], 0), Some(EMPTY));
        grid.set([-FAR, -FAR, -FAR], 4, 2);
        grid.set([FAR - 1; 3], 0, 3);
        assert_eq!(grid.get([-FAR; 3], 4), Some(2));
        assert_eq!(grid.get([FAR - 1; 3], 0), Some(3));
        assert_eq!(grid.get([-1, 31, 31], 0), Some(7));
    }

    #[test]
    fn a_shape_changes_only_what_it_takes() {
        let mut grid = Grid::default();
        // All cells of level 1 whose corner has x from -6 up to 10, and y and z in 0..4.
        let bounds = [[-6, 0, 0], [10, 4, 4]];
        let within = |at: Corner, level: u8| {
            let end = at.map(|v| v + (1 << level));
            let out = (0..3).any(|a| at[a] >= bounds[1][a] || end[a] <= bounds[0][a]);
            let all = (0..3).all(|a| at[a] >= bounds[0][a] && end[a] <= bounds[1][a]);
            if out {
                Some(false)
            } else {
                all.then_some(true)
            }
        };
        grid.fill(bounds, 1, &within, &|_| Some(5));
        let count = |grid: &Grid, number| {
            let all = cells([-32; 3], 6, 0, [[-32; 3], [32; 3]]);
            all.filter(|at| grid.get(*at, 0) == Some(number)).count()
        };
        assert_eq!(count(&grid, 5), 16 * 4 * 4);
        assert!(grid.has([[9, 3, 3], [20, 20, 20]]) && grid.has([[-32; 3], [32; 3]]));
        assert!(!grid.has([[10, 0, 0], [20, 4, 4]]) && !grid.has([[-6, 4, 0], [10, 9, 4]]));
        grid.fill([[-32; 3], [32; 3]], 1, &|_, _| Some(true), &|old| {
            (old == Some(5)).then_some(6)
        });
        assert_eq!((count(&grid, 5), count(&grid, 6)), (0, 256));
        assert_eq!(grid.get([10, 0, 0], 0), Some(EMPTY));
    }
}
