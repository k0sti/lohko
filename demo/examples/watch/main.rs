//! A watch on smoked glass, in motion or in a repeatable offscreen frame.

#[path = "../common/egl.rs"]
mod egl;
mod window;
mod world;

use glam::{Mat4, Quat, Vec3, vec3};
use glow::HasContext;
use lohko_render::{
    camera::Camera,
    draw::{Chunks, Pass, Renderer},
};
use std::{error::Error, path::Path, time::Instant};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const SIZE: (i32, i32) = (1280, 720);
const HZ: u32 = 60;

const TARGET: Vec3 = vec3(0.06, 0., -0.09);
const UP: Vec3 = vec3(-0.62, 1., 0.);

fn automatic(time: f32) -> Vec3 {
    let wave = (time * 0.42).sin();
    vec3(2.4 + 1.48 * wave, -3.5 - 0.45 * wave, 4.7 - 0.9 * wave)
}

// The watch stands on the XY plane. Map the orbit camera's Y up to Z up.
struct Orbit {
    camera: Camera,
    initial_yaw: f32,
    aim: Vec3,
}

impl Orbit {
    fn from_eye(eye: Vec3) -> Self {
        let v = eye - TARGET;
        let yaw = v.x.atan2(-v.y);
        Self {
            camera: Camera {
                target: Vec3::ZERO,
                yaw,
                pitch: v.z.atan2(v.truncate().length()),
                distance: v.length(),
            },
            initial_yaw: yaw,
            aim: TARGET,
        }
    }

    fn side() -> Self {
        Self {
            camera: Camera {
                target: Vec3::ZERO,
                yaw: -1.47,
                pitch: 0.32,
                distance: 3.89,
            },
            initial_yaw: (-UP.x).atan2(UP.y),
            aim: vec3(0., 0., -0.42),
        }
    }

    fn drag(&mut self, dx: f32, dy: f32) {
        self.camera.orbit(dx, dy);
        // Keep the eye above the glass and clear of the strap.
        self.camera.pitch = self.camera.pitch.max(0.32);
    }

    fn zoom(&mut self, steps: f32) {
        self.camera.distance = (self.camera.distance * 0.9_f32.powf(steps)).clamp(2.0, 9.0);
    }

    fn pose(&self) -> (Vec3, Vec3) {
        let v = self.camera.eye();
        let up = Quat::from_rotation_z(self.camera.yaw - self.initial_yaw) * UP;
        // Level the horizon for low views, where the dial's up direction
        // would otherwise lie nearly along the line of sight.
        let level = ((0.60 - self.camera.pitch) / 0.28).clamp(0., 1.);
        (TARGET + vec3(v.x, -v.z, v.y), up.lerp(Vec3::Z, level))
    }
}

struct Demo {
    eye: Vec3,
    orbit: Option<Orbit>,
    renderer: Renderer,
    watch: world::Watch,
}

impl Demo {
    fn new(gl: glow::Context) -> Result<Self> {
        let mut renderer = Renderer::new(gl)?;
        println!("{}", renderer.description());
        renderer.set_studio(true)?;
        renderer.mirror = Some(world::MIRROR);
        let watch = world::world(&mut renderer);
        Ok(Self {
            renderer,
            watch,
            eye: automatic(0.),
            orbit: None,
        })
    }

    fn orbit(&mut self) -> &mut Orbit {
        self.orbit.get_or_insert_with(|| Orbit::from_eye(self.eye))
    }

