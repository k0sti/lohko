//! Pieces of a chunk's surface that the GPU builds from sixteen bytes each.
//!
//! The predefined shape is one side of a grid cell as two triangles. Its corners
//! move by up to a cell in any direction, in steps of 1/64, so it can be any part
//! of any surface. A wall hangs from an edge of such a side.
//!
//! Where many of them make one flat rectangle, [`merge`] has one patch for all.

/// A chunk spans this many levels, so 32 cells per side.
pub const CHUNK_LEVELS: u8 = 5;
pub const CHUNK_CELLS: u32 = 1 << CHUNK_LEVELS;

/// Steps of a moved corner per cell.
pub const STEPS: i32 = 64;

/// From low bits, the first word has the cell (5 bits per axis), the side (3)
/// and a wall's mark (1). Each other word has a moved corner (21), a colour
/// channel (8) and three spare bits. The fourth corner is in the bits left over:
/// 13 in the first word, then 3, 3 and 2. The last bit is the diagonal.
///
/// A wall needs only two corners. Its third has the edge that it hangs from (2 bits), the
/// side that it hangs toward (3), its length (6), and how many more cells it covers
/// along the first and second axis after that of its side (5 each). With `FLAT` for
/// the side to hang toward it is a rectangle of cells instead, and its first corner
/// tells how far all of them move.
///
/// With `WHOLE` it is a rectangle of cells of a whole world, which can be 1024 cells
/// wide: its first word has the levels of that world instead of a cell (4 bits), the
/// second the cell's x and y, the third z and the number of more cells along the first
/// axis, and the fourth that along the second axis (10 bits each, that from bit 5).
///
/// Cells of an apron are beside the chunk. They are stored as if in the chunk on the
/// other side; see [`shift`].
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Patch([u32; 4]);

/// How far a corner moves, 7 bits per axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moved(u32);

impl Moved {
    pub fn new(by: [f64; 3]) -> Self {
        let [x, y, z] = by.map(|v| {
            let steps = (v * STEPS as f64 + STEPS as f64 + 0.5) as i32;
            steps.clamp(1, 2 * STEPS - 1) as u32
        });
        Self(x | y << 7 | z << 14)
    }

    /// The same, some steps lower.
    pub fn sunk(self) -> Self {
        let [x, y, z] = self.steps().map(|v| (v + STEPS) as u32);
        Self(x | y.saturating_sub(6).max(1) << 7 | z << 14)
    }

    fn steps(self) -> [i32; 3] {
        [0, 7, 14].map(|at| (self.0 >> at & 127) as i32 - STEPS)
    }
}

const FLAT: u32 = 7;
const WHOLE: u32 = 6;
/// The bit that marks a wall or rectangle, in the first word.
const MARK: u32 = 1 << 18;
/// Where the cell is, in the first word.
const CELL: u32 = (1 << 15) - 1;
/// Where the numbers of more cells are, in the fourth word.
const MORE: [u32; 2] = [11, 16];

/// Corner `k` of a cell's side, counterclockwise from outside. Sides are -x, +x,
/// -y, +y, -z, +z.
pub fn corner(cell: [i32; 3], side: usize, k: usize) -> [i32; 3] {
    wide_corner(cell, side, k, [1; 2])
}

/// The same of a rectangle of cells, `wide` along the next two axes.
fn wide_corner(cell: [i32; 3], side: usize, k: usize, wide: [i32; 2]) -> [i32; 3] {
    let (axis, positive) = (side / 2, side & 1 == 1);
    let k = if positive { k } else { 3 - k };
    let mut corner = cell;
    corner[axis] += positive as i32;
    corner[(axis + 1) % 3] += (k == 1 || k == 2) as i32 * wide[0];
    corner[(axis + 2) % 3] += (k >= 2) as i32 * wide[1];
    corner
}

/// Cells to move the patches of a side's apron by.
pub fn shift(side: usize) -> [i32; 3] {
    let mut shift = [0; 3];
    shift[side / 2] = if side & 1 == 1 { 1 } else { -1 } * CHUNK_CELLS as i32;
    shift
}

fn minus(a: [i32; 3], b: [i32; 3]) -> [i32; 3] {
    [0, 1, 2].map(|i| a[i] - b[i])
}

fn cross(a: [i32; 3], b: [i32; 3]) -> [f64; 3] {
    [(1, 2), (2, 0), (0, 1)].map(|(i, j)| (a[i] * b[j] - a[j] * b[i]) as f64)
}

/// Normal of a side with moved corners, as long as twice its area.
pub fn normal(p: [[i32; 3]; 4]) -> [f64; 3] {
    cross(minus(p[2], p[0]), minus(p[3], p[1]))
}

/// Place of a moved corner, in steps.
pub fn place(corner: [i32; 3], moved: Moved) -> [i32; 3] {
    let steps = moved.steps();
    [0, 1, 2].map(|a| corner[a] * STEPS + steps[a])
}

