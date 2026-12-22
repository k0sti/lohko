//! Pieces of a chunk's surface that the GPU builds from twelve bytes each.
//!
//! The predefined shape is one grid square as two triangles. Its corners lie on
//! `STEPS` levels per chunk, so four of them fit in 36 bits, and the shader
//! moves the shape's corners there. An upright wall under a square's edge has
//! four corners too.

use crate::terrain::{CHUNK_CELLS, FINE};

/// Height levels in a chunk.
pub const STEPS: i32 = CHUNK_CELLS as i32 * FINE;

/// From low bits: x and z (5 each), kind (3) and two heights (9 each); then two
/// more heights; then the colour.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Patch {
    place: u32,
    heights: u32,
    color: [u8; 4],
}

/// Sides with walls in the order of their kinds, which start from 1, and the
/// corners (x + 2z) of their edges.
pub const WALLS: [(usize, [usize; 2]); 4] = [(0, [0, 2]), (1, [3, 1]), (4, [1, 0]), (5, [2, 3])];

impl Patch {
    fn new([x, z]: [u32; 2], kind: u32, heights: [i32; 4], [r, g, b]: [u8; 3]) -> Self {
        debug_assert!(x < 32 && z < 32 && heights.iter().all(|h| (0..=STEPS).contains(h)));
        let [a, b_, c, d] = heights.map(|h| h as u32);
        Self {
            place: x | z << 5 | kind << 10 | a << 13 | b_ << 22,
            heights: c | d << 9,
            color: [r, g, b, 255],
        }
    }

    /// Surface through heights at corners (x, z) = 00, 10, 01, 11.
    pub fn surface(square: [u32; 2], heights: [i32; 4], color: [u8; 3]) -> Self {
        Self::new(square, 0, heights, color)
    }

    /// Wall under the edge of a square, down to `low`, facing out. `wall` is an
    /// index in [`WALLS`].
    pub fn wall(
        square: [u32; 2],
        wall: usize,
        heights: [i32; 4],
        low: i32,
        color: [u8; 3],
    ) -> Self {
        let [from, to] = WALLS[wall].1.map(|corner| heights[corner]);
        Self::new(square, wall as u32 + 1, [from, to, low, low], color)
    }

    /// The two triangles that the shader makes, where the chunk spans 0 to 1.
    pub fn triangles(&self) -> [[[f32; 3]; 3]; 2] {
        let bits = |word: u32, at: u32, count: u32| word >> at & ((1 << count) - 1);
        let square = [bits(self.place, 0, 5), bits(self.place, 5, 5)];
        let kind = bits(self.place, 10, 3) as usize;
        let heights = [
            bits(self.place, 13, 9),
            bits(self.place, 22, 9),
            bits(self.heights, 0, 9),
            bits(self.heights, 9, 9),
        ];
        let point = |corner: usize, height: u32| {
            let [x, z] = [corner & 1, corner >> 1].map(|c| c as u32);
            [
                (square[0] + x) as f32 / CHUNK_CELLS as f32,
                height as f32 / STEPS as f32,
                (square[1] + z) as f32 / CHUNK_CELLS as f32,
            ]
        };
        if kind > 0 {
            let [from, to] = WALLS[kind - 1].1;
            let [a, b] = [point(from, heights[0]), point(to, heights[1])];
            let [c, d] = [point(from, heights[2]), point(to, heights[3])];
            return [[c, d, b], [c, b, a]];
        }
        let corners = if folds_ad(heights.map(|h| h as i32)) {
            [[0, 3, 1], [0, 2, 3]]
        } else {
            [[0, 2, 1], [1, 2, 3]]
        };
        corners.map(|t| t.map(|c| point(c, heights[c])))
    }
}

/// Squares fold along the flatter diagonal.
pub fn folds_ad([a, b, c, d]: [i32; 4]) -> bool {
    (a - d).abs() <= (b - c).abs()
}
