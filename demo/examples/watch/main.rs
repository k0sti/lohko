//! A watch on smoked glass, in motion or in a repeatable offscreen frame.

#[path = "../common/egl.rs"]
mod egl;
mod window;
mod world;

use glam::{Mat4, Vec3, vec3};
use glow::HasContext;
use lohko_render::draw::{Chunks, Pass, Renderer};
use std::{error::Error, path::Path, time::Instant};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const SIZE: (i32, i32) = (1280, 720);
const HZ: u32 = 60;

struct Demo {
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
        Ok(Self { renderer, watch })
    }

    fn frame(&mut self, size: (i32, i32), time: f32) -> Pass<'static> {
        self.watch.tick(&mut self.renderer, time);
        let phase = time * 0.42;
        let eye = vec3(
            2.4 + 1.48 * phase.sin(),
            -3.5 - 0.45 * phase.sin(),
            4.7 - 0.9 * phase.sin(),
        );
        let target = vec3(0.06, 0., -0.09);
        let look = Mat4::look_to_rh(
            Vec3::ZERO,
            (target - eye).normalize(),
            vec3(-0.62, 1., 0.).normalize(),
        );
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

const HELP: &str = "watch [--fps 1..1000|max] [--frames N] | --still FILE.png [SECONDS] | --bench | --sequence DIR N
M toggles the mirror, S toggles studio lighting, Escape exits.";

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["--help"] => {
            println!("{HELP}");
            Ok(())
        }
        ["--bench"] | ["--still", _] | ["--still", _, _] | ["--sequence", _, _] => {
            let (gl, _context) = egl::context()?;
            let mut demo = Demo::new(gl)?;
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
