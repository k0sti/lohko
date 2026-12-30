//! Land as it is somewhere on Earth: heights that were measured, what covers the ground, trees
//! one by one, and buildings by their outlines. Finer than the cells of a [`crate::drawn::Map`],
//! and nothing in it is made up but the grain, the small plants and the trees of its forests.
//!
//! A file begins with [`MAGIC`] and little-endian numbers of 32 bits: its low corner in metres
//! (x, z), how many heights there are along x and along z (whole numbers of 16), how far they are
//! apart in metres, how many cells of cover a metre has along a side, the water level of its lakes
//! in 1/16 m over the sea, what is around it (its class, its height in 1/16 m, and how far it goes
//! up and down from that, in 1/16 m), the number of trees, that of numbers for the buildings, and
//! the bytes of the heights and those of the cover. Then come the heights, the cover, the trees and
//! the buildings.
//!
//! - Heights are in 1/16 m over the sea, in the middle of squares, row by row to larger z: 16 bits
//!   each, or packed if they take other than two bytes each.
//! - The cover is runs: a class and how often it comes, less one, 7 bits to a byte with the lowest
//!   first. The class 255 stands for what the row before has there.
//! - A tree is x and z in 1/8 m from the corner, its kind (see [`TREES`]), and height and width of
//!   its crown in 1/16 m: five numbers.
//! - A building is as [`Building::read`] has it.

use std::sync::Arc;

use lohko_render::chunk::MARGIN;

use crate::{
    city::Cover,
    landscape::{Climate, noise, ramp},
    materials::{
        ASPHALT, DIRT, GRASS, IRON, MARKING, MASONRY, PAVING, PLANKS, ROOFING, SAND, STONE, WATER,
    },
    packed::{Reader, Whole, Writer, pack, unpack},
    plants::{Species, cells::Wood},
    terrain::{CHUNK_CELLS, METRE, SEA, SEA_METRES},
};

pub const MAGIC: &[u8] = b"lohko-real/1";
/// Heights are in so many parts of a metre.
const PARTS: i32 = 16;
const HEADER: usize = 14;
/// Cells of cover, at most: 4 km by 4 km with one for each metre has 16 million.
const MOST: usize = 1 << 25;
/// Within so many metres of its border it goes over into what is around it.
const EDGE: f64 = 500.0;

/// What covers the ground, and what grows on it.
pub(crate) struct Class {
    pub material: u16,
    pub color: [f32; 3],
    /// How much the colour differs from place to place.
    pub patchy: f32,
    /// Times the usual number of trees, of bushes and of grass.
    plants: [f32; 3],
    /// Is it as wet as a forest is?
    wooded: bool,
    /// How much higher it is than what was measured, in metres: a kerb.
    rise: f64,
}

const fn class(material: u16, color: [f32; 3], patchy: f32, plants: [f32; 3]) -> Class {
    Class {
        material,
        color,
        patchy,
        plants,
        wooded: false,
        rise: 0.0,
    }
}

const fn raised(class: Class) -> Class {
    Class {
        rise: 0.125,
        ..class
    }
}

pub const SEA_CLASS: u8 = 15;
pub const LAKE: u8 = 16;

const BARE: [f32; 3] = [0.0; 3];

/// By their numbers in the file.
pub(crate) const CLASSES: [Class; 25] = [
    // 0: a forest.
    Class {
        wooded: true,
        ..class(GRASS, [82.0, 104.0, 56.0], 0.24, [1.0, 1.0, 0.5])
    },
    // 1: a field.
    class(GRASS, [168.0, 158.0, 92.0], 0.08, [0.0, 0.0, 0.3]),
    // 2: a meadow.
    class(GRASS, [124.0, 146.0, 74.0], 0.16, [0.0, 0.25, 1.0]),
    // 3: a lawn.
    class(GRASS, [104.0, 152.0, 72.0], 0.08, [0.0, 0.0, 0.12]),
    // 4: a park.
    class(GRASS, [98.0, 142.0, 68.0], 0.12, [0.0, 0.12, 0.3]),
    // 5: bare rock.
    class(STONE, [140.0, 134.0, 128.0], 0.2, [0.0, 0.1, 0.0]),
    // 6: a bog.
    class(GRASS, [126.0, 124.0, 62.0], 0.25, [0.12, 0.6, 1.0]),
    // 7: sand.
    class(SAND, [212.0, 194.0, 148.0], 0.06, BARE),
    // 8: gravel.
    class(STONE, [158.0, 150.0, 138.0], 0.07, BARE),
    // 9: earth, as on a path.
    class(DIRT, [136.0, 110.0, 80.0], 0.12, BARE),
    // 10: asphalt.
    class(ASPHALT, [86.0, 87.0, 92.0], 0.05, BARE),
    // 11: paving, as beside a street.
    raised(class(PAVING, [166.0, 162.0, 156.0], 0.05, BARE)),
    // 12: cobbles.
    class(PAVING, [138.0, 130.0, 122.0], 0.1, BARE),
    // 13: paint on a street.
    class(MARKING, [222.0, 220.0, 212.0], 0.0, BARE),
    // 14: ballast under rails.
    class(STONE, [116.0, 104.0, 96.0], 0.12, BARE),
    // 15: the sea.
    class(WATER, [52.0, 104.0, 158.0], 0.0, BARE),
    // 16: a lake.
    class(STONE, [92.0, 84.0, 70.0], 0.1, BARE),
    // 17: planks.
    class(PLANKS, [156.0, 128.0, 94.0], 0.06, BARE),
    // 18: the ground under a building.
    class(STONE, [150.0, 146.0, 140.0], 0.0, BARE),
    // 19: a garden.
    class(GRASS, [106.0, 142.0, 70.0], 0.2, [0.0, 0.6, 0.6]),
    // 20: rails.
    class(IRON, [96.0, 92.0, 90.0], 0.0, BARE),
    // 21: a running track.
    class(PAVING, [176.0, 84.0, 66.0], 0.03, BARE),
    // 22: a pitch.
    class(GRASS, [72.0, 136.0, 76.0], 0.03, BARE),
    // 23: bricks.
    class(PAVING, [160.0, 104.0, 84.0], 0.06, BARE),
    // 24: rock under a forest.
    Class {
        wooded: true,
        ..class(STONE, [118.0, 122.0, 96.0], 0.3, [0.45, 0.6, 0.0])
    },
];

