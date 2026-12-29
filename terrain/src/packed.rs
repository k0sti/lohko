//! Grids of numbers in few bytes. A cell is divided in four, and each of them is expected to be
//! as 9/16 of it and 3/16, 3/16 and 1/16 of its neighbours on that side: smooth land comes out of
//! a few coarse cells, and only what differs is kept, in whole steps.
//!
//! Unpacking takes whole numbers alone, so that every computer gets the same.

/// How often cells are divided: from 512 m to 32 m.
const TIMES: usize = 4;

/// A grid of whole numbers, a row for each step to larger Z.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Whole {
    pub wide: usize,
    pub cells: Vec<i32>,
}

impl Whole {
    fn deep(&self) -> usize {
        self.cells.len() / self.wide
    }

    /// What is nearest to a place, which may be just outside.
    fn near(&self, x: isize, z: isize) -> i64 {
        let [x, z] = [(x, self.wide), (z, self.deep())]
            .map(|(v, most)| v.clamp(0, most as isize - 1) as usize);
        i64::from(self.cells[z * self.wide + x])
    }

    /// What the rule expects of a cell inside these.
    fn expect(&self, x: usize, z: usize) -> i32 {
        let side = |v: usize| (v as isize / 2, if v.is_multiple_of(2) { -1 } else { 1 });
        let [(x, i), (z, j)] = [x, z].map(side);
        let sum = 9 * self.near(x, z)
            + 3 * (self.near(x + i, z) + self.near(x, z + j))
            + self.near(x + i, z + j);
        ((sum + 8) >> 4) as i32
    }

    /// Cells twice as wide, such that the rule gives back smooth land as it was. They aren't the
    /// mean of what is in them.
    fn wider(&self) -> Self {
        let (wide, deep) = (self.wide / 2, self.deep() / 2);
        let part = [(-1, -1), (0, 3), (1, 3), (2, -1)];
        let one = |x: usize, z: usize| {
            let [x, z] = [x, z].map(|v| 2 * v as isize);
            let row =
                |j: isize| -> i64 { part.iter().map(|(i, p)| p * self.near(x + i, z + j)).sum() };
            let sum: i64 = part.iter().map(|(j, p)| p * row(*j)).sum();
            ((sum + 8) >> 4).clamp(-MOST, MOST) as i32
        };
        let places = (0..deep).flat_map(|z| (0..wide).map(move |x| (x, z)));
        Self {
            wide,
            cells: places.map(|(x, z)| one(x, z)).collect(),
        }
    }
}

/// Numbers are between this and its opposite.
const MOST: i64 = 1 << 24;

/// Both sides are to be whole numbers of 16. No number is off by more than half of `step`.
pub(crate) fn pack(grid: &Whole, step: i32, to: &mut Writer) {
    let mut levels = vec![grid.clone()];
    for _ in 0..TIMES {
        levels.push(levels[levels.len() - 1].wider());
    }
    let mut made: Option<Whole> = None;
    for (level, goal) in levels.iter().enumerate().rev() {
        let mut next = Level::new(goal.wide, level);
        for z in 0..goal.deep() {
            for x in 0..goal.wide {
                let expected = next.expect(made.as_ref(), x, z);
                let more = goal.cells[z * goal.wide + x] - expected;
                let steps = (more + step / 2).div_euclid(step);
                next.kinds(x, z).write(steps, to, &mut next.odds);
                next.add(expected, steps, step);
            }
        }
        made = Some(next.made);
    }
}

/// `None` if there is too little, or it can't be.
pub(crate) fn unpack(wide: usize, deep: usize, step: i32, from: &mut Reader) -> Option<Whole> {
    let mut made: Option<Whole> = None;
    for level in (0..=TIMES).rev() {
        let mut next = Level::new(wide >> level, level);
        for z in 0..deep >> level {
            for x in 0..wide >> level {
                let expected = next.expect(made.as_ref(), x, z);
                let steps = next.kinds(x, z).read(from, &mut next.odds)?;
                next.add(expected, steps, step);
            }
            if from.over() {
                return None;
            }
        }
        made = Some(next.made);
    }
    made
}

/// One level while it is made, cell by cell.
struct Level {
    made: Whole,
    steps: Vec<i32>,
    odds: Vec<u16>,
    coarsest: bool,
}

