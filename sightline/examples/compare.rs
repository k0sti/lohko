//! `cargo run --release -p lohko-sightline --example compare PART RAYS`: this against the first version, Codex's
//! `viewtree`, whose files are in `first`. Same scene, same cameras, same number of rays.

#[allow(dead_code)]
mod first;

use glam::{IVec3, Vec3};
use lohko_sightline::View;
use std::time::Instant;

const SIZE: (u32, u32) = (1280, 720);

fn camera(eye: Vec3, turn: f32, tilt: f32) -> [f32; 12] {
    let ((s, c), (t, u)) = (turn.sin_cos(), tilt.sin_cos());
    let (v, h) = (0.535, 0.535 * 16. / 9.);
    [eye.x, eye.y, eye.z, s * u, t, -c * u, c * h, 0., s * h, -s * t * v, u * v, c * t * v]
}

/// What both can do.
trait Way {
    fn trace(&mut self, camera: &[f32], rays: u32);
    fn missing(&self, camera: &[f32]) -> f32;
    fn quads(&self) -> usize;
    fn sent(&mut self) -> usize;
    fn dig(&mut self, camera: &[f32]);
}

struct First(first::View, f32);
impl Way for First {
    fn trace(&mut self, camera: &[f32], rays: u32) {
        self.0.trace(camera, rays, self.1, 180);
    }
    fn missing(&self, camera: &[f32]) -> f32 {
        self.0.missing(camera, SIZE.0, SIZE.1, 4)
    }
    fn quads(&self) -> usize {
        self.0.quads()
    }
    fn sent(&mut self) -> usize {
        if !self.0.dirty() {
            return 0;
        }
        self.0.instances();
        self.0.quads() * 8
    }
    fn dig(&mut self, camera: &[f32]) {
        self.0.dig(camera);
    }
}

impl Way for View {
    fn trace(&mut self, camera: &[f32], rays: u32) {
        View::trace(self, camera, SIZE.0, SIZE.1, rays);
    }
    fn missing(&self, camera: &[f32]) -> f32 {
        self.missing_of(camera, SIZE.0, SIZE.1, 4)
    }
    fn quads(&self) -> usize {
        View::quads(self)
    }
    fn sent(&mut self) -> usize {
        let pages = |list: Vec<u32>| list.chunks(2).map(|c| c[1] as usize).sum::<usize>();
        pages(self.quads_changed()) * 1024 + pages(self.cells_changed()) * 4096 + pages(self.index_changed()) * 2048
    }
    fn dig(&mut self, camera: &[f32]) {
        self.edit(camera, 0, 0);
    }
}

/// Mean and worst share missing, of every fifth frame if there are many, time, rectangles, and bytes sent.
fn run(way: &mut dyn Way, rays: u32, cameras: impl ExactSizeIterator<Item = [f32; 12]>) -> String {
    let frames = cameras.len();
    let (mut n, mut worst, mut sum, mut times, mut sent) = (0, 0f32, 0., vec![], 0);
    for (i, camera) in cameras.enumerate() {
        let start = Instant::now();
        way.trace(&camera, rays);
        times.push(start.elapsed().as_secs_f64() * 1e3);
        sent += way.sent();
        if frames < 20 || i % 5 == 4 {
            let missing = way.missing(&camera);
            (worst, sum, n) = (worst.max(missing), sum + missing, n + 1);
        }
    }
    times.sort_by(f64::total_cmp);
    format!("missing {:7.4}% mean {:7.4}% worst | {:5.2} ms median {:5.2} worst | {:6} quads | {:5.0} KB a frame",
        sum / n as f32 * 100., worst * 100., times[frames / 2], times[frames - 1], way.quads(),
        sent as f64 / frames as f64 / 1024.)
}

fn scenes(way: &mut dyn Way, rays: u32) {
    let gorge = Vec3::new(126.5, 33.5, 207.5);
    let still = camera(gorge, 0.008, -0.095);
    println!("  first frame   {}", run(way, rays, (0..1).map(|_| still)));
    println!("  frames 2-10   {}", run(way, rays, (0..9).map(|_| still)));
    println!("  frames 11-60  {}", run(way, rays, (0..50).map(|_| still)));
    run(way, rays, (0..200).map(|_| still));
    println!("  still, 200    {}", run(way, rays, (0..200).map(|_| still)));
    let fly = |i: i32| {
        let f = i as f32 / 300.;
        camera(gorge + Vec3::new(-10. * f, -6. * f, -95. * f), 0.5 * (f * 9.).sin(), -0.05)
    };
    println!("  fly, 300      {}", run(way, rays, (0..300).map(fly)));
    let end = gorge + Vec3::new(-10., -6., -95.);
    println!("  full turn, 90 {}", run(way, rays, (0..90).map(|i| camera(end, 0.206 + i as f32 * 0.0698, 0.))));
    run(way, rays, (0..300).map(|_| camera(end, 3.3, 0.)));
    let back = camera(end, 0.2, 0.);
    println!("  look back, 10 {}", run(way, rays, (0..10).map(|_| back)));
    run(way, rays, (0..100).map(|_| back));
    way.dig(&back);
    println!("  just dug      missing {:7.4}%", way.missing(&back) * 100.);
}

fn sightline(width: i32, pixels: f32, spread: bool, ahead: bool) -> View {
    let mut view = View::new(lohko_sightline::scene::gorge(width));
    view.configure(pixels, 0., 60, 32000, 4, spread, ahead);
    view
}

/// Parts are independent: `first`, `wide`, `new`, `plain`, `large` or `same`. A second argument is the
/// number of rays in a frame.
fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    let rays = arguments.get(2).map_or(4096, |r| r.parse().unwrap());
    let part = arguments.get(1).map_or("new", |p| p.as_str());
    let first = |patch, focus| {
        let mut view = first::View::gorge();
        view.configure(patch, 4);
        First(view, focus)
    };
    match part {
        "same" => {
            let (new, old) = (lohko_sightline::scene::gorge(256), first::View::gorge());
            for i in 0..256 * 128 * 256 {
                let p = IVec3::new(i % 256, i / 256 % 128, i / 256 / 128);
                assert_eq!(new.get(0, p), old.material(p), "{p}");
            }
            println!("the same cells in both");
        }
        "large" => {
            for width in [256, 512, 1024] {
                let start = Instant::now();
                let mut view = sightline(width, 1., true, true);
                println!("land {width} wide, made in {:.1?}, {rays} rays", start.elapsed());
                let m = (width - 256) as f32 / 2.;
                let high = camera(Vec3::new(139.5 + m, 105., 185.5 + m), -0.28, -0.2);
                for pixels in [1., 2., 4.] {
                    view.clear();
                    view.configure(pixels, 0., 60, 32000, 4, true, true);
                    let start = run(&mut view, rays, (0..60).map(|_| high));
                    println!("  {pixels} px, 1-60  {start}\n  {pixels} px, then  {}, {} bricks",
                        run(&mut view, rays, (0..60).map(|_| high)), view.bricks());
                }
            }
        }
        _ => {
            println!("{part}, {rays} rays");
            match part {
                "first" => scenes(&mut first(2, 0.4), rays),
                "wide" => scenes(&mut first(3, 0.), rays),
                "plain" => scenes(&mut sightline(256, 1., false, false), rays),
                "new" => scenes(&mut sightline(256, 1., true, true), rays),
                _ => panic!("no part {part}"),
            }
        }
    }
}
