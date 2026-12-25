//! A driving line: a closed or open Catmull-Rom spline through control points, resampled at
//! ~`spacing`, with nearest-point queries, heading and signed curvature in the ground plane.
//! Optional channels give the road surface height, width and bank (tilt) along the line;
//! arc length, heading and curvature stay planar, so flat lines are unchanged by them.

use crate::m;
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct Path {
    pub closed: bool,
    /// Sampled points (x, z).
    pub pts: Vec<[f32; 2]>,
    /// Arc length at each point.
    pub s: Vec<f32>,
    pub length: f32,
    /// Heading (rad, atan2(dx, dz)) and signed curvature (1/m, positive = turning left).
    pub heading: Vec<f32>,
    pub curvature: Vec<f32>,
    /// Whether the line has heights: only then does `nearest3` weigh height.
    pub has_y: bool,
    /// Road surface height, full width (m) and bank (rad, + = left edge higher) per point.
    pub y: Vec<f32>,
    pub width: Vec<f32>,
    pub tilt: Vec<f32>,
    /// Lane centres as lateral offsets (+ = left).
    pub lanes: Vec<f32>,
}

/// Optional per-control-point channels of a line (each `ctrl.len()` long).
#[derive(Clone, Copy, Default)]
pub struct Channels<'a> {
    pub y: Option<&'a [f32]>,
    pub width: Option<&'a [f32]>,
    pub tilt: Option<&'a [f32]>,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct PathPoint {
    pub index: usize,
    pub s: f32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub heading: f32,
    pub curvature: f32,
    /// Signed lateral offset of the query point (positive = left of the line).
    pub offset: f32,
    pub width: f32,
    pub tilt: f32,
    /// Height change per planar metre along the line.
    pub grade: f32,
}

fn catmull(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], p3: [f32; 2], t: f32) -> [f32; 2] {
    let t2 = t * t;
    let t3 = t2 * t;
    let f = |a: f32, b: f32, c: f32, d: f32| {
        0.5 * (2.0 * b
            + (-a + c) * t
            + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2
            + (-a + 3.0 * b - 3.0 * c + d) * t3)
    };
    [f(p0[0], p1[0], p2[0], p3[0]), f(p0[1], p1[1], p2[1], p3[1])]
}

impl Path {
    pub fn from_points(ctrl: &[[f32; 2]], closed: bool, spacing: f32) -> Path {
        Self::from_line(ctrl, Channels::default(), closed, spacing)
    }

    /// Like `from_points`, with optional height/width/tilt per control point. Planar sampling
    /// is identical; heights follow the same spline, width and tilt are linear between points.
    pub fn from_line(ctrl: &[[f32; 2]], ch: Channels, closed: bool, spacing: f32) -> Path {
        assert!(
            ctrl.len() >= 2
                && ctrl.iter().flatten().all(|x| x.is_finite())
                && spacing.is_finite()
                && spacing > 0.0,
            "path needs two finite points and positive spacing"
        );
        let n = ctrl.len();
        for c in [ch.y, ch.width, ch.tilt].into_iter().flatten() {
            assert!(
                c.len() == n && c.iter().all(|v| v.is_finite()),
                "line channels need one finite value per point"
            );
        }
        let chan = |c: Option<&[f32]>, i: isize| -> f32 {
            c.map_or(0.0, |c| {
                if closed {
                    c[i.rem_euclid(n as isize) as usize]
                } else {
                    c[i.clamp(0, n as isize - 1) as usize]
                }
            })
        };
        let get = |i: isize| -> [f32; 2] {
            if closed {
                ctrl[i.rem_euclid(n as isize) as usize]
            } else {
                ctrl[i.clamp(0, n as isize - 1) as usize]
            }
        };
        // Dense spline, then resample at even spacing.
        let segs = if closed { n } else { n - 1 };
        let mut dense = Vec::new();
        // Height, width, tilt beside each dense planar sample.
        let mut extra = Vec::new();
        for i in 0..segs as isize {
            for k in 0..40 {
                let t = k as f32 / 40.0;
                dense.push(catmull(get(i - 1), get(i), get(i + 1), get(i + 2), t));
                let y = catmull(
                    [chan(ch.y, i - 1), 0.0],
                    [chan(ch.y, i), 0.0],
                    [chan(ch.y, i + 1), 0.0],
                    [chan(ch.y, i + 2), 0.0],
                    t,
                )[0];
                let lerp = |c| chan(c, i) + (chan(c, i + 1) - chan(c, i)) * t;
                extra.push([y, lerp(ch.width), lerp(ch.tilt)]);
            }
        }
        let last = |i: isize| [chan(ch.y, i), chan(ch.width, i), chan(ch.tilt, i)];
        if !closed {
            dense.push(ctrl[n - 1]);
            extra.push(last(n as isize - 1));
        } else {
            dense.push(dense[0]);
            extra.push(extra[0]);
        }
        let mut pts = vec![dense[0]];
        let mut ex = vec![extra[0]];
        let mut acc = 0.0;
        for (k, w) in dense.windows(2).enumerate() {
            let d = m::sqrt((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2));
            acc += d;
            if acc >= spacing {
                pts.push(w[1]);
                ex.push(extra[k + 1]);
                acc = 0.0;
            }
        }
        if closed {
            // Drop the last point if it nearly duplicates the first.
            let l = pts[pts.len() - 1];
            if m::sqrt((l[0] - pts[0][0]).powi(2) + (l[1] - pts[0][1]).powi(2)) < spacing * 0.5 {
                pts.pop();
                ex.pop();
            }
        }
        if !closed && pts.last() != ctrl.last() {
            pts.push(ctrl[n - 1]);
            ex.push(last(n as isize - 1));
        }
        let mut path = Self::from_sampled(pts, closed);
        path.has_y = ch.y.is_some();
        path.y = ex.iter().map(|e| e[0]).collect();
        path.width = ex.iter().map(|e| e[1]).collect();
        path.tilt = ex.iter().map(|e| e[2]).collect();
        path
    }

