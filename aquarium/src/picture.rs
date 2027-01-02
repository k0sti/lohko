//! Pictures of a tank without a GPU, and PNG files of them.

use crate::{
    hash,
    life::Gene,
    tank::{LIFE, ROCK, SAND, Tank},
};

/// What a ray meets in a cell.
#[derive(Clone, Copy)]
pub struct Seen {
    pub colour: [u8; 3],
    /// How much of the ray it stops, 0 to 1.
    pub stops: f32,
}

pub struct Picture {
    pub wide: usize,
    pub high: usize,
    /// Red, green and blue of each pixel, row by row from the top.
    pub pixels: Vec<u8>,
}

impl Tank {
    pub fn seen(&self, i: usize) -> Seen {
        let grain = (hash(i as u32, 0, 17) & 15) as f32 - 8.0;
        let shade = |c: [f32; 3]| c.map(|v| (v + grain).clamp(0.0, 255.0) as u8);
        match self.what[i] {
            ROCK => Seen {
                colour: shade([112.0, 108.0, 116.0]),
                stops: 1.0,
            },
            SAND => Seen {
                colour: shade([214.0, 190.0, 138.0]),
                stops: 1.0,
            },
            LIFE => Seen {
                colour: Gene(self.gene[i]).colour(),
                stops: 1.0,
            },
            _ => {
                // Clear water, browner with waste in it.
                let waste = (f32::from(self.waste[i]) / 200.0).min(0.25);
                Seen {
                    colour: [110, 96, 60],
                    stops: waste,
                }
            }
        }
    }

    /// From a corner and above. `turn` is which corner, 0 to 3.
    pub fn picture(&self, wide: usize, turn: u32) -> Picture {
        picture(self.side, wide, turn, |i| self.seen(i), |i| self.light[i])
    }
}

/// A cube of `side` cells, seen from a corner and above.
pub fn picture(
    side: usize,
    wide: usize,
    turn: u32,
    seen: impl Fn(usize) -> Seen,
    light: impl Fn(usize) -> u8,
) -> Picture {
    let s = side as f32;
    let flip = [[1.0, 1.0], [-1.0, 1.0], [-1.0, -1.0], [1.0, -1.0]][turn as usize % 4];
    // Unit vectors: where the eye looks, and right and up on the picture.
    let ahead = [-0.6255 * flip[0], -0.4657, -0.6255 * flip[1]];
    let level = std::f32::consts::FRAC_1_SQRT_2;
    let right = [level * flip[1], 0.0, -level * flip[0]];
    let up = [-0.3293 * flip[0], 0.8849, -0.3293 * flip[1]];
    let span = 1.75 * s;
    let mut pixels = vec![0; wide * wide * 3];
    for py in 0..wide {
        for px in 0..wide {
            let u = ((px as f32 + 0.5) / wide as f32 - 0.5) * span;
            let v = (0.5 - (py as f32 + 0.5) / wide as f32) * span;
            let from: [f32; 3] =
                std::array::from_fn(|a| s / 2.0 + right[a] * u + up[a] * v - ahead[a] * 2.0 * s);
            let sky = 18.0 + 22.0 * (py as f32 / wide as f32);
            let mut colour = [sky * 0.6, sky * 0.8, sky];
            if let Some(hit) = ray(side, from, ahead, &seen, &light) {
                colour = hit;
            }
            let at = (py * wide + px) * 3;
            for a in 0..3 {
                pixels[at + a] = colour[a].clamp(0.0, 255.0) as u8;
            }
        }
    }
    Picture {
        wide,
        high: wide,
        pixels,
    }
}

