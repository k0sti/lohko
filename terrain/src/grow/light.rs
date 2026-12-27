//! How cells hear of light. Children tell how leafy they are, as seen from above, and
//! parents how much is over them. Leaves shade what is below through the parent they share.

use super::shape::Hit;

/// A square of numbers over a cell, by X and Z.
pub type Map = [[u8; MAP]; MAP];
pub const MAP: usize = 8;
/// Leaves as thick as the cube.
const SHADES: f32 = 255.0;

/// The quarter of a map that is over a child, stretched to a map of its own.
fn quarter(map: &Map, octant: usize) -> Map {
    let corner = [octant >> 2 & 1, octant & 1].map(|o| o * MAP / 2);
    let get = |z: usize, x: usize| map[z.min(MAP - 1)][x.min(MAP - 1)] as u32;
    std::array::from_fn(|z| {
        std::array::from_fn(|x| {
            // Between the four nearest, by quarters.
            let place = |v: usize, corner: usize| {
                let v = 2 * (2 * corner + v) + 1;
                let low = v.saturating_sub(2) / 4;
                (low, if v < 2 { 0 } else { (v - 2) as u32 % 4 })
            };
            let ((zi, zt), (xi, xt)) = (place(z, corner[0]), place(x, corner[1]));
            let row = |z| get(z, xi) * (4 - xt) + get(z, xi + 1) * xt;
            ((row(zi) * (4 - zt) + row(zi + 1) * zt + 8) / 16) as u8
        })
    })
}

/// What is above a child: what is above its parent, and for lower ones the upper half too.
/// `leafy` has the upper half first, and `size` is the child's.
pub fn above(above: &Map, leafy: &[Map; 2], octant: usize, size: f32) -> Map {
    let mut map = quarter(above, octant);
    if octant & 2 == 0 {
        let over = quarter(&leafy[0], octant);
        for (above, over) in map.iter_mut().flatten().zip(over.iter().flatten()) {
            *above = above.saturating_add((*over as f32 * size + 0.5) as u8);
        }
    }
    map
}

/// Share of a cell that is leaves, of its upper half and its lower one, from its children.
pub fn gather(children: [&[Map; 2]; 8]) -> [Map; 2] {
    let half = |half: usize| {
        std::array::from_fn(|z| {
            std::array::from_fn(|x| {
                let [[xo, x], [zo, z]] = [x, z].map(|v| [v / (MAP / 2), v % (MAP / 2) * 2]);
                let child = children[xo | (1 - half) << 1 | zo << 2];
                let parts = (0..8).map(|i| child[i & 1][z + (i >> 1 & 1)][x + (i >> 2)] as u32);
                (parts.sum::<u32>() / 8) as u8
            })
        })
    };
    [half(0), half(1)]
}

/// The same of a cell that hears no children.
pub fn even(leaves: Hit) -> [Map; 2] {
    let leafy = match leaves {
        Hit::Outside => 0,
        Hit::Near | Hit::Line => 50,
        Hit::Within => 150,
        Hit::Inside => 255,
    };
    [[[leafy; MAP]; MAP]; 2]
}

/// Leaves above, against what lets hardly any light through.
pub fn shade(above: &Map) -> f32 {
    let sum: u32 = above.iter().flatten().map(|v| *v as u32).sum();
    sum as f32 / ((MAP * MAP) as f32 * SHADES) * 6.0
}

/// Towards less shade, by X and Z, each from -1 to 1.
pub fn lighter(above: &Map) -> [f32; 2] {
    let (mut sum, mut lean) = (1.0, [0.0; 2]);
    for (z, row) in above.iter().enumerate() {
        for (x, v) in row.iter().enumerate() {
            sum += *v as f32;
            for (lean, at) in lean.iter_mut().zip([x, z]) {
                *lean += if at < MAP / 2 {
                    *v as f32
                } else {
                    -(*v as f32)
                };
            }
        }
    }
    lean.map(|l| l / sum)
}