/// A number of a file as a class.
pub(crate) fn class_of(n: u8) -> &'static Class {
    &CLASSES[usize::from(n)]
}

/// The kinds of trees in a file: what stands for them, and the colour of their leaves.
pub(crate) const TREES: [(Species, [f32; 3]); 7] = [
    (Species::Oak, [98.0, 140.0, 62.0]),
    (Species::Birch, [134.0, 160.0, 72.0]),
    (Species::Spruce, [58.0, 96.0, 58.0]),
    (Species::Pine, [84.0, 116.0, 70.0]),
    // A maple in autumn.
    (Species::Oak, [222.0, 140.0, 48.0]),
    (Species::Shrub, [92.0, 128.0, 60.0]),
    // An apple tree, or another low one.
    (Species::Oak, [116.0, 146.0, 70.0]),
];

/// A tree with a place of its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Lone {
    /// In metres from the corner of the world.
    pub at: [f64; 2],
    pub kind: u8,
    /// In metres.
    pub tall: f32,
    pub wide: f32,
}

/// Along a side of the squares by which trees and buildings are found, in metres.
const NEAR: i32 = 64;
/// No crown reaches farther from its trunk, in metres.
const CROWN: f64 = 12.0;

#[derive(Debug)]
pub struct Real {
    corner: [i32; 2],
    /// Heights along x and along z.
    sides: [usize; 2],
    spacing: i32,
    fine: i32,
    lakes: f32,
    around: Around,
    heights: Vec<i16>,
    cover: Vec<u8>,
    trees: Vec<Lone>,
    buildings: Vec<Building>,
    /// Which trees and buildings are in each square of [`NEAR`].
    lone: Vec<Vec<u32>>,
    built: Vec<Vec<u32>>,
}

#[derive(Clone, Copy, Debug)]
struct Around {
    class: u8,
    height: f64,
    relief: f64,
}

fn word(bytes: &[u8], n: usize) -> Option<i32> {
    let four = bytes.get(4 * n..4 * n + 4)?;
    Some(i32::from_le_bytes(four.try_into().ok()?))
}

/// All of the runs of a cover.
fn unroll(bytes: &[u8], wide: usize, count: usize) -> Option<Vec<u8>> {
    let mut cover: Vec<u8> = Vec::with_capacity(count);
    let mut rest = bytes.iter();
    while let Some(&class) = rest.next() {
        let (mut long, mut shift) = (1usize, 0);
        loop {
            let byte = *rest.next()?;
            long += usize::from(byte & 127) << shift;
            shift += 7;
            if byte < 128 {
                break;
            }
            if shift > 28 {
                return None;
            }
        }
        if long > count - cover.len() {
            return None;
        }
        if class == 255 {
            let from = cover.len().checked_sub(wide)?;
            for n in from..from + long {
                cover.push(cover[n]);
            }
        } else {
            if usize::from(class) >= CLASSES.len() {
                return None;
            }
            cover.resize(cover.len() + long, class);
        }
    }
    (cover.len() == count).then_some(cover)
}

fn roll(cover: &[u8], wide: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut n = 0;
    while n < cover.len() {
        let same = |of: &dyn Fn(usize) -> bool| (n..cover.len()).take_while(|k| of(*k)).count();
        let own = same(&|k| cover[k] == cover[n]);
        let above = if n < wide {
            0
        } else {
            same(&|k| cover[k] == cover[k - wide])
        };
        let (class, long) = if above >= own {
            (255, above)
        } else {
            (cover[n], own)
        };
        bytes.push(class);
        let mut left = long - 1;
        while left >= 128 {
            bytes.push(left as u8 & 127 | 128);
            left >>= 7;
        }
        bytes.push(left as u8);
        n += long;
    }
    bytes
}

