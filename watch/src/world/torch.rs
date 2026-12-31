//! Keep the dial's topology fixed. A stroke lowers the surface along a segment
//! and pushes a little metal up at the edges. Only the heat fades with time.
use super::*;

pub(super) struct Dial {
    first: usize,
    clean: Vec<Vertex>,
    surface: Vec<Vertex>,
    heat: Vec<(usize, f32, f32)>,
    dirty: Option<std::ops::Range<usize>>,
}

impl Dial {
    pub(super) fn new(first: usize, vertices: &[Vertex]) -> Self {
        Self {
            first,
            clean: vertices.to_vec(),
            surface: vertices.to_vec(),
            heat: Vec::new(),
            dirty: None,
        }
    }

    pub(super) fn reset(&mut self) {
        self.surface.copy_from_slice(&self.clean);
        self.heat.clear();
        self.dirty = Some(0..self.clean.len());
    }

    pub(super) fn stroke(&mut self, a: Vec2, b: Vec2, time: f32, cut: f32) {
        let line = b - a;
        let inv = 1. / line.length_squared().max(1e-10);
        let low = a.min(b) - Vec2::splat(0.044);
        let high = a.max(b) + Vec2::splat(0.044);
        for (i, v) in self.surface.iter_mut().enumerate() {
            let [x, y, _] = v.position;
            if x < low.x || x > high.x || y < low.y || y > high.y || x > cut {
                continue;
            }
            let p = Vec2::new(x, y) - a;
            let d = p - line * (p.dot(line) * inv).clamp(0., 1.);
            let radius = d.length();
            if radius >= 0.044 {
                continue;
            }
            let hot = (1. - radius / 0.044).powi(2);
            let f = radius / 0.017;
            let centre = (-f * f).exp();
            let lip = (-(f - 1.42).powi(2) * 4.).exp();
            let z = -0.02 - 0.023 * centre + 0.004 * lip;
            if z < v.position[2] || (v.position[2] >= -0.02 && z > v.position[2]) {
                let slope = (0.046 * f * centre - 0.032 * (f - 1.42) * lip) / 0.017;
                v.position[2] = z;
                v.normal = (-slope * d.normalize_or_zero())
                    .extend(1.)
                    .normalize()
                    .extend(0.)
                    .to_array()
                    .map(|x| (127. * x).round() as i8);
            }
            self.heat.push((i, time, hot));
        }
    }

    pub(super) fn update(&mut self, renderer: &mut Renderer, time: f32) {
        let mut range = self.dirty.take().unwrap_or(self.surface.len()..0);
        self.heat.retain(|&(i, start, hot)| {
            let v = &mut self.surface[i];
            let t = (time - start).max(0.);
            let glow = hot * (1. - t / 1.35).max(0.);
            let cold = if v.position[2] < -0.026 {
                [30, 14, 9, 22 + 16]
            } else if v.position[2] > -0.0195 {
                [211, 120, 54, 64 + 6]
            } else {
                self.clean[i].color
            };
            v.color = if glow > 0.025 {
                [
                    (255. * (glow * 5.).min(1.)) as u8,
                    (250. * glow) as u8,
                    (130. * glow.powi(3)) as u8,
                    0,
                ]
            } else {
                cold
            };
            range.start = range.start.min(i);
            range.end = range.end.max(i + 1);
            glow > 0.025
        });
        if !range.is_empty() {
            renderer.update_thing_vertices(self.first + range.start, &self.surface[range]);
        }
    }
}
