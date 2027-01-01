//! A watch on smoked glass, in motion or in a repeatable offscreen frame.

#[path = "../common/egl.rs"]
mod egl;
mod window;
use lohko_watch::{self as world, AIM as TARGET, Pose, UP};

use glam::{Mat4, Quat, Vec2, Vec3, vec3};
use glow::HasContext;
use lohko_render::{
    camera::Camera,
    draw::{Pass, Renderer},
};
use std::{error::Error, path::Path, time::Instant};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const SIZE: (i32, i32) = (1280, 720);
const HZ: u32 = 60;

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

    fn section() -> Self {
        let mut orbit = Self::from_eye(vec3(2.4, -1.55, 2.1));
        orbit.aim = vec3(0.095, 0., -0.125);
        orbit.initial_yaw = (-UP.x).atan2(UP.y);
        orbit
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
            aim: vec3(0., 0., -0.18),
        }
    }

    fn drag(&mut self, dx: f32, dy: f32) {
        self.camera.orbit(dx, dy);
        // Keep the eye above the glass and clear of the strap.
        self.camera.pitch = self.camera.pitch.max(0.32);
    }

    fn zoom(&mut self, steps: f32) {
        self.camera.distance = (self.camera.distance * 0.9_f32.powf(steps)).clamp(1.05, 9.0);
    }

    fn pan(&mut self, delta: Vec2, height: f32) {
        let (eye, up) = self.pose();
        let back = (eye - self.aim).normalize();
        let right = up.cross(back).normalize();
        let offset =
            (back.cross(right) * delta.y - right * delta.x) * self.camera.distance * 0.4 / height;
        self.aim = (self.aim + offset).clamp(vec3(-3.2, -1.8, -0.28), vec3(1.3, 1.8, 0.12));
    }

    fn pose(&self) -> (Vec3, Vec3) {
        let v = self.camera.eye();
        let up = Quat::from_rotation_z(self.camera.yaw - self.initial_yaw) * UP;
        // Level the horizon for low views, where the dial's up direction
        // would otherwise lie nearly along the line of sight.
        let level = ((0.60 - self.camera.pitch) / 0.28).clamp(0., 1.);
        (self.aim + vec3(v.x, -v.z, v.y), up.lerp(Vec3::Z, level))
    }
}

enum Watch {
    Studio(Box<world::Watch>),
    Native(Box<world::native::Native>),
}

impl Watch {
    fn fresh(&mut self) {
        match self {
            Self::Studio(w) => w.fresh(),
            Self::Native(w) => w.fresh(),
        }
    }
    fn burn(&mut self, a: Vec2, b: Vec2, time: f32, cut: f32) {
        match self {
            Self::Studio(w) => w.burn(a, b, time, cut),
            Self::Native(w) => w.burn(a, b, time, cut),
        }
    }
    fn tick(&mut self, renderer: &mut Renderer, time: f32, clock: f32, pose: Pose) {
        match self {
            Self::Studio(w) => w.tick(renderer, time, clock, pose),
            Self::Native(w) => w.tick(renderer, time, clock, pose),
        }
    }
}

struct Demo {
    eye: Vec3,
    orbit: Option<Orbit>,
    renderer: Renderer,
    watch: Watch,
    pose: Pose,
    inverse: Mat4,
    time: f32,
    open: bool,
    swap: Option<(f32, f32)>,
    ad: bool,
    slide: bool,
    start_hour: f64,
}

impl Demo {
    fn new(gl: glow::Context, native: bool) -> Result<Self> {
        let mut renderer = Renderer::new(gl)?;
        println!("{}", renderer.description());
        renderer.set_studio(true)?;

        let watch = if native {
            Watch::Native(Box::new(world::native::Native::new(&mut renderer)))
        } else {
            Watch::Studio(Box::new(world::world(&mut renderer)))
        };

        Ok(Self {
            renderer,
            watch,
            eye: automatic(0.),
            orbit: None,
            pose: Pose::default(),
            inverse: Mat4::IDENTITY,
            time: 0.,
            open: false,
            swap: None,
            ad: false,
            slide: false,
            start_hour: 10. + 9. / 60. + 37. / 3600.,
        })
    }

    fn orbit(&mut self) -> &mut Orbit {
        self.orbit.get_or_insert_with(|| Orbit::from_eye(self.eye))
    }

    fn toggle_morph(&mut self) {
        if let Watch::Native(watch) = &mut self.watch {
            watch.morph = !watch.morph;
            if watch.morph && !self.open && self.pose.cut >= world::CLOSED {
                self.gears();
                let orbit = self.orbit.as_mut().unwrap();
                orbit.aim = vec3(0., 0., -0.18);
                orbit.camera.distance = 1.15;
            }
        }
    }