impl Real {
    /// Read a file.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let rest = bytes.strip_prefix(MAGIC)?;
        let mut head = [0; HEADER];
        for (n, v) in head.iter_mut().enumerate() {
            *v = word(rest, n)?;
        }
        let [
            x,
            z,
            wide,
            deep,
            spacing,
            fine,
            lakes,
            class,
            height,
            relief,
            trees,
            numbers,
            high,
            runs,
        ] = head;
        let metres = 1 << 20;
        let fits = [x, z].iter().all(|v| *v >= 0 && v % 32 == 0)
            && [wide, deep]
                .iter()
                .all(|v| (16..=8192).contains(v) && v % 16 == 0)
            && (1..=32).contains(&spacing)
            && (1..=8).contains(&fine)
            && METRE % fine == 0
            && [lakes, height, relief].iter().all(|v| v.abs() < metres)
            && (0..CLASSES.len() as i32).contains(&class)
            && [trees, numbers, high, runs]
                .iter()
                .all(|v| (0..1 << 28).contains(v));
        if !fits {
            return None;
        }
        let sides = [wide as usize, deep as usize];
        let across = sides.map(|v| v * (spacing * fine) as usize);
        let count = across[0].checked_mul(across[1]).filter(|c| *c <= MOST)?;
        let rest = &rest[4 * HEADER..];
        let (packed, rest) = rest.split_at_checked(high as usize)?;
        let (runs, rest) = rest.split_at_checked(runs as usize)?;
        let heights = if packed.len() == 2 * sides[0] * sides[1] {
            let two = packed.chunks_exact(2);
            two.map(|b| i16::from_le_bytes([b[0], b[1]])).collect()
        } else {
            let mut from = Reader::new(packed);
            let whole = unpack(sides[0], sides[1], 1, &mut from)?;
            let small = whole.cells.into_iter().map(|v| i16::try_from(v).ok());
            small.collect::<Option<Vec<_>>>()?
        };
        let cover = unroll(runs, across[0], count)?;
        let corner = [x, z];
        let one = |n: usize| {
            let [x, z, kind, tall, wide] = [0, 1, 2, 3, 4].map(|k| word(rest, 5 * n + k));
            let kind = u8::try_from(kind?).ok()?;
            let at = [x?, z?];
            let inside = (0..2).all(|a| (0..sides[a] as i32 * spacing * METRE).contains(&at[a]));
            let metres = |v: i32| v as f32 / PARTS as f32;
            let sizes = [tall?, wide?].map(metres);
            let fits = inside
                && usize::from(kind) < TREES.len()
                && sizes.iter().all(|v| (0.25..=60.0).contains(v));
            fits.then(|| Lone {
                at: [0, 1].map(|a| f64::from(corner[a]) + f64::from(at[a]) / f64::from(METRE)),
                kind,
                tall: sizes[0],
                wide: sizes[1],
            })
        };
        let trees = (0..trees as usize).map(one).collect::<Option<Vec<_>>>()?;
        let rest = rest.get(20 * trees.len()..)?;
        if rest.len() != 4 * numbers as usize {
            return None;
        }
        let words: Vec<i32> = (0..numbers as usize)
            .filter_map(|n| word(rest, n))
            .collect();
        let mut left = &words[..];
        let mut buildings = Vec::new();
        while !left.is_empty() {
            buildings.push(Building::read(&mut left)?);
        }
        let mut real = Self {
            corner,
            sides,
            spacing,
            fine,
            lakes: lakes as f32 / PARTS as f32,
            around: Around {
                class: class as u8,
                height: f64::from(height) / f64::from(PARTS),
                relief: f64::from(relief) / f64::from(PARTS),
            },
            heights,
            cover,
            trees,
            buildings,
            lone: Vec::new(),
            built: Vec::new(),
        };
        real.sort();
        Some(real)
    }

    /// The same land as it was read, with its heights packed.
    pub fn write(&self) -> Vec<u8> {
        let mut to = Writer::new();
        let cells = self.heights.iter().map(|h| i32::from(*h)).collect();
        let wide = self.sides[0];
        pack(&Whole { wide, cells }, 1, &mut to);
        let mut heights = to.done();
        if heights.len() == 2 * self.heights.len() {
            // That many bytes would say that they aren't packed.
            heights = self.heights.iter().flat_map(|h| h.to_le_bytes()).collect();
        }
        let runs = roll(&self.cover, wide * (self.spacing * self.fine) as usize);
        let words: Vec<i32> = self.buildings.iter().flat_map(Building::write).collect();
        let parts = |v: f64| (v * f64::from(PARTS)).round() as i32;
        let head: [i32; HEADER] = [
            self.corner[0],
            self.corner[1],
            self.sides[0] as i32,
            self.sides[1] as i32,
            self.spacing,
            self.fine,
            parts(f64::from(self.lakes)),
            i32::from(self.around.class),
            parts(self.around.height),
            parts(self.around.relief),
            self.trees.len() as i32,
            words.len() as i32,
            heights.len() as i32,
            runs.len() as i32,
        ];
        let trees = self.trees.iter().flat_map(|t| {
            let [x, z] = [0, 1]
                .map(|a| ((t.at[a] - f64::from(self.corner[a])) * f64::from(METRE)).round() as i32);
            [
                x,
                z,
                i32::from(t.kind),
                parts(f64::from(t.tall)),
                parts(f64::from(t.wide)),
            ]
        });
        let mut bytes = MAGIC.to_vec();
        bytes.extend(head.into_iter().flat_map(i32::to_le_bytes));
        bytes.extend(heights);
        bytes.extend(runs);
        bytes.extend(trees.chain(words).flat_map(i32::to_le_bytes));
        bytes
    }

    /// Note in which squares things are.
    fn sort(&mut self) {
        let [wide, deep] = self.squares();
        self.lone = vec![Vec::new(); (wide * deep) as usize];
        self.built = self.lone.clone();
        for (n, tree) in self.trees.iter().enumerate() {
            let [x, z] = [0, 1].map(|a| (tree.at[a] as i32 - self.corner[a]) / NEAR);
            self.lone[(z * wide + x) as usize].push(n as u32);
        }
        for (n, building) in self.buildings.iter().enumerate() {
            let [low, high] = building.bounds;
            let [xs, zs] = [0, 1].map(|a| {
                let of = |v: i32| v.div_euclid(NEAR * METRE).clamp(0, [wide, deep][a] - 1);
                of(low[a])..=of(high[a])
            });
            for z in zs {
                for x in xs.clone() {
                    self.built[(z * wide + x) as usize].push(n as u32);
                }
            }
        }
    }

    /// How many squares of [`NEAR`] it has along each side.
    fn squares(&self) -> [i32; 2] {
        self.sides
            .map(|v| (v as i32 * self.spacing + NEAR - 1) / NEAR)
    }

    /// The numbers in those of `lists` that a square reaches, in metres from the corner of the
    /// world, each once.
    fn found(&self, lists: &[Vec<u32>], low: [f64; 2], high: [f64; 2]) -> Vec<u32> {
        let most = self.squares();
        let [xs, zs] = [0, 1].map(|a| {
            let of = |v: f64| ((v - f64::from(self.corner[a])) / f64::from(NEAR)).floor() as i32;
            of(low[a]).max(0)..(of(high[a]) + 1).min(most[a])
        });
        let mut all: Vec<u32> = zs
            .flat_map(|z| xs.clone().map(move |x| (z * most[0] + x) as usize))
            .flat_map(|n| &lists[n])
            .copied()
            .collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// Its low corner, in metres from that of the world.
    pub fn corner(&self) -> [i32; 2] {
        self.corner
    }

    /// In metres.
    pub fn sizes(&self) -> [f64; 2] {
        self.sides.map(|v| (v as i32 * self.spacing).into())
    }

    fn high(&self, x: i32, z: i32) -> f64 {
        let [x, z] = [(x, 0), (z, 1)].map(|(v, a)| v.clamp(0, self.sides[a] as i32 - 1) as usize);
        f64::from(self.heights[z * self.sides[0] + x]) / f64::from(PARTS)
    }

    fn covered(&self, x: i32, z: i32) -> u8 {
        let across = self.sides.map(|v| v as i32 * self.spacing * self.fine);
        let [x, z] = [(x, 0), (z, 1)].map(|(v, a)| v.clamp(0, across[a] - 1));
        self.cover[(z * across[0] + x) as usize]
    }

    /// What is on the ground at a place in metres from its corner. Borders between cells are
    /// cut off, so that they run straight at any angle.
    fn class_at(&self, inside: [f64; 2], step: f64) -> u8 {
        let at = inside.map(|v| v * f64::from(self.fine));
        let whole = |v: f64| (v.floor() as i32, v - v.floor());
        if step * f64::from(self.fine) > 1.0 {
            return self.covered(whole(at[0]).0, whole(at[1]).0);
        }
        let [(x, u), (z, v)] = at.map(|v| whole(v - 0.5));
        let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(i, j)| {
            let share = |on: i32, by: f64| if on == 1 { by } else { 1.0 - by };
            (self.covered(x + i, z + j), share(i, u) * share(j, v))
        });
        if four.iter().all(|f| f.0 == four[0].0) {
            return four[0].0;
        }
        let of = |class: u8| -> f64 { four.iter().filter(|f| f.0 == class).map(|f| f.1).sum() };
        let mut best = (four[0].0, of(four[0].0));
        for (class, _) in &four[1..] {
            let share = of(*class);
            if share > best.1 {
                best = (*class, share);
            }
        }
        best.0
    }

    /// Height in metres over the bottom of the world, and what is there.
    pub(crate) fn ground(&self, x: f64, z: f64, step: f64) -> (f64, Climate) {
        let from = [x, z];
        let inside = [0, 1].map(|a| from[a] - f64::from(self.corner[a]));
        let sizes = self.sizes();
        let out = [0, 1].map(|a| (-inside[a]).max(inside[a] - sizes[a]).max(0.0));
        let out = (out[0] * out[0] + out[1] * out[1]).sqrt() / EDGE;
        let [(i, u), (j, v)] = inside.map(|v| {
            let at = v / f64::from(self.spacing) - 0.5;
            let at = at.clamp(-1.0, 1e6);
            (at.floor() as i32, at - at.floor())
        });
        let row = |j: i32| self.high(i, j) * (1.0 - u) + self.high(i + 1, j) * u;
        let mut height = row(j) * (1.0 - v) + row(j + 1) * v;
        // What is between samples counts as what is in the middle.
        let half = if step > 1.0 { step / 2.0 } else { 0.0 };
        let mut number = self.class_at(inside.map(|v| v + half), step);
        if out > 0.0 {
            let far = self.around.height
                + self.around.relief
                    * (noise(x / 900.0, z / 900.0, 31) + 0.4 * noise(x / 260.0, z / 260.0, 32));
            let share = ramp(out, 0.0, 1.0);
            height += (far - height) * share;
            number = self.around.class;
        }
        let class = class_of(number);
        if step <= 0.5 {
            height += class.rise;
        }
        let lake = out <= 0.0 && {
            let far = step.max(3.0);
            number == LAKE
                || [[-far, 0.0], [far, 0.0], [0.0, -far], [0.0, far]]
                    .iter()
                    .any(|by| self.class_at([0, 1].map(|a| inside[a] + by[a]), 9.0) == LAKE)
        };
        let climate = Climate {
            above: height as f32,
            temperature: 0.41,
            moisture: if class.wooded { 0.75 } else { 0.3 },
            groves: noise(x / 300.0, z / 300.0, 33) as f32,
            fresh: lake.then_some(self.lakes),
            boulder: None,
            plants: class.plants,
            cover: Cover::Real(number),
            ..Climate::default()
        };
        (SEA_METRES + height, climate)
    }

    /// Its trees that may reach into a square, as samples so far apart in metres show them: of
    /// those that are small in it only some, which are larger.
    pub(crate) fn trees(&self, low: [f64; 2], high: [f64; 2], step: f64) -> Vec<Lone> {
        let (every, more) = match step {
            s if s <= 2.0 => (1, 1.0),
            s if s <= 4.0 => (2, 1.2),
            s if s <= 8.0 => (4, 1.45),
            _ => return Vec::new(),
        };
        let wide = [low.map(|v| v - CROWN * 1.5), high.map(|v| v + CROWN * 1.5)];
        let numbers = self.found(&self.lone, wide[0], wide[1]);
        let some = numbers.into_iter().filter(|n| n % every == 0);
        some.map(|n| {
            let tree = self.trees[n as usize];
            Lone {
                tall: tree.tall * (1.0 + (more - 1.0) * 0.3),
                wide: tree.wide * more,
                ..tree
            }
        })
        .collect()
    }

    /// What stands in a column of chunks with this corner, in finest cells.
    pub(crate) fn standing(self: &Arc<Self>, corner: [i32; 2], step: i32) -> Option<Standing> {
        Standing::new(self, corner, step)
    }
}

