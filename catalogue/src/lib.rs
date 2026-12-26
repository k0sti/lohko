//! A fixed set of blocks. Each entry is a kind in one size, shape, state and variant. It has a
//! number, a hash whose parts mean something, and eight smaller entries that it is made of. Only
//! whole numbers are used, so every machine gets the same.

/// Of an entry. The first is 1.
pub type Number = u16;

/// Nothing at all.
pub const EMPTY: Number = 0;

/// Which eighths of a block are there, in octant order: bits 0, 1 and 2 for high x, y and z.
/// North is -z. The second eight are those that have the same shape again, in half the size, which
/// makes a slope without steps. `under-north` is all that `slope-north` leaves out, so one above
/// the other they are a slab that is as steep.
pub const SHAPES: [(&str, u8, u8); 14] = [
    ("full", 0b1111_1111, 0),
    ("slab", 0b0011_0011, 0),
    ("stairs-north", 0b0011_1111, 0),
    ("stairs-south", 0b1111_0011, 0),
    ("stairs-east", 0b1011_1011, 0),
    ("stairs-west", 0b0111_0111, 0),
    ("slope-north", 0b0000_0011, 0b0011_1100),
    ("slope-south", 0b0011_0000, 0b1100_0011),
    ("slope-east", 0b0010_0010, 0b1001_1001),
    ("slope-west", 0b0001_0001, 0b0110_0110),
    ("under-north", 0b1100_0000, 0b0011_1100),
    ("under-south", 0b0000_1100, 0b1100_0011),
    ("under-east", 0b0100_0100, 0b1001_1001),
    ("under-west", 0b1000_1000, 0b0110_0110),
];

/// Where the slanted side of a shape looks, if it has one. It goes through the middle.
pub fn slant(shape: u8) -> Option<[i8; 3]> {
    Some(match SHAPES[usize::from(shape)].0 {
        "slope-north" => [0, 1, 1],
        "slope-south" => [0, 1, -1],
        "slope-east" => [-1, 1, 0],
        "slope-west" => [1, 1, 0],
        "under-north" => [0, -1, -1],
        "under-south" => [0, -1, 1],
        "under-east" => [1, -1, 0],
        "under-west" => [-1, -1, 0],
        _ => return None,
    })
}

/// The place of `full` in [`SHAPES`].
pub const FULL: u8 = 0;

/// What an entry is, each as its place among those that its kind has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub kind: usize,
    pub size: usize,
    pub shape: usize,
    pub state: u16,
    /// 0 is by place: which one it is follows from where it stands.
    pub variant: u8,
}

/// One of the eight in a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Empty,
    /// A kind in one of its states.
    Of(usize, u16),
}

/// For each of the eight what it can be. Each variant has one of them.
pub type Parts = [Vec<Part>; 8];

#[derive(Clone, Debug)]
pub struct Kind {
    /// Its widths are `2^level`.
    pub levels: Vec<u8>,
    /// Places in [`SHAPES`].
    pub shapes: Vec<u8>,
    pub states: u16,
    /// Without those by place.
    pub variants: u8,
    /// For each state. A kind without them is made of itself in half the size, if it has that.
    pub parts: Vec<Option<Parts>>,
    /// The start of the SHA-256 of its name.
    pub hash: u32,
    first: Number,
}

impl Kind {
    pub fn new(name: &str, levels: Vec<u8>, shapes: Vec<u8>, states: u16, variants: u8) -> Self {
        let [a, b, c, d, ..] = lohko::sha256(name.as_bytes());
        Self {
            levels,
            shapes,
            states,
            variants,
            parts: vec![None; states.into()],
            hash: u32::from_be_bytes([a, b, c, d]),
            first: 0,
        }
    }

    pub fn count(&self) -> usize {
        [
            self.shapes.len(),
            self.states.into(),
            self.variants as usize + 1,
        ]
        .iter()
        .fold(self.levels.len(), |all, n| all.saturating_mul(*n))
    }
}

#[derive(Clone, Debug, Default)]
pub struct Catalogue {
    kinds: Vec<Kind>,
    /// The number of the last entry.
    last: Number,
}