    fn toggle_voxels(&mut self) {
        if let Watch::Native(watch) = &mut self.watch {
            watch.voxels = !watch.voxels;
        }
    }

    fn toggle_grid(&mut self) {
        if let Watch::Native(watch) = &mut self.watch {
            watch.grid = !watch.grid;
        }
    }

    fn reset(&mut self) {
        self.slide = false;
        self.orbit = None;
        self.open = false;
        self.swap = None;
        self.pose = Pose::default();
    }

    fn section(&mut self) {
        self.reset();
        self.orbit = Some(Orbit::section());
        self.pose.cut = -0.055;
    }

    fn gears(&mut self) {
        self.reset();
        self.open = true;
        self.pose.lift = 1.;
        let mut orbit = Orbit::section();
        orbit.aim = vec3(0.255, 0.035, -0.164);
        orbit.camera.distance = 1.42;
        self.orbit = Some(orbit);
    }

    fn lift(&mut self, open: bool) {
        self.slide = false;
        self.open = open;
        self.pose.cut = world::CLOSED;
        self.pose.tip = None;
        self.orbit();
    }

    fn swipe(&mut self, delta: Vec2) {
        if delta.length() < 42. || self.swap.is_some() {
            return;
        }
        if delta.x.abs() > delta.y.abs() {
            self.swap = Some((self.time, delta.x.signum()));
            self.pose.tip = None;
        } else if delta.y < 0. {
            self.lift(true);
        } else if self.open {
            self.watch.fresh();
            self.lift(false);
        }
    }

    fn point(&self, uv: Vec2) -> Option<Vec2> {
        let ray = self
            .inverse
            .project_point3((uv * 2. - Vec2::ONE).extend(0.));
        let eye = self.eye - world::lifted(self.pose.lift);
        let point = (eye + ray * ((-0.02 - eye.z) / ray.z)).truncate();
        (point.length() < 0.804 && point.x <= self.pose.cut && self.swap.is_none()).then_some(point)
    }

