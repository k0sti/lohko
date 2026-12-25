//! Tire model: Pacejka Magic Formula shapes on a normalized combined slip (friction ellipse),
//! load sensitivity, and a first-order relaxation (tire deflection) state per direction that also
//! keeps the tire stable at walking speed and lets a parked car hold on a slope.
//!
//! Combined slip: with s_x = κ/κ_peak and s_y = α/α_peak, s = |(s_x, s_y)|,
//!   Fx = Dx · MFx(s) · s_x / s,   Fy = Dy · MFy(s) · s_y / s,
//! where MF(s) = sin(C · atan(B s − E (B s − atan(B s)))) has its peak at s = 1. The resultant
//! never leaves the ellipse (Fx/Dx)² + (Fy/Dy)² ≤ 1.
//!
//! Relaxation: u is the contact-patch deflection (m).
//!   du_x/dt = (ω r − v_x) − |v_x| u_x / σ_x      κ = u_x / σ_x
//!   du_y/dt = −v_y − |v_x| u_y / σ_y            tan α = u_y / σ_y
//! integrated implicitly, so the steady state is the textbook slip and at standstill the
//! deflection acts as a (damped) spring instead of dividing by zero.

use crate::m;
use crate::params::TireParams;

#[derive(Clone, Copy, Debug, Default)]
pub struct TireState {
    pub u_x: f32,
    pub u_y: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TireOutput {
    pub fx: f32,
    pub fy: f32,
    /// Slip ratio κ (positive = wheelspin).
    pub slip_ratio: f32,
    /// Slip angle α in radians (positive = contact patch sliding to the right of the wheel).
    pub slip_angle: f32,
    /// Combined normalized slip s (1 = at the peak).
    pub combined: f32,
}

#[derive(Clone, Debug)]
pub struct TireModel {
    p: TireParams,
    b_x: f32,
    b_y: f32,
    alpha_peak: f32,
}

fn mf(s: f32, b: f32, c: f32, e: f32) -> f32 {
    let bs = b * s;
    m::sin(c * m::atan(bs - e * (bs - m::atan(bs))))
}

/// B such that the Magic Formula peaks at s = 1 for the given C and E.
fn solve_b(c: f32, e: f32) -> f32 {
    let target = m::tan(core::f32::consts::FRAC_PI_2 / c.max(1.01));
    // phi(B) = B − E (B − atan B) is monotonic in B for E < 1.
    let (mut lo, mut hi) = (0.01f32, 100.0f32);
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        let phi = mid - e * (mid - m::atan(mid));
        if phi < target { lo = mid } else { hi = mid }
    }
    0.5 * (lo + hi)
}

impl TireModel {
    pub fn new(p: &TireParams) -> Self {
        TireModel {
            b_x: solve_b(p.shape_x, p.curvature_x),
            b_y: solve_b(p.shape_y, p.curvature_y),
            alpha_peak: p.peak_slip_angle_deg.to_radians(),
            p: p.clone(),
        }
    }

    pub fn params(&self) -> &TireParams {
        &self.p
    }

    fn peak_forces(&self, fz: f32) -> (f32, f32) {
        let ls =
            (1.0 - self.p.load_sensitivity * (fz / self.p.nominal_load_n - 1.0)).clamp(0.6, 1.3);
        (self.p.mu_x * fz * ls, self.p.mu_y * fz * ls)
    }

    /// Small-slip stiffness of the deflection spring (N/m) for each direction.
    fn deflection_stiffness(&self, fz: f32) -> (f32, f32) {
        let (dx, dy) = self.peak_forces(fz);
        let kx = dx * self.p.shape_x * self.b_x / self.p.peak_slip_ratio / self.p.relaxation_x_m;
        let ky = dy * self.p.shape_y * self.b_y / self.alpha_peak / self.p.relaxation_y_m;
        (kx, ky)
    }