/// A colour with opacity in the bits of a colour, for see-through patches: six bits
/// each.
pub fn clear(color: [u8; 4]) -> [u8; 3] {
    let [r, g, b, a] = color.map(|v| (v as u32 * 63 + 127) / 255);
    let [low, middle, high, _] = (r | g << 6 | b << 12 | a << 18).to_le_bytes();
    [low, middle, high]
}

impl Patch {
    pub fn surface(cell: [i32; 3], side: usize, moved: [Moved; 4], color: [u8; 3]) -> Self {
        Self::rounded(cell, side, moved, moved, color)
    }

    /// Keep the diagonal of the collision surface. Flipping it on a twisted
    /// face could move the middle much farther than any of the four corners.
    pub(crate) fn rounded(
        cell: [i32; 3],
        side: usize,
        original: [Moved; 4],
        moved: [Moved; 4],
        color: [u8; 3],
    ) -> Self {
        let p: [_; 4] = std::array::from_fn(|k| place(corner(cell, side, k), original[k]));
        // Fold along the diagonal that makes the flatter pair.
        let bend = |[a, b, c, d]: [usize; 4]| {
            let n = cross(minus(p[b], p[a]), minus(p[c], p[a]));
            let m = cross(minus(p[c], p[a]), minus(p[d], p[a]));
            let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
            let along = dot(n, m);
            along * along.abs() / (dot(n, n) * dot(m, m)).max(1.0)
        };
        let other = bend([1, 2, 3, 0]) > bend([0, 1, 2, 3]) + 1e-9;
        Self::pack(cell, side, false, moved.map(|m| m.0), other, color)
    }

    /// Hangs `length` cells toward a side `down` from edge `edge` of a cell's
    /// side, which has its corners moved. `turned` makes it face the other way.
    /// It is lit like the side, which has this normal, so that no seam stands out.
    pub fn wall(
        (cell, side, edge): ([i32; 3], usize, usize),
        ends: [Moved; 2],
        down: usize,
        length: i32,
        turned: bool,
        normal: [f64; 3],
        color: [u8; 3],
    ) -> Self {
        debug_assert!((1..64).contains(&length));
        let length_of = normal.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-9);
        let light = Moved::new(normal.map(|v| v / length_of));
        let how = edge as u32 | (down as u32) << 2 | (length as u32) << 5;
        Self::pack(
            cell,
            side,
            true,
            [ends[0].0, ends[1].0, how, light.0],
            turned,
            color,
        )
    }

    fn pack(
        cell: [i32; 3],
        side: usize,
        wall: bool,
        [a, b, c, d]: [u32; 4],
        flag: bool,
        color: [u8; 3],
    ) -> Self {
        let [x, y, z] = cell.map(|v| v.rem_euclid(CHUNK_CELLS as i32) as u32);
        let [red, green, blue] = color.map(|v| (v as u32) << 21);
        Self([
            x | y << 5 | z << 10 | (side as u32) << 15 | (wall as u32) << 18 | d << 19,
            a | red | (d >> 13) << 29,
            b | green | (d >> 16) << 29,
            c | blue | (d >> 19 & 3) << 29 | (flag as u32) << 31,
        ])
    }

    pub fn is_wall(&self) -> bool {
        self.0[0] & MARK != 0 && self.0[3] >> 2 & 7 < WHOLE
    }

    /// Is it a rectangle of cells?
    fn is_flat(&self) -> bool {
        self.0[0] & MARK != 0 && self.0[3] >> 2 & 7 == FLAT
    }

    /// Is it a rectangle of a whole world?
    fn is_whole(&self) -> bool {
        self.0[0] & MARK != 0 && self.0[3] >> 2 & 7 == WHOLE
    }

    /// `wide` cells of a side, along the two axes after that of the side, in a world of
    /// 2^`levels` cells.
    pub fn rectangle(
        levels: u8,
        [x, y, z]: [u32; 3],
        side: usize,
        wide: [u32; 2],
        [r, g, b]: [u8; 3],
    ) -> Self {
        let color = |v: u8| (v as u32) << 21;
        Self([
            levels as u32 | (side as u32) << 15 | MARK,
            x | y << 10 | color(r),
            z | (wide[0] - 1) << 10 | color(g),
            WHOLE << 2 | (wide[1] - 1) << 5 | color(b),
        ])
    }

    /// Cells that it covers along the two axes after that of its side.
    pub fn wide(&self) -> [i32; 2] {
        let ten = |word: usize, at: u32| (self.0[word] >> at & 1023) as i32 + 1;
        match self.0[0] & MARK {
            0 => [1; 2],
            _ if self.is_whole() => [ten(2, 10), ten(3, 5)],
            _ => MORE.map(|at| (self.0[3] >> at & 31) as i32 + 1),
        }
    }

    /// As a rectangle, if all its corners move alike.
    fn flat(self) -> Option<Self> {
        let [first, a, b, c] = self.0;
        if first & MARK != 0 {
            return self.is_flat().then_some(self);
        }
        const CORNER: u32 = 0x1F_FFFF;
        let d = first >> 19 | (a >> 29) << 13 | (b >> 29) << 16 | (c >> 29 & 3) << 19;
        let moved = a & CORNER;
        if [b & CORNER, c & CORNER, d] != [moved; 3] {
            return None;
        }
        let color = 0xFF << 21;
        Some(Self([
            first & (CELL | 7 << 15) | MARK,
            a & (CORNER | color),
            b & color,
            c & color | FLAT << 2,
        ]))
    }

    pub fn color(&self) -> [u8; 3] {
        [1, 2, 3].map(|i| (self.0[i] >> 21) as u8)
    }

    /// The two triangles that the shader makes, where the chunk spans 0 to 1.
    pub fn triangles(&self) -> [[[f32; 3]; 3]; 2] {
        self.shifted([0; 3])
    }

    /// The same, moved by whole cells.
    pub fn shifted(&self, by: [i32; 3]) -> [[[f32; 3]; 3]; 2] {
        let words = self.0;
        if self.is_whole() {
            let ten = |word: usize, at: u32| (words[word] >> at & 1023) as i32;
            let cell = [ten(1, 0), ten(1, 10), ten(2, 0)];
            let side = (words[0] >> 15 & 7) as usize;
            let scale = (1 << (words[0] & 15)) as f32;
            let [a, b, c, d] = std::array::from_fn(|k| {
                wide_corner(cell, side, k, self.wide()).map(|v| v as f32 / scale)
            });
            return [[a, b, c], [a, c, d]];
        }
        let cell = [0, 1, 2].map(|a| (words[0] >> (5 * a) & 31) as i32 + by[a]);
        let side = (words[0] >> 15 & 7) as usize;
        let flag = words[3] >> 31 == 1;
        let moved = |i: usize| match i {
            3 => Moved(
                words[0] >> 19
                    | (words[1] >> 29) << 13
                    | (words[2] >> 29) << 16
                    | (words[3] >> 29 & 3) << 19,
            ),
            _ => Moved(words[i + 1] & 0x1F_FFFF),
        };
        let wide = self.wide();
        let (p, first) = if self.is_flat() {
            let p = std::array::from_fn(|k| place(wide_corner(cell, side, k, wide), moved(0)));
            (p, 0)
        } else if self.is_wall() {
            let how = moved(2).0;
            let edge = (how & 3) as usize;
            let (down, length) = ((how >> 2 & 7) as usize, (how >> 5 & 63) as i32);
            let mut ends =
                [0, 1].map(|i| place(wide_corner(cell, side, (edge + i) % 4, wide), moved(i)));
            if flag {
                ends.reverse();
            }
            let lower = |mut p: [i32; 3]| {
                p[down / 2] += if down & 1 == 1 { length } else { -length } * STEPS;
                p
            };
            ([ends[0], ends[1], lower(ends[1]), lower(ends[0])], 0)
        } else {
            let p = std::array::from_fn(|k| place(corner(cell, side, k), moved(k)));
            (p, flag as usize)
        };
        let scale = 1.0 / (CHUNK_CELLS as i32 * STEPS) as f32;
        let point = |k: usize| p[(first + k) % 4].map(|v| v as f32 * scale);
        [[0, 1, 2], [0, 2, 3]].map(|t| t.map(point))
    }
}