    fn frame(&mut self, size: (i32, i32), time: f32) -> Pass<'static> {
        let dt = (time - self.time).max(0.);
        self.time = time;
        let clock = 10. * 3600. + 9. * 60. + 37. + time;
        if self.slide {
            self.pose.cut = 1.12 * (time * std::f32::consts::TAU / 6.).sin();
        }
        if self.ad
            && let Watch::Native(watch) = &mut self.watch
        {
            return watch.broadcast(
                &mut self.renderer,
                size,
                time as f64,
                self.start_hour + time as f64 / 3600.,
            );
        }
        let target = if self.open { 1. } else { 0. };
        self.pose.lift += (target - self.pose.lift).clamp(-dt * 1.65, dt * 1.65);
        if let Some((start, dir)) = self.swap {
            let t = (time - start) / 0.82;
            if t >= 0.5 && self.pose.shift * dir >= 0. {
                self.watch.fresh();
                self.pose = Pose::default();
                self.open = false;
                self.orbit = None;
            }
            self.pose.shift = dir
                * 8.
                * if t < 0.5 {
                    world::ease(t * 2.)
                } else {
                    -world::ease(2. - 2. * t)
                };
            if t >= 1. {
                self.swap = None;
            }
        }
        self.watch.tick(&mut self.renderer, time, clock, self.pose);
        let (eye, up) = self
            .orbit
            .as_ref()
            .map_or_else(|| (automatic(time), UP), Orbit::pose);
        self.eye = eye;
        let aim = self.orbit.as_ref().map_or(TARGET, |v| v.aim);
        let pass = world::view(size, eye, aim, up);
        self.inverse = pass.view_projection.inverse();
        pass
    }

    fn bench(&mut self) -> Result<()> {
        self.renderer.prepare_offscreen(SIZE)?;
        for (studio, mirror) in [(false, false), (true, false), (true, true)] {
            self.renderer.set_studio(studio)?;
            self.renderer.mirror = mirror.then_some(world::MIRROR);
            let mut ms = Vec::new();
            let mut updates = Vec::new();
            for frame in -12..360 {
                let start = Instant::now();
                let pass = self.frame(SIZE, frame as f32 / HZ as f32);
                if frame >= 0 {
                    updates.push(start.elapsed().as_secs_f64() * 1000.);
                }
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
            updates.sort_by(f64::total_cmp);
            println!(
                "CPU frame preparation including mesh updates and GL submission: {:.2} ms median, {:.2} ms p95",
                updates[180], updates[341]
            );
            let missed = ms.iter().filter(|t| **t > 1000. / HZ as f64).count();
            println!(
                "studio {studio}, mirror {mirror}: {:.2} ms median, {:.2} ms p95, {missed}/360 over budget",
                ms[180], ms[341]
            );
        }
        Ok(())
    }

    fn still(&mut self, path: &Path, time: f32) -> Result<Vec<u8>> {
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

// Build each watch just once. Reset the eye before opening, since the
// lift command freezes the camera at its current position.
fn compare(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut reference: Vec<Vec<u8>> = Vec::new();
    for (name, native) in [("studio", false), ("native", true)] {
        let (gl, _context) = egl::context()?;
        let mut demo = Demo::new(gl, native)?;
        for (i, (view, mode)) in [
            ("closed", ""),
            ("open", "--open"),
            ("section", "--section"),
            ("gears", "--gears"),
        ]
        .into_iter()
        .enumerate()
        {
            demo.reset();
            demo.eye = automatic(0.);
            preset(&mut demo, mode);
            let pixels = demo.still(&dir.join(format!("{name}-{view}.png")), 1.5)?;
            if native {
                let rgb = &reference[i];
                let error: u64 = pixels
                    .iter()
                    .zip(rgb)
                    .map(|(a, b)| u64::from(a.abs_diff(*b)))
                    .sum();
                let mae = error as f64 / (pixels.len() as f64 * 255.);
                println!("{view} mean absolute RGB error {mae:.6}");
            } else {
                reference.push(pixels);
            }
        }
    }
    Ok(())
}

// Keep the clock and camera fixed while varying one attribute at a time.
fn surfaces(dir: &Path, mode: &str) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let (gl, _context) = egl::context()?;
    let mut demo = Demo::new(gl, true)?;
    preset(&mut demo, mode);
    for name in ["gold-smooth", "gold-flat", "steel-flat", "steel-smooth"] {
        demo.still(&dir.join(format!("{name}.png")), 1.5)?;
        let Watch::Native(watch) = &mut demo.watch else {
            unreachable!()
        };
        match name {
            "gold-smooth" | "steel-flat" => watch.toggle_normals(&mut demo.renderer),
            "gold-flat" => watch.toggle_finish(&mut demo.renderer),
            _ => {}
        }
    }
    Ok(())
}

const HELP: &str = "watch [--native] [--side | --open | --section | --slide | --gears | --morph] [--voxels] [--grid] | watch --ad [--fps 1..1000|max] [--frames N] | --still FILE.png [SECONDS] | --bench | --sequence DIR N
watch --compare DIR saves matched studio and native frames and reports RGB error.
watch --native [--side | --open | --section | --gears] --surfaces DIR saves both finishes and shading modes.
watch --native --export DIR writes the octree pack and rig without a display.
Left drag orbits, middle drag pans, scroll zooms. Right drag left to slice, right to restore.
Shift + left swipe up detaches the face, down fits a fresh one, sideways replaces the watch.
T toggles the torch. Draw on the dial with left drag. E opens/closes, X inspects a section, G zooms into the gears.
H changes the center spokes on a fixed voxel grid. B toggles solid voxel cubes. V toggles the surface grid or cube wireframe. N toggles flat and smooth shading across the watch, F swaps gold and steel.
R reassembles and resumes the camera. M mirror, S studio, Escape exits.";

fn preset(demo: &mut Demo, mode: &str) {
    match mode {
        "--side" => demo.orbit = Some(Orbit::side()),
        "--section" => demo.section(),
        "--slide" => {
            demo.section();
            demo.slide = true;
        }
        "--gears" => demo.gears(),
        "--morph" => demo.toggle_morph(),
        "--open" => {
            demo.lift(true);
            demo.pose.lift = 1.;
        }
        "--ad" => demo.ad = true,
        _ => {}
    }
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    // --native remains accepted for existing scripts. Only the comparison
    // command constructs the separate parametric reference watch.
    let args = args.strip_prefix(&["--native"]).unwrap_or(&args);
    let (mode, args) = match args {
        [
            mode @ ("--side" | "--section" | "--open" | "--gears" | "--slide" | "--morph" | "--ad"),
            rest @ ..,
        ] => (*mode, rest),
        _ => ("", args),
    };
    let voxels = args.first() == Some(&"--voxels");
    let args = &args[usize::from(voxels)..];
    let grid = args.first() == Some(&"--grid");
    let args = &args[usize::from(grid)..];
    match args {
        ["--compare", dir] if mode.is_empty() && !voxels && !grid => compare(Path::new(dir)),
        ["--surfaces", dir] if !voxels && !grid && mode != "--ad" => surfaces(Path::new(dir), mode),
        ["--export", dir] if !voxels && !grid && mode.is_empty() => {
            Ok(world::native::export(Path::new(dir))?)
        }
        ["--help"] => {
            println!("{HELP}");
            Ok(())
        }
        ["--bench"] | ["--still", _] | ["--still", _, _] | ["--sequence", _, _] => {
            let (gl, _context) = egl::context()?;
            let mut demo = Demo::new(gl, true)?;
            preset(&mut demo, mode);
            if voxels {
                demo.toggle_voxels();
            }
            if grid {
                demo.toggle_grid();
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
                _ => demo
                    .still(
                        Path::new(args[1]),
                        args.get(2).map_or(Ok(0.), |t| t.parse())?,
                    )
                    .map(drop),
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
            window::run(rate, frames, mode.to_owned(), voxels, grid)
        }
    }
}

#[test]
#[ignore = "requires an EGL device"]
fn toggling_the_mirror_changes_the_glass_and_restores_the_original_frame() -> Result<()> {
    let (gl, _context) = egl::context()?;
    let mut demo = Demo::new(gl, false)?;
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
            assert!(at.z > 0.15 && (1.049..=9.001).contains(&at.distance(TARGET)));
            assert!(Mat4::look_at_rh(at, TARGET, up.normalize()).is_finite());
        }
    }
}