    fn frame(&mut self, size: (i32, i32), time: f32) -> Pass<'static> {
        self.watch.tick(&mut self.renderer, time);
        let (eye, up) = self
            .orbit
            .as_ref()
            .map_or_else(|| (automatic(time), UP), Orbit::pose);
        self.eye = eye;
        let aim = self.orbit.as_ref().map_or(TARGET, |v| v.aim);
        let look = Mat4::look_to_rh(Vec3::ZERO, (aim - eye).normalize(), up.normalize());
        let aspect = size.0 as f32 / size.1 as f32;
        let lens = Mat4::perspective_rh_gl(
            2. * (0.20 * 1.0_f32.max(1.25 / aspect)).atan(),
            aspect,
            0.1,
            50.,
        );
        Pass {
            view_projection: lens * look,
            chunks: Some(Chunks {
                keys: &[],
                size: 32.,
                borders: &[],
                eye: eye.as_dvec3(),
                haze: false,
                tint_lod: false,
                edges: false,
                smooth: 1.,
                plants: false,
                walls: false,
                cut: None,
            }),
        }
    }

    fn bench(&mut self) -> Result<()> {
        self.renderer.prepare_offscreen(SIZE)?;
        for (studio, mirror) in [(false, false), (true, false), (true, true)] {
            self.renderer.set_studio(studio)?;
            self.renderer.mirror = mirror.then_some(world::MIRROR);
            let mut ms = Vec::new();
            for frame in -12..360 {
                let start = Instant::now();
                let pass = self.frame(SIZE, frame as f32 / HZ as f32);
                self.renderer.draw_offscreen(&pass, (1, 1));
                // Complete all GPU work, including tiles outside the pixel read back.
                unsafe {
                    self.renderer.gl().finish();
                }
                if frame >= 0 {
                    ms.push(start.elapsed().as_secs_f64() * 1000.);
                }
            }
            // SAFETY: the same EGL context is still current.
            let error = unsafe { self.renderer.gl().get_error() };
            if error != glow::NO_ERROR {
                return Err(format!("GL error {error:#x}").into());
            }
            ms.sort_by(f64::total_cmp);
            let missed = ms.iter().filter(|t| **t > 1000. / HZ as f64).count();
            println!(
                "studio {studio}, mirror {mirror}: {:.2} ms median, {:.2} ms p95, {missed}/360 over budget",
                ms[180], ms[341]
            );
        }
        Ok(())
    }

    fn still(&mut self, path: &Path, time: f32) -> Result<()> {
        let size = (SIZE.0 * 2, SIZE.1 * 2);
        self.renderer.prepare_offscreen(size)?;
        let pass = self.frame(size, time);
        let (pixels, drawn) = self.renderer.draw_offscreen(&pass, size);
        if time == 0. {
            println!("{} triangles", drawn.triangles);
        }
        egl::write(path, &pixels, size)
    }
}

const HELP: &str = "watch [--fps 1..1000|max] [--frames N] | [--side] --still FILE.png [SECONDS] | --bench | [--side] --sequence DIR N
Drag to orbit, scroll to zoom, E inspects the engraving, R resumes the automatic camera.
M toggles the mirror, S toggles studio lighting, Escape exits.";

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    let side = args.first() == Some(&"--side");
    let args = if side { &args[1..] } else { &args[..] };
    if side && !matches!(args.first(), Some(&"--still" | &"--sequence")) {
        return Err(HELP.into());
    }
    match args {
        ["--help"] => {
            println!("{HELP}");
            Ok(())
        }
        ["--bench"] | ["--still", _] | ["--still", _, _] | ["--sequence", _, _] => {
            let (gl, _context) = egl::context()?;
            let mut demo = Demo::new(gl)?;
            if side {
                demo.orbit = Some(Orbit::side());
            }
            match args[0] {
                "--bench" => demo.bench(),
                "--sequence" => {
                    let folder = Path::new(args[1]);
                    let frames = args[2].parse::<std::num::NonZeroU32>()?.get();
                    std::fs::create_dir_all(folder)?;
                    for i in 0..frames {
                        demo.still(&folder.join(format!("{i:05}.png")), i as f32 / HZ as f32)?;
                    }
                    Ok(())
                }
                _ => demo.still(
                    Path::new(args[1]),
                    args.get(2).map_or(Ok(0.), |t| t.parse())?,
                ),
            }
        }
        _ => {
            let mut rate = Some(HZ);
            let mut frames = None;
            for pair in args.chunks(2) {
                match pair {
                    ["--fps", "max"] => rate = None,
                    ["--fps", n] => {
                        rate = Some(
                            n.parse()
                                .ok()
                                .filter(|n| (1..=1000).contains(n))
                                .ok_or(HELP)?,
                        )
                    }
                    ["--frames", n] => frames = Some(n.parse::<std::num::NonZeroU32>()?.get()),
                    _ => return Err(HELP.into()),
                }
            }
            window::run(rate, frames)
        }
    }
}

