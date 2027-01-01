//! The broadcast wordmark and 24-hour readout. Lay out in a 720-high frame
//! and place just beyond the camera's near plane, facing the viewer.
use super::*;

const WHITE: Finish = [244, 241, 227, 0];
const AMBER: Finish = [255, 158, 66, 0];

pub(crate) struct Ident {
    logo: usize,
    dot: usize,
    digits: [usize; 10],
}

impl Builder {
    pub(super) fn ident(&mut self) -> Ident {
        self.logo(Vec3::ZERO, WHITE);
        let logo = self.end();
        let digits = std::array::from_fn(|i| {
            let code = [0x3f, 0x06, 0x5b, 0x4f, 0x66, 0x6d, 0x7d, 0x07, 0x7f, 0x6f][i];
            for (j, (x, y)) in [
                (0., 12.),
                (7., 6.),
                (7., -6.),
                (0., -12.),
                (-7., -6.),
                (-7., 6.),
                (0., 0.),
            ]
            .into_iter()
            .enumerate()
            {
                if code & (1 << j) != 0 {
                    let size = if x == 0. {
                        vec3(15., 3., 0.)
                    } else {
                        vec3(3., 12., 0.)
                    };
                    self.bar(vec3(x, y, 0.), size, 0., WHITE);
                }
            }
            self.end()
        });
        self.bar(Vec3::ZERO, vec3(1., 1., 0.), 0., AMBER);
        Ident {
            logo,
            digits,
            dot: self.end(),
        }
    }
}

impl Ident {
    pub(crate) fn place(
        &self,
        out: &mut Vec<Loose>,
        shot: &crate::Shot,
        aspect: f32,
        hour: f64,
        clear: usize,
    ) {
        let back = (shot.eye - shot.aim).normalize();
        let right = crate::UP.cross(back).normalize();
        let up = back.cross(right);
        let rotation = Quat::from_mat3(&glam::Mat3::from_cols(right, up, back));
        let scale = 0.1 * 0.4 * 1.0_f32.max(1.25 / aspect) / 720.;
        let anchor = shot.eye - back * 0.1 + scale * (right * (50. - 360. * aspect) - up * 306.);
        let mut stamp = |model, x: f32, y: f32, w: f32, h: f32| {
            let mut item = instance(model);
            item.casts = clear;
            item.turn = rotation.to_array();
            item.middle = (anchor + scale * (right * x + up * y)).to_array();
            item.size = [scale * w, scale * h, scale];
            out.push(item);
        };
        stamp(self.logo, 78., 0., 380., 380.);
        let minutes = (hour.rem_euclid(24.) * 60. + 1e-7).floor() as usize % 1440;
        let (h, m) = (minutes / 60, minutes % 60);
        for (i, x) in [
            (h / 10, 205.),
            (h % 10, 230.),
            (m / 10, 272.),
            (m % 10, 297.),
        ] {
            stamp(self.digits[i], x, 0., 1., 1.);
        }
        for y in [-6., 6.] {
            stamp(self.dot, 251., y, 5., 5.);
        }
        stamp(self.dot, 175., 0., 3., 30.);
    }
}