/// How a wall looks.
const PLAIN: i32 = 0;
/// Windows in rows.
const WINDOWS: i32 = 1;
/// Mostly glass.
const GLASSY: i32 = 2;
/// With a shop below the windows.
const SHOPS: i32 = 3;
/// Planks, for piers and decks.
const DECK: i32 = 4;

/// The forms of roofs.
const FLAT: i32 = 0;
/// It rises from all sides.
const HIP: i32 = 1;
/// It has a ridge.
const GABLE: i32 = 2;
const DOME: i32 = 3;
/// It rises to a point.
const CONE: i32 = 4;
/// It rises from one side to the other.
const SHED: i32 = 5;

type Color = [u8; 3];

/// A form that goes straight up from its outline, under a roof. Lengths are in finest cells, and
/// heights over the sea.
#[derive(Clone, Debug, PartialEq)]
struct Building {
    low: i32,
    /// Where the roof begins.
    high: i32,
    /// How much higher the roof is than its edge.
    rise: i32,
    look: i32,
    roof: i32,
    /// Of the walls, the roof and the glass.
    colors: [i32; 3],
    /// How high a storey is.
    storey: i32,
    /// For a hip, how far from the edge it is highest. For a dome or a cone, its radius. For a
    /// ridge, how far from it the edges are. For a shed, how far it is across.
    run: i32,
    /// Its middle, for a dome or a cone. Else the way across the ridge or up the shed, in 1/4096.
    way: [i32; 2],
    /// Where the ridge or the low edge of a shed is that way.
    off: i32,
    /// From the corner of the land. The first ring is its outline, and others are holes.
    rings: Vec<Vec<[i32; 2]>>,
    bounds: [[i32; 2]; 2],
}