impl Level {
    fn new(wide: usize, level: usize) -> Self {
        Self {
            made: Whole {
                wide,
                cells: Vec::new(),
            },
            steps: Vec::new(),
            odds: vec![EVEN; KINDS * (LONG + 1)],
            coarsest: level == TIMES,
        }
    }

    fn expect(&self, above: Option<&Whole>, x: usize, z: usize) -> i32 {
        let cells = &self.made.cells;
        match above {
            Some(above) if !self.coarsest => above.expect(x, z),
            _ if x > 0 => cells[cells.len() - 1],
            _ if z > 0 => cells[cells.len() - self.made.wide],
            _ => 0,
        }
    }

    /// Where land differs much from the rule it does so beside it too.
    fn kinds(&self, x: usize, z: usize) -> Kind {
        let wide = self.made.wide;
        let at = |i: usize, j: usize| {
            let known = x + 1 >= i && x + 1 - i < wide && z >= j;
            let n = known.then(|| (z - j) * wide + x + 1 - i);
            n.and_then(|n| self.steps.get(n))
                .map_or(0, |v| v.unsigned_abs().min(99))
        };
        let near = 2 * at(2, 0) + 2 * at(1, 1) + at(0, 1) + at(2, 1) + at(3, 0) + at(1, 2);
        Kind(match near {
            0..=6 => near as usize,
            7..=9 => 7,
            10..=14 => 8,
            15..=24 => 9,
            25..=50 => 10,
            _ => 11,
        })
    }

    fn add(&mut self, expected: i32, steps: i32, step: i32) {
        let sum = i64::from(expected) + i64::from(steps) * i64::from(step);
        self.made.cells.push(sum.clamp(-2 * MOST, 2 * MOST) as i32);
        self.steps.push(steps);
    }
}

const KINDS: usize = 12;
/// Up to so many steps are counted one by one.
const LONG: usize = 14;

#[derive(Clone, Copy)]
struct Kind(usize);

impl Kind {
    fn write(self, steps: i32, to: &mut Writer, odds: &mut [u16]) {
        let count = steps.unsigned_abs();
        for n in 0..LONG as u32 {
            to.bit(&mut odds[self.0 * (LONG + 1) + n as usize], count > n);
            if count <= n {
                break;
            }
        }
        if count >= LONG as u32 {
            let more = count - LONG as u32 + 1;
            let bits = 31 - more.leading_zeros();
            (0..bits).for_each(|_| to.even(true));
            to.even(false);
            (0..bits).rev().for_each(|b| to.even(more >> b & 1 == 1));
        }
        if count > 0 {
            to.even(steps < 0);
        }
    }

    fn read(self, from: &mut Reader, odds: &mut [u16]) -> Option<i32> {
        let mut count = 0;
        while count < LONG && from.bit(&mut odds[self.0 * (LONG + 1) + count]) {
            count += 1;
        }
        let mut count = count as i32;
        if count == LONG as i32 {
            let mut bits = 0;
            while from.even() {
                bits += 1;
                if bits > 25 {
                    return None;
                }
            }
            let more = (0..bits).fold(1, |v, _| v << 1 | i32::from(from.even()));
            count += more - 1;
        }
        Some(if count > 0 && from.even() {
            -count
        } else {
            count
        })
    }
}

/// Odds of 2048 that a bit is not set.
const EVEN: u16 = 1024;
const TOP: u32 = 1 << 24;

/// Bits in as little room as their odds allow: a range coder, as in LZMA.
pub(crate) struct Writer {
    low: u64,
    range: u32,
    held: u8,
    count: usize,
    bytes: Vec<u8>,
}

impl Writer {
    pub fn new() -> Self {
        Self {
            low: 0,
            range: u32::MAX,
            held: 0,
            count: 1,
            bytes: Vec::new(),
        }
    }

    fn bit(&mut self, odds: &mut u16, set: bool) {
        let part = (self.range >> 11) * u32::from(*odds);
        self.part(part, set);
        learn(odds, set);
    }

    fn even(&mut self, set: bool) {
        self.part(self.range >> 1, set);
    }

    fn part(&mut self, part: u32, set: bool) {
        if set {
            self.low += u64::from(part);
            self.range -= part;
        } else {
            self.range = part;
        }
        while self.range < TOP {
            self.range <<= 8;
            self.shift();
        }
    }