#[test]
#[ignore = "requires an EGL device"]
fn slicing_opening_and_resurfacing_are_reversible() -> Result<()> {
    exercise_watch(false)
}

#[test]
#[ignore = "requires an EGL device"]
fn carving_changes_the_native_dial_and_restores_its_root() -> Result<()> {
    exercise_watch(true)
}

#[cfg(test)]
fn exercise_watch(native: bool) -> Result<()> {
    let (gl, _context) = egl::context()?;
    let mut demo = Demo::new(gl, native)?;
    let dial = |d: &Demo| match &d.watch {
        Watch::Native(w) => Some(w.model().1.limbs().last().unwrap().link),
        _ => None,
    };
    let original_root = dial(&demo);
    // Keep the grid on across both replacements of the dial buffer.
    if native {
        demo.toggle_grid();
    }
    if let Watch::Native(watch) = &mut demo.watch {
        watch.toggle_normals(&mut demo.renderer);
    }
    let size = (480, 270);
    demo.renderer.prepare_offscreen(size)?;
    let picture = |d: &mut Demo| {
        let pass = d.frame(size, 0.);
        d.renderer.draw_offscreen(&pass, size).0
    };
    let original = picture(&mut demo);
    demo.pose.cut = 0.;
    let cut = picture(&mut demo);
    if native {
        let half = dial(&demo);
        assert_ne!(half, original_root);
        demo.pose.cut = world::OPEN;
        let _ = picture(&mut demo);
        assert_eq!(dial(&demo), Some(lohko::Link::EMPTY));
        demo.pose.cut = 0.;
        assert!(cut == picture(&mut demo));
        assert_eq!(half, dial(&demo));
    }
    demo.pose.cut = world::CLOSED;
    demo.pose.lift = 1.;
    let open = picture(&mut demo);
    assert_eq!(original_root, dial(&demo));
    assert!(cut != open && open != original && cut != original);
    demo.pose.lift = 0.;
    let wire = if native {
        demo.toggle_voxels();
        let wires = picture(&mut demo);
        assert!(wires != original);
        demo.toggle_grid();
        let solid = picture(&mut demo);
        assert!(solid != wires);
        demo.toggle_grid();
        assert!(picture(&mut demo) == wires);
        Some(wires)
    } else {
        None
    };
    demo.watch.burn(
        Vec2::new(-0.4, -0.3),
        Vec2::new(0.4, -0.3),
        0.,
        world::CLOSED,
    );
    let start = Instant::now();
    let carved = picture(&mut demo);
    assert!(wire.as_ref().unwrap_or(&original) != &carved);
    println!("carving frame including readback {:?}", start.elapsed());
    if native {
        assert_ne!(original_root, dial(&demo));
    }
    if native {
        let damage = dial(&demo);
        demo.pose.cut = -0.25;
        assert!(carved != picture(&mut demo));
        demo.pose.cut = world::CLOSED;
        assert!(carved == picture(&mut demo));
        assert_eq!(damage, dial(&demo));
    }
    demo.watch.fresh();
    if let Some(wires) = wire {
        assert!(wires == picture(&mut demo));
        demo.toggle_voxels();
    }
    assert!(original == picture(&mut demo));
    assert_eq!(original_root, dial(&demo));
    if let Watch::Native(watch) = &mut demo.watch {
        assert!(watch.flat_shading());
        watch.toggle_normals(&mut demo.renderer);
        assert!(original != picture(&mut demo));
    }
    Ok(())
}