const BUILDING: usize = 14;

impl Building {
    /// Fourteen numbers: how many rings it has, its bottom, where the roof begins and how much that rises,
    /// the look of its walls, the form of its roof, three colours as 0xRRGGBB, the height of a
    /// storey, and four about the roof (see the fields). For each ring then the number of its
    /// corners, and x and z of each.
    fn read(from: &mut &[i32]) -> Option<Self> {
        let (head, mut rest) = from.split_first_chunk::<BUILDING>()?;
        let [
            count,
            low,
            high,
            rise,
            look,
            roof,
            wall,
            top,
            glass,
            storey,
            run,
            x,
            z,
            off,
        ] = *head;
        let usual = |v: &i32| v.abs() < 1 << 20;
        let fits = (1..=256).contains(&count)
            && low < high
            && rise >= 0
            && [low, high, rise, run, x, z, off].iter().all(usual)
            && (PLAIN..=DECK).contains(&look)
            && (FLAT..=SHED).contains(&roof)
            && (8..=1 << 12).contains(&storey)
            && (roof == FLAT || run > 0);
        if !fits {
            return None;
        }
        let mut rings = Vec::new();
        for _ in 0..count {
            let (corners, more) = rest.split_first()?;
            let corners = usize::try_from(*corners)
                .ok()
                .filter(|c| (3..1 << 16).contains(c))?;
            let (own, more) = more.split_at_checked(2 * corners)?;
            if !own.iter().all(usual) {
                return None;
            }
            rings.push(own.chunks_exact(2).map(|p| [p[0], p[1]]).collect());
            rest = more;
        }
        *from = rest;
        let first: &Vec<[i32; 2]> = &rings[0];
        let end = |a: usize| {
            let along = || first.iter().map(move |p| p[a]);
            [along().min().unwrap_or(0), along().max().unwrap_or(0)]
        };
        let [xs, zs] = [end(0), end(1)];
        Some(Self {
            low,
            high,
            rise,
            look,
            roof,
            colors: [wall, top, glass],
            storey,
            run,
            way: [x, z],
            off,
            bounds: [[xs[0], zs[0]], [xs[1], zs[1]]],
            rings,
        })
    }

    fn write(&self) -> Vec<i32> {
        let mut words = vec![
            self.rings.len() as i32,
            self.low,
            self.high,
            self.rise,
            self.look,
            self.roof,
            self.colors[0],
            self.colors[1],
            self.colors[2],
            self.storey,
            self.run,
            self.way[0],
            self.way[1],
            self.off,
        ];
        for ring in &self.rings {
            words.push(ring.len() as i32);
            words.extend(ring.iter().flatten());
        }
        words
    }

    fn top(&self) -> i32 {
        self.high + self.rise
    }