    pub fn circle(cx: f32, cz: f32, r: f32, left_turn: bool, n: usize) -> Path {
        assert!(
            n >= 3 && r.is_finite() && r > 0.0 && cx.is_finite() && cz.is_finite(),
            "circle needs finite centre, positive radius and at least three samples"
        );
        // Centre (cx, cz); starts at (cx − sx·r, cz) heading +Z; a left turn bends toward +X.
        let sx = if left_turn { 1.0 } else { -1.0 };
        let pts: Vec<[f32; 2]> = (0..n)
            .map(|i| {
                let t = i as f32 / n as f32 * 2.0 * core::f32::consts::PI;
                [cx - sx * r * m::cos(t), cz + r * m::sin(t)]
            })
            .collect();
        Self::from_sampled(pts, true)
    }

    fn from_sampled(pts: Vec<[f32; 2]>, closed: bool) -> Path {
        let n = pts.len();
        let mut s = vec![0.0; n];
        for i in 1..n {
            s[i] = s[i - 1] + dist(pts[i - 1], pts[i]);
        }
        let length = if closed {
            s[n - 1] + dist(pts[n - 1], pts[0])
        } else {
            s[n - 1]
        };
        let idx = |i: isize| -> usize {
            if closed {
                i.rem_euclid(n as isize) as usize
            } else {
                i.clamp(0, n as isize - 1) as usize
            }
        };
        let mut heading = vec![0.0; n];
        let mut curvature = vec![0.0; n];
        for i in 0..n {
            let a = pts[idx(i as isize - 1)];
            let b = pts[idx(i as isize + 1)];
            heading[i] = m::atan2(b[0] - a[0], b[1] - a[1]);
        }
        for i in 0..n {
            let h0 = heading[idx(i as isize - 2)];
            let h1 = heading[idx(i as isize + 2)];
            let ds =
                dist(pts[idx(i as isize - 2)], pts[i]) + dist(pts[i], pts[idx(i as isize + 2)]);
            curvature[i] = if ds > 1e-3 {
                m::wrap(h1 - h0) / ds
            } else {
                0.0
            };
        }
        Path {
            closed,
            pts,
            s,
            length,
            heading,
            curvature,
            has_y: false,
            y: vec![0.0; n],
            width: vec![0.0; n],
            tilt: vec![0.0; n],
            lanes: Vec::new(),
        }
    }

    fn next(&self, i: usize) -> usize {
        if self.closed {
            (i + 1) % self.pts.len()
        } else {
            (i + 1).min(self.pts.len() - 1)
        }
    }

    /// Channels and grade on segment `i` at fraction `t`.
    fn point(&self, i: usize, t: f32, s: f32, offset: f32) -> PathPoint {
        let j = self.next(i);
        let (a, b) = (self.pts[i], self.pts[j]);
        let seg = dist(a, b);
        let lerp = |c: &[f32]| c[i] + (c[j] - c[i]) * t;
        PathPoint {
            index: i,
            s,
            x: a[0] + (b[0] - a[0]) * t,
            y: lerp(&self.y),
            z: a[1] + (b[1] - a[1]) * t,
            heading: self.heading[i],
            curvature: self.curvature[i],
            offset,
            width: lerp(&self.width),
            tilt: lerp(&self.tilt),
            grade: if seg > 1e-6 {
                (self.y[j] - self.y[i]) / seg
            } else {
                0.0
            },
        }
    }

