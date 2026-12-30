//! Changes to the picture. The app turns them on, other callers choose.

use glam::Vec3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Effects {
    pub wind: bool,
    pub leaves: bool,
    pub rim: bool,
}

impl Effects {
    pub fn all() -> Self {
        Self {
            wind: true,
            leaves: true,
            rim: true,
        }
    }

    /// Direction and strength, time and the number of pixels per metre at one metre.
    pub(crate) fn breeze(self, wind: Option<Vec3>, seconds: f32, pixels: f32) -> [f32; 4] {
        if !self.wind || seconds == 0.0 {
            return [0.; 4];
        }
        let v = wind.unwrap_or(Vec3::new(4., 0., 2.)) * Vec3::new(1., 0., 1.);
        let v = v / v.length().max(7.);
        [v.x, v.z, seconds, pixels]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calm_and_storm() {
        let on = Effects::all();
        let storm = Some(Vec3::new(30., 0., 40.));
        assert_eq!(on.breeze(storm, 0., 800.), [0.; 4]);
        assert_eq!(Effects::default().breeze(storm, 1., 800.), [0.; 4]);
        assert_eq!(on.breeze(storm, 1., 800.), [0.6, 0.8, 1., 800.]);
        assert_eq!(on.breeze(Some(Vec3::Y), 1., 800.)[..2], [0., 0.]);
    }
}
