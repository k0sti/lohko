use glam::{DVec3, Mat4, Vec3};

/// Orbits a target inside the root cube.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub target: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            target: Vec3::new(0.5, 0.3, 0.5),
            yaw: 0.7,
            pitch: 0.5,
            distance: 1.8,
        }
    }
}

impl Camera {
    /// Turn by a pointer movement in pixels.
    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * 0.005;
        self.pitch = (self.pitch + dy * 0.005).clamp(-1.5, 1.5);
    }

    /// Positive steps move closer.
    pub fn zoom(&mut self, steps: f32) {
        self.distance = (self.distance * 0.9f32.powf(steps)).clamp(0.02, 5.0);
    }

    pub fn eye(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        self.target + Vec3::new(sy * cp, sp, cy * cp) * self.distance
    }

    pub fn view_projection(&self, aspect: f32) -> Mat4 {
        let near = (self.distance * 0.02).min(0.01);
        Mat4::perspective_rh_gl(0.9, aspect, near, 10.0)
            * Mat4::look_at_rh(self.eye(), self.target, Vec3::Y)
    }
}

/// Flies over the huge terrain. Positions are in voxels.
#[derive(Clone, Copy, Debug)]
pub struct Fly {
    pub position: DVec3,
    pub yaw: f32,
    pub pitch: f32,
}

impl Fly {
    pub fn turn(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * 0.003;
        self.pitch = (self.pitch - dy * 0.003).clamp(-1.57, 1.57);
    }

    pub fn forward(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        Vec3::new(-sy * cp, sp, -cy * cp)
    }

    pub fn right(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        Vec3::new(cy, 0.0, -sy)
    }

    /// For positions relative to the camera. `altitude` is above the ground.
    pub fn view_projection(&self, aspect: f32, altitude: f32) -> Mat4 {
        let near = (altitude * 0.1).clamp(0.3, 500.0);
        let up = self.right().cross(self.forward());
        Mat4::perspective_rh_gl(1.0, aspect, near, 2e6)
            * Mat4::look_to_rh(Vec3::ZERO, self.forward(), up)
    }
}