    /// Nearest sampled segment to (x, z). `hint` limits the search around a previous index when
    /// given (so a line that crosses itself is followed in order).
    pub fn nearest(&self, x: f32, z: f32, hint: Option<usize>) -> PathPoint {
        self.search(x, None, z, hint)
    }

    /// Nearest point in 3D: as `nearest`, but on lines with heights the height difference
    /// (weighted ×2) also counts, so a bridge and the road under it are told apart. With a
    /// hint the search stays near the previous index, so crossings are followed in order.
    /// Flat lines give exactly `nearest`.
    pub fn nearest3(&self, x: f32, y: f32, z: f32, hint: Option<usize>) -> PathPoint {
        self.search(x, self.has_y.then_some(y), z, hint)
    }

    fn search(&self, x: f32, y: Option<f32>, z: f32, hint: Option<usize>) -> PathPoint {
        let n = self.pts.len();
        let (from, count) = match hint {
            Some(h) if self.closed => (h as isize - 20, 60usize),
            Some(h) => ((h as isize - 20).max(0), 60usize.min(n)),
            None => (0, n),
        };
        let mut best = (f32::MAX, 0usize, 0.0f32);
        for k in 0..count as isize {
            let i0 = if self.closed {
                (from + k).rem_euclid(n as isize) as usize
            } else {
                (from + k).clamp(0, n as isize - 1) as usize
            };
            let i1 = if self.closed {
                (i0 + 1) % n
            } else {
                (i0 + 1).min(n - 1)
            };
            let a = self.pts[i0];
            let b = self.pts[i1];
            let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
            let len2 = dx * dx + dz * dz;
            let t = if len2 > 0.0 {
                (((x - a[0]) * dx + (z - a[1]) * dz) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let px = a[0] + dx * t;
            let pz = a[1] + dz * t;
            let mut d2 = (x - px).powi(2) + (z - pz).powi(2);
            if let Some(y) = y {
                let py = self.y[i0] + (self.y[i1] - self.y[i0]) * t;
                d2 += (2.0 * (y - py)).powi(2);
            }
            if d2 < best.0 {
                best = (d2, i0, t);
            }
        }
        let (_, i, t) = best;
        let j = self.next(i);
        let a = self.pts[i];
        let b = self.pts[j];
        let px = a[0] + (b[0] - a[0]) * t;
        let pz = a[1] + (b[1] - a[1]) * t;
        let h = self.heading[i];
        // Left of heading (atan2(dx, dz) convention): left = (cos h, −sin h).
        let offset = (x - px) * m::cos(h) - (z - pz) * m::sin(h);
        self.point(i, t, self.s[i] + t * dist(a, b), offset)
    }

    fn wrap_s(&self, s: f32) -> f32 {
        if self.closed {
            s.rem_euclid(self.length)
        } else {
            s.clamp(0.0, self.length)
        }
    }

    /// Sample index at a (wrapped) arc length.
    fn index_at(&self, s: f32) -> usize {
        // Binary search on arc length.
        match self.s.binary_search_by(|v| v.partial_cmp(&s).unwrap()) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        }
        .min(self.pts.len() - 1)
    }

    /// The point at arc length `s` (wrapped on closed lines).
    pub fn at(&self, s: f32) -> PathPoint {
        let s = self.wrap_s(s);
        let i = self.index_at(s);
        let seg = dist(self.pts[i], self.pts[self.next(i)]);
        let t = if seg > 0.0 {
            ((s - self.s[i]) / seg).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.point(i, t, s, 0.0)
    }

    /// Signed curvature at arc length `s` (same as `at(s).curvature`).
    pub fn curvature_at(&self, s: f32) -> f32 {
        self.curvature[self.index_at(self.wrap_s(s))]
    }

    /// Mean curvature over [s, s + len].
    pub fn curvature_ahead(&self, s: f32, len: f32) -> f32 {
        let steps = ((len / 1.0) as usize).max(1);
        let mut acc = 0.0;
        for k in 0..steps {
            acc += self.curvature_at(s + k as f32 * len / steps as f32);
        }
        acc / steps as f32
    }
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    m::sqrt((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2))
}