    fn color(&self, n: usize) -> Color {
        [16, 8, 0].map(|by| (self.colors[n] >> by) as u8)
    }

    /// A point of its plan: None if it is outside.
    fn point(&self, [x, z]: [f32; 2]) -> Option<Point> {
        let mut inside = false;
        let mut best = Point {
            deep: f32::INFINITY,
            along: 0.0,
            long: 0.0,
            roof: 0.0,
        };
        for ring in &self.rings {
            let mut before = ring[ring.len() - 1].map(|v| v as f32);
            for corner in ring {
                let own = corner.map(|v| v as f32);
                let ([ax, az], [bx, bz]) = (before, own);
                if (az > z) != (bz > z) && x < (bx - ax) * (z - az) / (bz - az) + ax {
                    inside = !inside;
                }
                let (dx, dz) = (bx - ax, bz - az);
                let square = dx * dx + dz * dz;
                if square > 0.0 {
                    let t = (((x - ax) * dx + (z - az) * dz) / square).clamp(0.0, 1.0);
                    let (ox, oz) = (x - ax - t * dx, z - az - t * dz);
                    let far = (ox * ox + oz * oz).sqrt();
                    if far < best.deep {
                        let long = square.sqrt();
                        (best.deep, best.along, best.long) = (far, t * long, long);
                    }
                }
                before = own;
            }
        }
        if !inside {
            return None;
        }
        best.roof = self.over([x, z], best.deep);
        Some(best)
    }

    /// How much higher the roof is at a point than at its edge.
    fn over(&self, [x, z]: [f32; 2], deep: f32) -> f32 {
        let (rise, run) = (self.rise as f32, self.run.max(1) as f32);
        let way = self.way.map(|v| v as f32);
        let across = (x * way[0] + z * way[1]) / 4096.0 - self.off as f32;
        let middle = || {
            let [dx, dz] = [x - way[0], z - way[1]];
            ((dx * dx + dz * dz).sqrt() / run).min(1.0)
        };
        match self.roof {
            HIP => rise * (deep / run).min(1.0),
            GABLE => rise * (1.0 - across.abs() / run).max(0.0),
            DOME => rise * (1.0 - middle() * middle()).sqrt(),
            CONE => rise * (1.0 - middle()),
            SHED => rise * (across / run).clamp(0.0, 1.0),
            _ => 0.0,
        }
    }

    /// What is at a height over a point, as cells so wide show it.
    fn at(&self, point: &Point, y: f32, step: i32) -> Option<(u16, Color)> {
        let top = self.high as f32 + point.roof;
        if y >= top || y < self.low as f32 {
            return None;
        }
        let wide = step as f32;
        let wall = (MASONRY, self.color(0));
        let own = match self.look {
            DECK => (PLANKS, self.color(0)),
            _ => wall,
        };
        let skin = wide.max(3.0);
        if top - y <= skin && (self.roof == FLAT || y >= self.high as f32 - 1.0) {
            // A low wall is around a flat roof, and a gable goes up to the tiles.
            let edge = self.roof == FLAT && point.deep < skin && self.look != DECK;
            return Some(if edge || self.look == DECK {
                own
            } else {
                (ROOFING, self.color(1))
            });
        }
        if y >= self.high as f32 {
            return Some(wall);
        }
        if self.look == PLAIN || self.look == DECK || point.deep >= skin {
            return Some(own);
        }
        Some(self.wall(point, y, step).unwrap_or(wall)).filter(|seen| seen.0 != NOTHING)
    }

    /// What is in the face of a wall, if that is not the wall itself.
    fn wall(&self, point: &Point, y: f32, step: i32) -> Option<(u16, Color)> {
        const BAY: f32 = 24.0;
        let glass = (crate::materials::GLASS, self.color(2));
        // From the eaves down, so that the uppermost storey is whole.
        let under = self.high as f32 - y;
        let storey = self.storey as f32;
        let over = storey - under.rem_euclid(storey);
        let up = y - self.low as f32;
        let bays = (point.long / BAY).floor();
        let corner = (point.long - bays * BAY) / 2.0;
        let along = point.along - corner;
        if bays < 1.0 || !(0.0..bays * BAY).contains(&along) {
            return None;
        }
        let across = along.rem_euclid(BAY);
        // The ground is a metre above the bottom, and rises along a wall.
        let shop = self.look == SHOPS && up < storey + 4.0;
        let [left, sill, head] = match self.look {
            GLASSY => [1.5, 3.0, storey - 1.0],
            _ if shop => [2.0, 5.0, storey - 6.0],
            _ => [6.5, 0.3 * storey, 0.82 * storey],
        };
        if up < 10.0 || across < left || across > BAY - left || over < sill || over > head {
            // A band under the eaves, as light as stone.
            let light = |c: u8| c / 2 + 122;
            let band = self.look != GLASSY && under < 4.0;
            return band.then(|| (MASONRY, self.color(0).map(light)));
        }
        if step <= 1 {
            // Set back a little, in a frame.
            if point.deep < 1.0 {
                return Some((NOTHING, [0; 3]));
            }
            let frame = across - left < 1.0
                || BAY - left - across < 1.0
                || head - over < 1.0
                || self.look != GLASSY && !shop && (across - BAY / 2.0).abs() < 0.75;
            if frame {
                let light = u16::from(self.color(0)[0]) > 215;
                return Some((MASONRY, if light { [92, 90, 88] } else { [232, 228, 218] }));
            }
        }
        Some(glass)
    }
}

/// Stands for a hole in a wall.
const NOTHING: u16 = u16::MAX;