impl Catalogue {
    /// Adds a kind and gives the number of its first entry, or None if there is no room.
    pub fn add(&mut self, mut kind: Kind) -> Option<Number> {
        let last = kind.count().checked_add(self.last.into())?;
        kind.first = self.last.checked_add(1)?;
        self.last = last.try_into().ok()?;
        self.kinds.push(kind);
        self.kinds.last().map(|k| k.first)
    }

    pub fn kinds(&self) -> &[Kind] {
        &self.kinds
    }

    /// How many entries there are.
    pub fn len(&self) -> usize {
        self.last.into()
    }

    pub fn is_empty(&self) -> bool {
        self.last == 0
    }

    pub fn set_parts(&mut self, kind: usize, state: u16, parts: Parts) {
        self.kinds[kind].parts[usize::from(state)] = Some(parts);
    }

    /// The entries of a kind go by size, shape, state and variant, the last one fastest.
    pub fn number(&self, key: Key) -> Number {
        let kind = &self.kinds[key.kind];
        let (states, variants) = (usize::from(kind.states), usize::from(kind.variants) + 1);
        let at = (key.size * kind.shapes.len() + key.shape) * states + usize::from(key.state);
        kind.first + (at * variants + usize::from(key.variant)) as Number
    }

    pub fn key(&self, number: Number) -> Option<Key> {
        if number == EMPTY || number > self.last {
            return None;
        }
        let kind = self.kinds.partition_point(|k| k.first <= number) - 1;
        let own = &self.kinds[kind];
        let at = usize::from(number - own.first);
        let (states, variants) = (usize::from(own.states), usize::from(own.variants) + 1);
        let (at, variant) = (at / variants, (at % variants) as u8);
        let (at, state) = (at / states, (at % states) as u16);
        Some(Key {
            kind,
            size: at / own.shapes.len(),
            shape: at % own.shapes.len(),
            state,
            variant,
        })
    }

    pub fn level(&self, number: Number) -> Option<u8> {
        self.key(number).map(|k| self.kinds[k.kind].levels[k.size])
    }

    /// Where its slanted side looks.
    pub fn slant(&self, key: Key) -> Option<[i8; 3]> {
        slant(self.kinds[key.kind].shapes[key.shape])
    }

    /// Is all of its width there?
    pub fn is_full(&self, key: Key) -> bool {
        self.kinds[key.kind].shapes[key.shape] == FULL
    }

    /// The entry that one sees at a place: a block by place is one of the variants there.
    pub fn shown(&self, number: Number, at: [i32; 3]) -> Number {
        let Some(key) = self.key(number).filter(|k| k.variant == 0) else {
            return number;
        };
        let kind = &self.kinds[key.kind];
        if kind.variants == 0 {
            return number;
        }
        let level = kind.levels[key.size];
        let [x, y, z] = at.map(|v| (v >> level) as u32);
        let dice = mix(&[kind.hash, u32::from(level), x, y, z]);
        number + 1 + (dice % u32::from(kind.variants)) as Number
    }

    /// The eight smaller entries that a block is made of, in octant order. None if it can't be
    /// broken. Of a block by place, ask [`Self::shown`] first.
    pub fn parts(&self, number: Number) -> Option<[Number; 8]> {
        let key = self.key(number)?;
        let kind = &self.kinds[key.kind];
        let half = kind.levels[key.size].checked_sub(1)?;
        let own = match &kind.parts[usize::from(key.state)] {
            Some(_) => None,
            None => Some(self.half(Part::Of(key.kind, key.state), half)?),
        };
        let (_, mask, again) = SHAPES[usize::from(kind.shapes[key.shape])];
        let mut all = [EMPTY; 8];
        for (i, to) in all.iter_mut().enumerate() {
            let same = again >> i & 1 == 1;
            if mask >> i & 1 == 0 && !same {
                continue;
            }
            let dice = |salt: u32| {
                mix(&[
                    kind.hash,
                    u32::from(half),
                    key.state.into(),
                    key.variant.into(),
                    i as u32,
                    salt,
                ])
            };
            let mut part = match (&kind.parts[usize::from(key.state)], own) {
                (Some(parts), _) => {
                    let part = parts[i][dice(0) as usize % parts[i].len()];
                    if part == Part::Empty {
                        continue;
                    }
                    self.half(part, half)?
                }
                (None, own) => own?,
            };
            if same {
                let whole = self.key(part).filter(|k| k.kind == key.kind)?;
                part = self.number(Key {
                    shape: key.shape,
                    ..whole
                });
            }
            let variants = self.kinds[self.key(part)?.kind].variants;
            if variants > 0 {
                part += 1 + (dice(1) % u32::from(variants)) as Number;
            }
            *to = part;
        }
        Some(all)
    }

