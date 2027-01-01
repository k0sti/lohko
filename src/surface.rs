//! What a cell with both solid and empty parts looks like from outside: enough
//! to draw it without looking inside.

use crate::Transform;

/// Steps across a cell. Even, so that the middle is a step and flips are exact.
const STEPS: f64 = 254.0;
/// Steps for a surface of one cell side squared.
const AREA_STEPS: f64 = 64.0;
/// Rounds of moving a point toward its planes.
pub const SETTLE_ROUNDS: usize = 8;
/// Steps shorter than this are the last.
const CLOSE: f64 = 1e-3;

/// The surface through a cell as a point on it and the direction out of the
/// solid, with what is needed to combine eight of them into a coarser one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Surface {
    point: [u8; 3],
    /// Shorter the more the surface bends. Zero if it faces no way in
    /// particular, such as a thin wall's.
    normal: [i8; 3],
    area: u8,
    fill: u8,
    /// Index in the caller's material table.
    pub material: u16,
}

/// A flat piece of surface in a cell that spans 0 to 1.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Piece {
    pub point: [f64; 3],
    /// Of length 1 if flat, else shorter.
    pub normal: [f64; 3],
    pub area: f64,
    pub material: u16,
}

/// How a plane divides a cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Side {
    Solid,
    Empty,
    Cut(Surface),
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let length = dot(v, v).sqrt();
    (length > 1e-12).then(|| v.map(|x| x / length))
}

/// Move `x` toward all planes at once, each given by a point, a unit normal and
/// a weight. It ends where they meet, or on them as near as they allow. It
/// moves only along axes that are `free`.
pub fn settle(x: [f64; 3], planes: &[([f64; 3], [f64; 3], f64)], free: [bool; 3]) -> [f64; 3] {
    settle_steps(x, planes, free, SETTLE_ROUNDS)
}

/// As [settle], with a custom iteration limit for hard surface models.
/// More rounds tighten the fit where bevels meet shallow angles. Stop early
/// at the same displacement tolerance as the default solve.
pub fn settle_steps(
    x: [f64; 3],
    planes: &[([f64; 3], [f64; 3], f64)],
    free: [bool; 3],
    rounds: usize,
) -> [f64; 3] {
    // Every round moves by the weighted mean of the ways to the planes. Summed
    // up front, that is `toward - turn * moved`, over the total weight.
    let (mut total, mut toward, mut turn) = (0.0, [0.0; 3], [[0.0; 3]; 3]);
    for (point, normal, weight) in planes {
        // As if the planes were lines in what is left to move in.
        let within = [0, 1, 2].map(|a| if free[a] { normal[a] } else { 0.0 });
        total += weight * dot(within, within);
        let away = dot(*normal, [0, 1, 2].map(|a| point[a] - x[a])) * weight;
        for a in 0..3 {
            toward[a] += away * normal[a];
            for b in 0..3 {
                turn[a][b] += weight * normal[a] * normal[b];
            }
        }
    }
    for a in (0..3).filter(|a| !free[*a]) {
        (toward[a], turn[a]) = (0.0, [0.0; 3]);
    }
    if total <= 1e-9 || toward == [0.0; 3] {
        return x;
    }
    let mut moved = [0.0; 3];
    for _ in 0..rounds {
        let back = turn.map(|row| dot(row, moved));
        let step = [0, 1, 2].map(|a| (toward[a] - back[a]) / total);
        for a in 0..3 {
            moved[a] += step[a];
        }
        if dot(step, step) < CLOSE * CLOSE {
            break;
        }
    }
    [0, 1, 2].map(|a| x[a] + moved[a])
}

impl Surface {
    /// Part of the cell that is solid, 0 to 1.
    pub fn fill(&self) -> f64 {
        self.fill as f64 / STEPS
    }

    /// Is the cell more solid than empty?
    pub fn is_solid(&self) -> bool {
        self.fill as f64 >= STEPS / 2.0
    }

    /// In a cell that spans 0 to 1.
    pub fn point(&self) -> [f64; 3] {
        self.point.map(|v| v as f64 / STEPS)
    }

    /// Direction out of the solid, of length 1.
    pub fn normal(&self) -> Option<[f64; 3]> {
        unit(self.normal.map(f64::from))
    }

    /// 1 for a flat surface, less for one that bends, 0 without direction.
    pub fn flatness(&self) -> f64 {
        let n = self.normal.map(|v| v as f64 / 127.0);
        dot(n, n).sqrt().min(1.0)
    }

    /// All of it, for hashing.
    pub(crate) fn words(&self) -> [u64; 2] {
        let [x, y, z] = self.point;
        let [a, b, c] = self.normal.map(|n| n as u8);
        let low = u64::from_le_bytes([x, y, z, a, b, c, self.area, self.fill]);
        [low, self.material as u64]
    }

    pub(crate) fn turned(self, by: Transform) -> Self {
        let (axes, flips) = (by.axes(), by.flips());
        let mut turned = self;
        for from in 0..3 {
            let to = axes[from] as usize;
            let (p, n) = (self.point[from], self.normal[from]);
            (turned.point[to], turned.normal[to]) = if flips[to] {
                (STEPS as u8 - p, -n)
            } else {
                (p, n)
            };
        }
        turned
    }