    fn shift(&mut self) {
        if self.low < 0xff00_0000 || self.low > 0xffff_ffff {
            let over = (self.low >> 32) as u8;
            self.bytes.push(self.held.wrapping_add(over));
            let more = std::iter::repeat_n(0xff_u8.wrapping_add(over), self.count - 1);
            self.bytes.extend(more);
            self.count = 0;
            self.held = (self.low >> 24) as u8;
        }
        self.count += 1;
        self.low = (self.low & 0x00ff_ffff) << 8;
    }

    pub fn done(mut self) -> Vec<u8> {
        (0..5).for_each(|_| self.shift());
        self.bytes
    }
}

pub(crate) struct Reader<'a> {
    bytes: &'a [u8],
    next: usize,
    range: u32,
    code: u32,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        let mut new = Self {
            bytes,
            next: 0,
            range: u32::MAX,
            code: 0,
        };
        (0..5).for_each(|_| new.take());
        new
    }

    fn take(&mut self) {
        let byte = self.bytes.get(self.next).copied().unwrap_or(0);
        self.next += 1;
        self.code = self.code << 8 | u32::from(byte);
    }

    /// Was more read than there is?
    fn over(&self) -> bool {
        self.next > self.bytes.len()
    }

    /// Was all of it read, and no more?
    pub fn ended(&self) -> bool {
        self.next == self.bytes.len()
    }

    fn bit(&mut self, odds: &mut u16) -> bool {
        let set = self.part((self.range >> 11) * u32::from(*odds));
        learn(odds, set);
        set
    }

    fn even(&mut self) -> bool {
        self.part(self.range >> 1)
    }

    fn part(&mut self, part: u32) -> bool {
        let set = self.code >= part;
        if set {
            self.code -= part;
            self.range -= part;
        } else {
            self.range = part;
        }
        while self.range < TOP {
            self.range <<= 8;
            self.take();
        }
        set
    }
}

fn learn(odds: &mut u16, set: bool) {
    if set {
        *odds -= *odds >> 5;
    } else {
        *odds += (2048 - *odds) >> 5;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hills(wide: usize, deep: usize) -> Whole {
        let one = |x: usize, z: usize| {
            let [x, z] = [x, z].map(|v| v as f64);
            let cliff = if x + z > 70.0 { 900.0 } else { 0.0 };
            (3000.0 * (x / 17.0).sin() * (z / 23.0).cos() + cliff) as i32
        };
        let places = (0..deep).flat_map(|z| (0..wide).map(move |x| (x, z)));
        Whole {
            wide,
            cells: places.map(|(x, z)| one(x, z)).collect(),
        }
    }

    fn packed(grid: &Whole, step: i32) -> Vec<u8> {
        let mut to = Writer::new();
        pack(grid, step, &mut to);
        to.done()
    }

    #[test]
    fn nothing_is_off_by_more_than_half_a_step() {
        let grid = hills(96, 64);
        for step in [1, 2, 7, 64, 500] {
            let bytes = packed(&grid, step);
            let mut from = Reader::new(&bytes);
            let back = unpack(96, 64, step, &mut from).expect("it is whole");
            assert!(from.ended());
            let off = grid
                .cells
                .iter()
                .zip(&back.cells)
                .map(|(a, b)| (a - b).abs());
            assert!(off.max().expect("some") <= step / 2, "{step}");
        }
    }

    #[test]
    fn a_plain_takes_next_to_nothing() {
        let plain = Whole {
            wide: 512,
            cells: vec![400; 512 * 512],
        };
        let bytes = packed(&plain, 1).len();
        assert!(bytes < 1024, "{bytes}");
    }

    #[test]
    fn large_numbers_come_back() {
        let mut grid = hills(16, 16);
        grid.cells[37] = 8_000_000;
        grid.cells[38] = -8_000_000;
        let bytes = packed(&grid, 1);
        assert_eq!(unpack(16, 16, 1, &mut Reader::new(&bytes)), Some(grid));
    }

    #[test]
    fn half_of_it_is_refused() {
        let bytes = packed(&hills(96, 64), 1);
        let half = &bytes[..bytes.len() / 2];
        assert_eq!(unpack(96, 64, 1, &mut Reader::new(half)), None);
    }
}
