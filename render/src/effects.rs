//! Changes to the picture. The app turns them on, other callers choose.

use glam::Vec3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Effects {
    pub wind: bool,
    pub leaves: bool,
    pub rim: bool,
    pub grain: bool,
    pub corners: bool,
    pub grade: bool,
    pub bloom: bool,
    pub surfaces: bool,
    /// Linear material lighting for terrain worlds at high detail.
    pub world_light: bool,
    pub beams: bool,
    pub mist: bool,
}

impl Effects {
    pub fn all() -> Self {
        Self {
            wind: true,
            leaves: true,
            rim: true,
            grain: true,
            corners: true,
            grade: true,
            bloom: true,
            surfaces: true,
            world_light: true,
            beams: true,
            mist: true,
        }
    }

    /// Leave out small details when the picture takes too long.
    pub fn eased(mut self, ease: f64) -> Self {
        self.beams &= ease >= 0.7;
        self.mist &= ease >= 0.5;
        self.surfaces &= ease >= 0.5;
        self.world_light &= self.surfaces && ease >= 0.8;
        self.wind &= ease >= 0.5;
        self.rim &= ease >= 0.5;
        self.leaves &= ease >= 0.5;
        self.grain &= ease >= 0.5;
        self.corners &= ease >= 0.7;
        self.bloom &= ease >= 0.7;
        self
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
    fn small_details() {
        let on = Effects::all();
        assert!(on.eased(0.7).corners && on.eased(0.7).bloom);
        assert!(!on.eased(0.69).bloom && !on.eased(0.69).beams);
        assert!(!on.eased(0.69).corners);
        assert!(on.eased(0.5).grain);
        assert!(on.eased(0.8).world_light);
        assert!(!on.eased(0.79).world_light);
        assert!(
            !Effects {
                surfaces: false,
                ..on
            }
            .eased(1.)
            .world_light
        );
        let low = on.eased(0.49);
        assert!(!low.grain && !low.leaves && !low.wind && !low.rim);
        assert!(low.grade && !low.mist && !low.surfaces);
        assert_eq!(Effects::default().eased(1.), Effects::default());
    }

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