    /// How the plane through `point` with solid behind it divides a cell.
    pub(crate) fn plane(point: [f64; 3], normal: [f64; 3], material: u16) -> Side {
        let Some(normal) = unit(normal) else {
            return Side::Empty;
        };
        let above = dot(normal, point.map(|v| 0.5 - v));
        let reach = normal.iter().map(|n| n.abs()).sum::<f64>() / 2.0;
        // Planes that only touch the cell are its neighbour's.
        if above >= reach - 1e-9 {
            return Side::Empty;
        }
        if above <= 1e-9 - reach {
            return Side::Solid;
        }
        let piece = Piece {
            point: normal.map(|n| 0.5 - n * above),
            normal,
            area: 1.0,
            material,
        };
        // Exact for planes along the cell's sides or through its middle.
        let fill = 0.5 - above / reach / 2.0;
        Side::Cut(Self::gather(&[piece], fill, material))
    }

    /// The part of this surface in one octant, as if it were a plane.
    pub(crate) fn part(&self, octant: u8) -> Side {
        let Some(normal) = self.normal() else {
            return if self.is_solid() {
                Side::Solid
            } else {
                Side::Empty
            };
        };
        let corner = [0, 1, 2].map(|a| (octant >> a & 1) as f64);
        let point = self.point();
        let point = [0, 1, 2].map(|a| point[a] * 2.0 - corner[a]);
        Self::plane(point, normal, self.material)
    }

    pub(crate) const BYTES: usize = 10;

    pub(crate) fn to_bytes(self) -> [u8; Self::BYTES] {
        let [x, y, z] = self.point;
        let [a, b, c] = self.normal.map(|n| n as u8);
        let [low, high] = self.material.to_le_bytes();
        [x, y, z, a, b, c, self.area, self.fill, low, high]
    }

    /// None if no surface has these bytes.
    pub(crate) fn from_bytes(bytes: [u8; Self::BYTES]) -> Option<Self> {
        let [x, y, z, a, b, c, area, fill, low, high] = bytes;
        let (point, normal) = ([x, y, z], [a, b, c].map(|n| n as i8));
        let most = STEPS as u8;
        let fine = point.iter().all(|p| *p <= most) && fill <= most && !normal.contains(&i8::MIN);
        fine.then_some(Self {
            point,
            normal,
            area,
            fill,
            material: u16::from_le_bytes([low, high]),
        })
    }

    pub(crate) fn piece(&self) -> Option<Piece> {
        Some(Piece {
            point: self.point(),
            normal: self.normal()?.map(|n| n * self.flatness()),
            area: self.area as f64 / AREA_STEPS,
            material: self.material,
        })
    }

    /// One surface for several pieces. `material` counts only without pieces.
    pub(crate) fn gather(pieces: &[Piece], fill: f64, material: u16) -> Self {
        let area: f64 = pieces.iter().map(|p| p.area).sum();
        let mut sum = [0.0; 3];
        let mut middle = [0.5; 3];
        let mut material = material;
        if area > 0.0 {
            for a in 0..3 {
                sum[a] = pieces.iter().map(|p| p.normal[a] * p.area).sum();
                middle[a] = pieces.iter().map(|p| p.point[a] * p.area).sum::<f64>() / area;
            }
            // The material with most surface.
            let share = |m: u16| -> f64 {
                let same = pieces.iter().filter(|p| p.material == m);
                same.map(|p| p.area).sum()
            };
            let mut most = 0.0;
            for piece in pieces {
                let share = share(piece.material);
                if share > most || (share == most && piece.material > material) {
                    (most, material) = (share, piece.material);
                }
            }
        }
        // Surfaces that face each other leave no direction.
        let straight = area > 0.0 && dot(sum, sum).sqrt() > 0.3 * area;
        let normal = if straight {
            sum.map(|n| n / area)
        } else {
            [0.0; 3]
        };
        let point = if straight {
            let mut planes = [([0.0; 3], [0.0; 3], 0.0); MOST_PIECES];
            for (plane, p) in planes.iter_mut().zip(pieces) {
                *plane = (p.point, unit(p.normal).unwrap_or([0.0; 3]), p.area);
            }
            settle(middle, &planes[..pieces.len().min(MOST_PIECES)], [true; 3])
        } else {
            middle
        };
        // A little more, so that a half stays a half after rounding errors.
        let steps = |v: f64| (v.clamp(0.0, 1.0) * STEPS + 0.500_001) as u8;
        Self {
            point: point.map(steps),
            normal: normal.map(|n| (n * 127.0 + if n < 0.0 { -0.5 } else { 0.5 }) as i8),
            area: (area * AREA_STEPS + 0.5).min(255.0) as u8,
            fill: steps(fill),
            material,
        }
    }
}

/// Eight cells and the twelve sides between them.
pub(crate) const MOST_PIECES: usize = 20;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn more_rounds_tighten_a_bevel_without_unlocking_the_third_axis() {
        let n = std::f64::consts::FRAC_1_SQRT_2;
        let planes = [([0.; 3], [1., 0., 0.], 1.), ([0.; 3], [n, n, 0.], 1.)];
        let at = [0.6, 0.4, 0.9];
        let free = [true, true, false];
        let regular = settle(at, &planes, free);
        assert_eq!(regular, settle_steps(at, &planes, free, SETTLE_ROUNDS));
        let tight = settle_steps(at, &planes, free, 32);
        assert!(tight[0].hypot(tight[1]) < regular[0].hypot(regular[1]));
        assert_eq!(tight[2], at[2]);
    }
}