#[derive(Clone, Copy, Debug)]
struct Point {
    /// How far it is from the nearest wall.
    deep: f32,
    /// Where along that wall it is, and how long that is.
    along: f32,
    long: f32,
    /// How much higher the roof is there than at its edge.
    roof: f32,
}

/// Samples along a cell.
const TWO: i32 = 2;
/// Cells along a chunk with its margin.
const ROW: i32 = CHUNK_CELLS as i32 + 2 * MARGIN;
/// Of cells this large, in finest cells, a whole column looks alike.
const COARSE: i32 = 4 * METRE;
/// From these on no building is seen.
const LOST: i32 = 64 * METRE;

/// A building over the samples of a column of chunks.
struct Plot {
    number: u32,
    /// Cells from and up to which it is there, with the margin.
    low: [i32; 2],
    high: [i32; 2],
    /// Four for each of these cells.
    points: Vec<[Option<Point>; 4]>,
}

/// The buildings in a column of chunks.
pub(crate) struct Standing {
    real: Arc<Real>,
    plots: Vec<Plot>,
    /// In finest cells of the world.
    top: i32,
}

impl Standing {
    fn new(real: &Arc<Real>, corner: [i32; 2], step: i32) -> Option<Self> {
        if step >= LOST {
            return None;
        }
        let from = [0, 1].map(|a| corner[a] - real.corner[a] * METRE - MARGIN * step);
        let metres = |v: i32| f64::from(v) / f64::from(METRE);
        let low = corner.map(|v| metres(v - MARGIN * step));
        let high = corner.map(|v| metres(v + (ROW - MARGIN) * step));
        let numbers = real.found(&real.built, low, high);
        let mut plots = Vec::new();
        let mut top = i32::MIN;
        for number in numbers {
            let building = &real.buildings[number as usize];
            let [least, most] = building.bounds;
            let low = [0, 1].map(|a| (least[a] - from[a]).div_euclid(step).max(0));
            let high = [0, 1].map(|a| ((most[a] - from[a]).div_euclid(step) + 1).min(ROW));
            if (0..2).any(|a| low[a] >= high[a]) {
                continue;
            }
            top = top.max(SEA + building.top());
            let mut points = Vec::new();
            for z in low[1]..high[1] {
                for x in low[0]..high[0] {
                    points.push([(0, 0), (1, 0), (0, 1), (1, 1)].map(|(i, j)| {
                        let of = |cell: i32, half: i32, a: usize| {
                            from[a] as f32
                                + (cell as f32 + (half as f32 + 0.5) / TWO as f32) * step as f32
                        };
                        building.point([of(x, i, 0), of(z, j, 1)])
                    }));
                }
            }
            plots.push(Plot {
                number,
                low,
                high,
                points,
            });
        }
        (!plots.is_empty()).then(|| Self {
            real: Arc::clone(real),
            plots,
            top,
        })
    }

    /// Nothing is higher, in finest cells.
    pub fn top(&self) -> i32 {
        self.top
    }

    /// Put it into the cells of the chunk from `bottom` up.
    pub fn fill(&self, wood: &mut Option<Wood>, bottom: i32, step: i32) {
        let bottom = bottom - SEA;
        let end = CHUNK_CELLS as i32 + MARGIN;
        for plot in &self.plots {
            let building = &self.real.buildings[plot.number as usize];
            let row = |v: i32| (v - bottom).div_euclid(step);
            let (first, last) = (
                row(building.low).max(-MARGIN),
                row(building.top()).min(end - 1),
            );
            if first > last {
                continue;
            }
            let wide = plot.high[0] - plot.low[0];
            for (n, points) in plot.points.iter().enumerate() {
                if points.iter().all(Option::is_none) {
                    continue;
                }
                let n = n as i32;
                let [x, z] = [plot.low[0] + n % wide, plot.low[1] + n / wide].map(|v| v - MARGIN);
                for y in first..=last {
                    let low = bottom + y * step;
                    if let Some((mask, seen)) = building.cell(points, low, step) {
                        let wood = wood.get_or_insert_with(Wood::empty);
                        wood.add([x, y, z], mask, seen);
                    }
                }
            }
        }
    }
}