#[test]
#[ignore = "requires an EGL device"]
fn toggling_the_mirror_changes_the_glass_and_restores_the_original_frame() -> Result<()> {
    let (gl, _context) = egl::context()?;
    let mut demo = Demo::new(gl)?;
    let size = (480, 270);
    demo.renderer.prepare_offscreen(size)?;
    let pass = demo.frame(size, 3.75);
    let r = &mut demo.renderer;
    let (with, reflected) = r.draw_offscreen(&pass, size);
    r.mirror = None;
    let (without, plain) = r.draw_offscreen(&pass, size);
    assert!(reflected.triangles > plain.triangles);
    let changed = with
        .chunks_exact(4)
        .zip(without.chunks_exact(4))
        .filter(|(a, b)| a[0].abs_diff(b[0]) > 5)
        .count();
    assert!(
        changed > 500 && changed < 100_000,
        "{changed} reflected pixels"
    );
    r.set_studio(false)?;
    assert_ne!(without, r.draw_offscreen(&pass, size).0);
    r.set_studio(true)?;
    r.mirror = Some(world::MIRROR);
    let restored = r.draw_offscreen(&pass, size).0;
    assert!(with == restored);
    Ok(())
}

#[test]
fn orbit_starts_at_the_current_eye_and_stays_above_the_glass() {
    for time in [0., 3.75, 11.25] {
        let eye = automatic(time);
        let mut orbit = Orbit::from_eye(eye);
        let (start, up) = orbit.pose();
        assert!(start.abs_diff_eq(eye, 1e-5));
        assert_eq!(up, UP);
        orbit.drag(130., 0.);
        let (turned, _) = orbit.pose();
        assert!(turned.distance(eye) > 1.);
        assert!((turned.distance(TARGET) - eye.distance(TARGET)).abs() < 1e-5);
        for steps in [1000., -1000.] {
            orbit.drag(40., -steps);
            orbit.zoom(steps);
            let (at, up) = orbit.pose();
            assert!(at.z > 0.5 && (1.999..=9.001).contains(&at.distance(TARGET)));
            assert!(Mat4::look_at_rh(at, TARGET, up.normalize()).is_finite());
        }
    }
}

#[test]
#[ignore = "requires an EGL device"]
fn the_engraving_changes_in_a_stationary_view() -> Result<()> {
    let (gl, _context) = egl::context()?;
    let mut demo = Demo::new(gl)?;
    demo.orbit = Some(Orbit::side());
    let size = (640, 360);
    demo.renderer.prepare_offscreen(size)?;
    let mut picture = |t| {
        let pass = demo.frame(size, t);
        (
            pass.view_projection,
            demo.renderer.draw_offscreen(&pass, size).0,
        )
    };
    let (start, a) = picture(0.);
    let (end, b) = picture(1.5);
    assert_eq!(start, end);
    // Only the band outside the dial, clear of the moving hands. Rows start at the bottom.
    let strip = 105 * 640 * 4..165 * 640 * 4;
    let changes = a[strip.clone()]
        .chunks_exact(4)
        .zip(b[strip].chunks_exact(4))
        .filter(|(p, q)| p[0].abs_diff(q[0]) > 35)
        .count();
    assert!(changes > 200, "{changes} pixels changed");
    Ok(())
}