#[test]
#[ignore = "requires an EGL device"]
fn native_finishes_and_normals_change_independently() -> Result<()> {
    let (gl, _context) = egl::context()?;
    let mut demo = Demo::new(gl, true)?;
    let size = (480, 270);
    demo.renderer.prepare_offscreen(size)?;
    let picture = |demo: &mut Demo| {
        let pass = demo.frame(size, 1.5);
        demo.renderer.draw_offscreen(&pass, size).0
    };
    let normals = |demo: &mut Demo| {
        let Watch::Native(watch) = &mut demo.watch else {
            unreachable!()
        };
        watch.toggle_normals(&mut demo.renderer);
    };
    let finish = |demo: &mut Demo| {
        let Watch::Native(watch) = &mut demo.watch else {
            unreachable!()
        };
        watch.toggle_finish(&mut demo.renderer);
    };
    demo.section();
    for studio in [false, true] {
        demo.renderer.set_studio(studio)?;
        let plain = picture(&mut demo);
        demo.toggle_grid();
        let grid = picture(&mut demo);
        let changed = grid
            .chunks_exact(4)
            .zip(plain.chunks_exact(4))
            .filter(|(a, b)| a[0].abs_diff(b[0]) > 10)
            .count();
        assert!(changed > 10000, "only {changed} pixels showed the grid");
        demo.toggle_grid();
        assert!(plain == picture(&mut demo));
    }
    let surface = picture(&mut demo);
    finish(&mut demo);
    demo.toggle_voxels();
    let steel_cubes = picture(&mut demo);
    finish(&mut demo);
    let gold_cubes = picture(&mut demo);
    assert!(steel_cubes != gold_cubes && surface != gold_cubes);
    normals(&mut demo);
    assert!(gold_cubes == picture(&mut demo));
    normals(&mut demo);
    demo.toggle_voxels();
    assert!(surface == picture(&mut demo));
    // The closed side view exposes the large case and bezel without
    // any movement. A crown-only toggle used to pass the section test.
    demo.reset();
    demo.orbit = Some(Orbit::side());
    let side = picture(&mut demo);
    normals(&mut demo);
    let faceted = picture(&mut demo);
    let changed = side
        .chunks_exact(4)
        .zip(faceted.chunks_exact(4))
        .filter(|(a, b)| a[0].abs_diff(b[0]) > 10)
        .count();
    assert!(changed > 2000, "only {changed} side pixels changed");
    normals(&mut demo);
    assert!(side == picture(&mut demo));
    // Fill the view with the movement so case reflections cannot mask
    // a broken normal toggle on the interior metal.
    demo.gears();
    let gears = picture(&mut demo);
    demo.toggle_morph();
    let flexed = picture(&mut demo);
    let links = |demo: &Demo| match &demo.watch {
        Watch::Native(w) => w
            .model()
            .1
            .limbs()
            .iter()
            .map(|l| l.link)
            .collect::<Vec<_>>(),
        _ => unreachable!(),
    };
    let a = links(&demo);
    let pass = demo.frame(size, 0.);
    let straight = demo.renderer.draw_offscreen(&pass, size).0;
    let b = links(&demo);
    assert_eq!(a.len(), 22);
    assert_eq!(&a[..21], &b[..21]);
    assert_ne!(a[21], b[21]);
    assert!(straight != flexed);
    assert!(picture(&mut demo) == flexed);
    demo.toggle_morph();
    assert!(gears == picture(&mut demo));
    normals(&mut demo);
    let faceted = picture(&mut demo);
    let changed = gears
        .chunks_exact(4)
        .zip(faceted.chunks_exact(4))
        .filter(|(a, b)| a[0].abs_diff(b[0]) > 10)
        .count();
    assert!(changed > 2000, "only {changed} movement pixels changed");
    normals(&mut demo);
    assert!(gears == picture(&mut demo));
    demo.section();
    let original = picture(&mut demo);
    finish(&mut demo);
    let silver = picture(&mut demo);
    assert!(original != silver);
    normals(&mut demo);
    let flat_silver = picture(&mut demo);
    assert!(silver != flat_silver);
    finish(&mut demo);
    let flat = picture(&mut demo);
    assert!(flat != original && flat != flat_silver);
    normals(&mut demo);
    assert!(original == picture(&mut demo));
    normals(&mut demo);
    finish(&mut demo);
    assert!(flat_silver == picture(&mut demo));
    Ok(())
}