    /// Advance the relaxation state by `dt` and return the forces in the tire frame.
    ///
    /// * `vx`, `vy`: contact-point velocity along the wheel heading and to its left (m/s)
    /// * `wheel_speed`: ω · r (m/s)
    /// * `fz`: normal load (N); zero means airborne
    /// * `wheel_mass`: I / r², the effective mass of the spinning wheel (for low-speed damping)
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &self,
        st: &mut TireState,
        vx: f32,
        vy: f32,
        wheel_speed: f32,
        fz: f32,
        wheel_mass: f32,
        dt: f32,
    ) -> TireOutput {
        let sx = self.p.relaxation_x_m;
        let sy = self.p.relaxation_y_m;
        if fz <= 0.0 {
            st.u_x = 0.0;
            st.u_y = 0.0;
            return TireOutput::default();
        }
        let avx = m::abs(vx);
        let ux0 = st.u_x;
        let uy0 = st.u_y;
        // Implicit Euler of du/dt = slip_velocity − |vx| u / σ.
        st.u_x = (ux0 + (wheel_speed - vx) * dt) / (1.0 + avx * dt / sx);
        st.u_y = (uy0 - vy * dt) / (1.0 + avx * dt / sy);
        // Deflection limits. At speed the state is effectively the relaxed slip (ratio ±2, angle
        // ±85°). At walking speed it is a real patch deflection, which cannot grow past the
        // sliding point: beyond it the patch slides, so clamp near the peak-force deflection.
        let blend = ((avx - 2.0) / 4.0).clamp(0.0, 1.0);
        let ux_max =
            sx * (1.3 * self.p.peak_slip_ratio + blend * (2.0 - 1.3 * self.p.peak_slip_ratio));
        let uy_lo = 1.3 * m::tan(self.alpha_peak);
        let uy_max = sy * (uy_lo + blend * (11.4 - uy_lo));
        st.u_x = st.u_x.clamp(-ux_max, ux_max);
        st.u_y = st.u_y.clamp(-uy_max, uy_max);

        let kappa = st.u_x / sx;
        // u_y > 0 means the patch is deflected left, i.e. the wheel slides to the right.
        let alpha = m::atan(st.u_y / sy);
        let nx = kappa / self.p.peak_slip_ratio;
        let ny = alpha / self.alpha_peak;
        let s = m::sqrt(nx * nx + ny * ny);
        let (dx, dy) = self.peak_forces(fz);
        let (mut fx, mut fy) = if s > 1e-6 {
            (
                dx * mf(s, self.b_x, self.p.shape_x, self.p.curvature_x) * nx / s,
                dy * mf(s, self.b_y, self.p.shape_y, self.p.curvature_y) * ny / s,
            )
        } else {
            (0.0, 0.0)
        };

        // Low-speed damping of the deflection spring; fades out by 4 m/s where the
        // |vx|/σ relaxation term already damps it.
        let fade = (1.0 - avx / 4.0).clamp(0.0, 1.0);
        if fade > 0.0 {
            let (kx, ky) = self.deflection_stiffness(fz);
            let corner_mass = fz / 9.81;
            let zeta = self.p.low_speed_damping;
            let cx = zeta * 2.0 * m::sqrt(kx * wheel_mass.min(corner_mass));
            let cy = zeta * 2.0 * m::sqrt(ky * corner_mass);
            fx += fade * cx * (st.u_x - ux0) / dt;
            fy += fade * cy * (st.u_y - uy0) / dt;
        }

        // Stay inside the friction ellipse.
        let e = (fx / dx) * (fx / dx) + (fy / dy) * (fy / dy);
        if e > 1.0 {
            let k = 1.0 / m::sqrt(e);
            fx *= k;
            fy *= k;
        }
        TireOutput {
            fx,
            fy,
            slip_ratio: kappa,
            slip_angle: alpha,
            combined: s,
        }
    }

    /// Steady-state pure lateral force at slip angle `alpha` (rad), for tests and tuning tools.
    pub fn steady_fy(&self, alpha: f32, fz: f32) -> f32 {
        let (_, dy) = self.peak_forces(fz);
        let s = alpha / self.alpha_peak;
        dy * mf(m::abs(s), self.b_y, self.p.shape_y, self.p.curvature_y) * s.signum()
    }

    /// Steady-state pure longitudinal force at slip ratio `kappa`.
    pub fn steady_fx(&self, kappa: f32, fz: f32) -> f32 {
        let (dx, _) = self.peak_forces(fz);
        let s = kappa / self.p.peak_slip_ratio;
        dx * mf(m::abs(s), self.b_x, self.p.shape_x, self.p.curvature_x) * s.signum()
    }
}