impl Building {
    /// Which eighths of a cell are full, and of what most.
    fn cell(&self, points: &[Option<Point>; 4], low: i32, step: i32) -> Option<(u8, (u16, Color))> {
        let wide = step as f32;
        let roof = points.iter().flatten();
        let inner = 4.0f32.max(wide);
        let least = roof.map(|p| p.roof).fold(f32::INFINITY, f32::min);
        let buried = points.iter().all(|p| p.is_some_and(|p| p.deep >= inner))
            && low >= self.low
            && low as f32 + wide < self.high as f32 + least - inner - 1.0;
        if buried {
            return Some((255, (MASONRY, self.color(0))));
        }
        let mut looks = [None; 8];
        let mut mask = 0u8;
        for (n, look) in looks.iter_mut().enumerate() {
            // x goes first, then y and z.
            let Some(point) = points[(n & 1) | (n >> 1 & 2)] else {
                continue;
            };
            let y = low as f32 + if n >> 1 & 1 == 1 { 0.75 } else { 0.25 } * wide;
            *look = self.at(&point, y, step);
            mask |= u8::from(look.is_some()) << n;
        }
        if mask == 0 {
            return None;
        }
        let there = || looks.iter().flatten();
        let count = |seen: &(u16, Color)| there().filter(|s| *s == seen).count();
        let (material, color) = *there().max_by_key(|s| count(s))?;
        if step < COARSE / 8 {
            return Some((mask, (material, color)));
        }
        // Windows are hardly larger than such a cell: it has a colour between.
        let mean = |a: usize| {
            let sum: u32 = there().map(|s| u32::from(s.1[a])).sum();
            (sum / mask.count_ones()) as u8
        };
        // Few of the points of a large cell are in a thin form.
        let mask = if step >= COARSE && mask.count_ones() >= 6 {
            255
        } else {
            mask
        };
        Some((mask, (material, [mean(0), mean(1), mean(2)])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 64 by 64 metres: a field with a lake, a road across it, a tree and a house.
    fn file() -> Vec<u8> {
        let side = 32usize;
        let heights: Vec<i16> = (0..side * side)
            .map(|n| {
                if n % side < 8 {
                    40
                } else {
                    160 + (n / side) as i16
                }
            })
            .collect();
        let cover: Vec<u8> = (0..64 * 64)
            .map(|n| match (n % 64, n / 64) {
                (0..16, _) => LAKE,
                (x, z) if x + z == 70 || x + z == 71 => 10,
                _ => 1,
            })
            .collect();
        let runs = roll(&cover, 64);
        let house = [
            1, 72, 120, 16, WINDOWS, GABLE, 0xd0a090, 0x404040, 0x507080, 28, 32, 0, 4096, 384, 4,
            320, 352, 400, 352, 400, 416, 320, 416,
        ];
        let mut bytes = MAGIC.to_vec();
        let head = [
            1024,
            2048,
            side as i32,
            side as i32,
            2,
            1,
            96,
            0,
            160,
            16,
            1,
            house.len() as i32,
            2 * heights.len() as i32,
            runs.len() as i32,
        ];
        let words = |all: &[i32]| -> Vec<u8> { all.iter().flat_map(|v| v.to_le_bytes()).collect() };
        bytes.extend(words(&head));
        bytes.extend(heights.iter().flat_map(|h| h.to_le_bytes()));
        bytes.extend(runs);
        bytes.extend(words(&[200, 80, 2, 160, 64]));
        bytes.extend(words(&house));
        bytes
    }

    #[test]
    fn a_file_comes_back_as_it_was() {
        let real = Real::read(&file()).expect("it is whole");
        let packed = real.write();
        assert!(packed.len() < file().len());
        let back = Real::read(&packed).expect("it is whole");
        assert_eq!(back.heights, real.heights);
        assert_eq!(back.cover, real.cover);
        assert_eq!(back.trees, real.trees);
        assert_eq!(back.buildings, real.buildings);
        assert_eq!(back.write(), packed);
    }

    #[test]
    fn what_is_cut_short_or_wrong_is_refused() {
        let bytes = file();
        for end in 0..bytes.len() {
            assert!(Real::read(&bytes[..end]).is_none(), "{end}");
        }
        for n in 0..bytes.len() {
            // Whatever it says, nothing breaks.
            let mut other = bytes.clone();
            other[n] ^= 0x91;
            _ = Real::read(&other);
        }
    }

    #[test]
    fn ground_is_as_high_as_it_was_measured() {
        let real = Real::read(&file()).expect("it is whole");
        // In the middle of a square.
        let (height, climate) = real.ground(1024.0 + 41.0, 2048.0 + 21.0, 0.25);
        assert_eq!(height, SEA_METRES + (160.0 + 10.0) / 16.0);
        assert_eq!(climate.cover, Cover::Real(1));
        assert_eq!(climate.fresh, None);
        let (height, climate) = real.ground(1024.0 + 5.0, 2048.0 + 21.0, 0.25);
        assert_eq!(height, SEA_METRES + 2.5);
        assert_eq!(climate.fresh, Some(6.0));
        // Far from it, only what is around it.
        let (_, climate) = real.ground(9000.0, 9000.0, 1.0);
        assert_eq!(climate.cover, Cover::Real(0));
    }

    #[test]
    fn a_house_stands_where_its_outline_is() {
        let real = Arc::new(Real::read(&file()).expect("it is whole"));
        let house = &real.buildings[0];
        assert!(house.point([300.0, 380.0]).is_none());
        let middle = house.point([360.0, 384.0]).expect("it is inside");
        assert_eq!((middle.deep, middle.roof), (32.0, 16.0));
        assert!(house.at(&middle, 135.0, 1).is_some_and(|s| s.0 == ROOFING));
        assert!(house.at(&middle, 137.0, 1).is_none());
        let edge = house.point([360.0, 353.0]).expect("it is inside");
        assert!(house.at(&edge, 125.0, 1).is_none());
        // The column of chunks over it, with cells of 1/4 m.
        let corner = [1024 * 8 + 320, 2048 * 8 + 352];
        let standing = real.standing(corner, 2).expect("it is there");
        assert_eq!(standing.top(), SEA + 136);
        let mut wood = None;
        standing.fill(&mut wood, SEA + 64, 2);
        let wood = wood.expect("it has walls");
        assert!(wood.at([4, 10, 4]).is_some());
        assert!(real.standing([1024 * 8, 2048 * 8], 1).is_none());
    }

    #[test]
    fn trees_are_found_near_a_square() {
        let real = Real::read(&file()).expect("it is whole");
        let near = real.trees([1040.0, 2050.0], [1050.0, 2060.0], 0.5);
        assert_eq!(near.len(), 1);
        assert_eq!((near[0].at, near[0].tall), ([1049.0, 2058.0], 10.0));
        assert!(
            real.trees([1040.0, 2050.0], [1050.0, 2060.0], 64.0)
                .is_empty()
        );
    }
}