fn ray(
    side: usize,
    from: [f32; 3],
    dir: [f32; 3],
    seen: &impl Fn(usize) -> Seen,
    light: &impl Fn(usize) -> u8,
) -> Option<[f32; 3]> {
    let s = side as f32;
    // Where the ray is inside the cube.
    let (mut near, mut far, mut face) = (0.0f32, f32::MAX, 1);
    for a in 0..3 {
        let (t0, t1) = ((0.0 - from[a]) / dir[a], (s - from[a]) / dir[a]);
        let (t0, t1) = if t0 < t1 { (t0, t1) } else { (t1, t0) };
        if t0 > near {
            near = t0;
            face = a;
        }
        far = far.min(t1);
    }
    if near >= far {
        return None;
    }
    let start: [f32; 3] = std::array::from_fn(|a| from[a] + dir[a] * (near + 1e-3));
    let mut cell = start.map(|v| (v as i32).clamp(0, side as i32 - 1));
    let step = dir.map(|d| if d > 0.0 { 1 } else { -1 });
    let each = dir.map(|d| 1.0 / d.abs());
    let mut next: [f32; 3] = std::array::from_fn(|a| {
        let edge = if dir[a] > 0.0 {
            cell[a] as f32 + 1.0
        } else {
            cell[a] as f32
        };
        near + (edge - start[a]) / dir[a]
    });
    // The water, lit from above, and darker the more of it is in the way.
    let mut colour = [0.0; 3];
    let mut left = 1.0f32;
    let mut lit = 255u8;
    loop {
        let i = ((cell[1] * side as i32 + cell[2]) * side as i32 + cell[0]) as usize;
        let here = seen(i);
        if here.stops >= 1.0 {
            let side_light = [0.8, 1.0, 0.62][face];
            let glow = side_light * (0.35 + 0.65 * f32::from(lit) / 255.0);
            for a in 0..3 {
                colour[a] += left * f32::from(here.colour[a]) * glow;
            }
            return Some(colour);
        }
        lit = light(i);
        // A little of the water's own colour, and of what is in the cell as much as it stops.
        let haze = 0.012 + here.stops;
        let glow = 0.4 + 0.6 * f32::from(lit) / 255.0;
        for a in 0..3 {
            let both = 0.012 * [24.0, 66.0, 96.0][a] + here.stops * f32::from(here.colour[a]);
            colour[a] += left * both * glow;
        }
        left *= 1.0 - haze;
        face = (0..3).min_by(|a, b| next[*a].total_cmp(&next[*b])).unwrap();
        cell[face] += step[face];
        next[face] += each[face];
        if !(0..side as i32).contains(&cell[face]) {
            // Out through the glass at the back.
            for a in 0..3 {
                colour[a] += left * [10.0, 26.0, 40.0][a];
            }
            return Some(colour);
        }
    }
}

impl Picture {
    /// Several side by side.
    pub fn row(pictures: &[Picture]) -> Picture {
        let high = pictures.iter().map(|p| p.high).max().unwrap_or(0);
        let wide = pictures.iter().map(|p| p.wide).sum();
        let mut pixels = vec![0; wide * high * 3];
        let mut left = 0;
        for p in pictures {
            for y in 0..p.high {
                let to = (y * wide + left) * 3;
                pixels[to..to + p.wide * 3]
                    .copy_from_slice(&p.pixels[y * p.wide * 3..(y + 1) * p.wide * 3]);
            }
            left += p.wide;
        }
        Picture { wide, high, pixels }
    }

    /// The bytes of a PNG file. It is not made smaller, which nothing here needs.
    pub fn png(&self) -> Vec<u8> {
        let mut raw = Vec::with_capacity((self.wide * 3 + 1) * self.high);
        for row in self.pixels.chunks(self.wide * 3) {
            raw.push(0);
            raw.extend_from_slice(row);
        }
        let mut packed = vec![0x78, 0x01];
        let mut blocks = raw.chunks(65_535).peekable();
        while let Some(block) = blocks.next() {
            packed.push(u8::from(blocks.peek().is_none()));
            packed.extend_from_slice(&(block.len() as u16).to_le_bytes());
            packed.extend_from_slice(&(!(block.len() as u16)).to_le_bytes());
            packed.extend_from_slice(block);
        }
        let (mut a, mut b) = (1u32, 0u32);
        for byte in &raw {
            a = (a + u32::from(*byte)) % 65_521;
            b = (b + a) % 65_521;
        }
        packed.extend_from_slice(&(b << 16 | a).to_be_bytes());

        let mut file = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        let mut chunk = |name: &[u8; 4], data: &[u8]| {
            file.extend_from_slice(&(data.len() as u32).to_be_bytes());
            let from = file.len();
            file.extend_from_slice(name);
            file.extend_from_slice(data);
            let mut crc = !0u32;
            for byte in &file[from..] {
                crc ^= u32::from(*byte);
                for _ in 0..8 {
                    crc = crc >> 1 ^ 0xedb8_8320 & (!(crc & 1)).wrapping_add(1);
                }
            }
            file.extend_from_slice(&(!crc).to_be_bytes());
        };
        let mut head = Vec::new();
        head.extend_from_slice(&(self.wide as u32).to_be_bytes());
        head.extend_from_slice(&(self.high as u32).to_be_bytes());
        head.extend_from_slice(&[8, 2, 0, 0, 0]);
        chunk(b"IHDR", &head);
        chunk(b"IDAT", &packed);
        chunk(b"IEND", &[]);
        file
    }
}