    /// A part in a size, full and by place. None if its kind doesn't come so.
    fn half(&self, part: Part, level: u8) -> Option<Number> {
        let Part::Of(kind, state) = part else {
            return Some(EMPTY);
        };
        let own = &self.kinds[kind];
        Some(self.number(Key {
            kind,
            size: own.levels.iter().position(|l| *l == level)?,
            shape: own.shapes.iter().position(|s| *s == FULL)?,
            state,
            variant: 0,
        }))
    }

    /// 32 bits for the kind, then 4 for `n` (its width is `2^n` units of a quarter voxel), 4 for
    /// the shape, 16 for the state and 8 for the variant.
    pub fn hash(&self, number: Number) -> u64 {
        let Some(key) = self.key(number) else {
            return 0;
        };
        let kind = &self.kinds[key.kind];
        u64::from(kind.hash) << 32
            | u64::from(kind.levels[key.size] + 2) << 28
            | u64::from(kind.shapes[key.shape]) << 24
            | u64::from(key.state) << 8
            | u64::from(key.variant)
    }
}

/// Dice from whole numbers.
pub fn mix(words: &[u32]) -> u32 {
    let mut h = 0x9e37_79b9u32;
    for word in words {
        h ^= word
            .wrapping_mul(0xcc9e_2d51)
            .rotate_left(15)
            .wrapping_mul(0x1b87_3593);
        h = h.rotate_left(13).wrapping_mul(5).wrapping_add(0xe654_6b64);
    }
    h = (h ^ h >> 16).wrapping_mul(0x85eb_ca6b);
    h = (h ^ h >> 13).wrapping_mul(0xc2b2_ae35);
    h ^ h >> 16
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stone in 8 and 4 voxels, full or as a slab, in 2 states and 3 variants. A wall of 16 with a
    /// hole, whose first part is stone in either state.
    fn some() -> Catalogue {
        let mut all = Catalogue::default();
        all.add(Kind::new("stone", vec![3, 2], vec![0, 1], 2, 3))
            .unwrap();
        all.add(Kind::new("wall", vec![4], vec![0], 1, 9)).unwrap();
        let mut parts: Parts = std::array::from_fn(|_| vec![Part::Of(0, 0)]);
        parts[0] = vec![Part::Of(0, 0), Part::Of(0, 1)];
        parts[7] = vec![Part::Empty];
        all.set_parts(1, 0, parts);
        all
    }

    fn stone(size: usize, shape: usize, state: u16, variant: u8) -> Key {
        Key {
            kind: 0,
            size,
            shape,
            state,
            variant,
        }
    }

    #[test]
    fn numbers_and_keys_are_the_same_thing() {
        let all = some();
        assert_eq!(all.len(), 2 * 2 * 2 * 4 + 10);
        for number in 1..=all.len() as Number {
            assert_eq!(all.number(all.key(number).unwrap()), number);
        }
        assert_eq!(all.key(0), None);
        assert_eq!(all.key(all.len() as Number + 1), None);
        assert_eq!(all.key(1), Some(stone(0, 0, 0, 0)));
    }

    #[test]
    fn a_slab_has_its_lower_four() {
        let all = some();
        let parts = all.parts(all.number(stone(0, 1, 1, 2))).unwrap();
        for (i, part) in parts.into_iter().enumerate() {
            if i >> 1 & 1 == 1 {
                assert_eq!(part, EMPTY);
                continue;
            }
            let key = all.key(part).unwrap();
            assert_eq!((key.size, key.shape, key.state), (1, 0, 1));
            assert_ne!(
                key.variant, 0,
                "a part has the variant that it was seen with"
            );
        }
        assert_eq!(
            all.parts(all.number(stone(1, 0, 0, 1))),
            None,
            "the smallest"
        );
    }

    #[test]
    fn stairs_are_high_where_they_say() {
        for (name, mask, _) in &SHAPES[2..6] {
            let bit = |x: u8, z: u8| mask >> (x | 2 | z << 2) & 1 == 1;
            let high = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(x, z)| bit(x, z));
            let expected = match *name {
                "stairs-north" => [true, true, false, false],
                "stairs-south" => [false, false, true, true],
                "stairs-east" => [false, true, false, true],
                _ => [true, false, true, false],
            };
            assert_eq!(high, expected, "{name}");
            assert_eq!(mask & 0b0011_0011, 0b0011_0011, "{name}");
        }
    }

    #[test]
    fn slopes_are_made_of_themselves() {
        for (at, (name, full, again)) in SHAPES.iter().enumerate().skip(6) {
            let way = slant(at as u8).expect(name);
            for i in 0..8 {
                // How far the middle of each eighth is on the side that is left out.
                let out: i8 = (0..3).map(|a| way[a] * ((i >> a & 1) * 2 - 1)).sum();
                assert_eq!(full >> i & 1 == 1, out < 0, "{name}, {i}");
                assert_eq!(again >> i & 1 == 1, out == 0, "{name}, {i}");
            }
        }
        let mut all = Catalogue::default();
        all.add(Kind::new("roof", vec![4, 3, 2], vec![FULL, 6], 1, 0));
        let slope = |size| Key {
            kind: 0,
            size,
            shape: 1,
            state: 0,
            variant: 0,
        };
        let parts = all.parts(all.number(slope(0))).unwrap();
        assert_eq!(parts[2..6], [all.number(slope(1)); 4]);
        assert_eq!(parts[6..], [EMPTY; 2]);
        assert_eq!(all.key(parts[0]).unwrap().shape, 0);
    }

    #[test]
    fn variants_choose_among_the_parts() {
        let all = some();
        let first = all.number(Key {
            kind: 1,
            size: 0,
            shape: 0,
            state: 0,
            variant: 0,
        });
        let states: Vec<u16> = (1..=9)
            .map(|v| {
                let parts = all.parts(first + v).unwrap();
                assert_eq!(parts[7], EMPTY);
                all.key(parts[0]).unwrap().state
            })
            .collect();
        assert!(states.contains(&0) && states.contains(&1), "{states:?}");
    }

    #[test]
    fn a_place_always_shows_the_same_variant() {
        let all = some();
        let number = all.number(stone(0, 0, 0, 0));
        let mut seen = [0; 4];
        for x in -20..20 {
            let shown = all.shown(number, [x * 8, -8, 16]);
            // Any voxel of the cell will do.
            assert_eq!(shown, all.shown(number, [x * 8 + 7, -1, 23]));
            seen[usize::from(all.key(shown).unwrap().variant)] += 1;
        }
        assert!(seen[0] == 0 && seen[1..].iter().all(|n| *n > 5), "{seen:?}");
        let own = all.number(stone(0, 0, 0, 2));
        assert_eq!(all.shown(own, [0; 3]), own);
    }

    /// These are the same native and in a browser, and in all versions.
    #[test]
    fn hashes_say_what_a_block_is() {
        let all = some();
        let hash = all.hash(all.number(stone(1, 1, 1, 3)));
        assert_eq!(hash >> 32, u64::from(all.kinds()[0].hash));
        assert_eq!(hash as u32, 4 << 28 | 1 << 24 | 1 << 8 | 3);
        assert_eq!(
            all.kinds()[0].hash,
            u32::from_be_bytes(lohko::sha256(b"stone")[..4].try_into().unwrap())
        );
        assert_eq!(mix(&[1, 2, 3]), mix(&[1, 2, 3]));
        assert_ne!(mix(&[1, 2, 3]), mix(&[1, 3, 2]));
    }

    #[test]
    fn there_is_no_more_room_than_numbers() {
        let mut all = some();
        let before = all.len();
        assert_eq!(
            all.add(Kind::new("many", vec![4], vec![0], 60_000, 9)),
            None
        );
        assert_eq!(all.len(), before);
    }
}