/// Put patches that make one flat rectangle together, also walls that hang side by
/// side. They must all be of the surface, or of one apron. They meet others in
/// T-junctions then, and get large, so depth must be exact within a patch.
pub fn merge(patches: &mut Vec<Patch>) {
    for axis in [0, 1] {
        // By all but the place along the axis, then by that.
        let at = |side: u32, by: u32| 5 * ((side / 2 + by) % 3);
        let mut parts: Vec<(Patch, u32)> = Vec::with_capacity(patches.len());
        patches.retain(|patch| {
            let patch = patch.flat().unwrap_or(*patch);
            let [first, a, b, c] = patch.0;
            // A wall can only go on along its edge.
            let ends_alike = (a ^ b) & 0x1F_FFFF == 0;
            let fits = patch.is_flat() || patch.is_wall() && ends_alike && c & 1 == axis;
            if fits {
                let along = at(first >> 15 & 7, 1 + axis);
                let place = first >> along & 31;
                parts.push((Patch([first & !(31 << along), a, b, c]), place));
            }
            !fits
        });
        parts.sort_unstable_by_key(|(patch, place)| (patch.0, *place));
        let more = MORE[axis as usize];
        let mut last: Option<(Patch, u32, u32)> = None;
        let mut finish = |(Patch([first, a, b, c]), place, count): (Patch, u32, u32)| {
            let along = at(first >> 15 & 7, 1 + axis);
            patches.push(Patch([
                first | place << along,
                a,
                b,
                c + ((count - 1) << more),
            ]));
        };
        for (patch, place) in parts {
            match &mut last {
                Some((same, from, count)) if *same == patch && *from + *count == place => {
                    *count += 1;
                }
                _ => {
                    if let Some(done) = last.replace((patch, place, 1)) {
                        finish(done);
                    }
                }
            }
        }
        if let Some(done) = last {
            finish(done);
        }
    }
}
