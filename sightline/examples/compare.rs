//! `cargo run --release -p lohko-sightline --example compare PART RAYS`: this against the first version, Codex's
//! `viewtree`, whose files are in `first`. Same scene, same cameras, same number of rays.

#[allow(dead_code)]
mod first;

use glam::{DVec3, IVec3, Vec3};
use lohko_sightline::{View, land::Land, source::Source};
use std::time::Instant;

const SIZE: (u32, u32) = (1280, 720);

fn camera(eye: Vec3, turn: f32, tilt: f32) -> [f64; 12] {
    camera_at(eye.as_dvec3(), turn.into(), tilt.into())
}

fn camera_at(eye: DVec3, turn: f64, tilt: f64) -> [f64; 12] {
    let ((s, c), (t, u)) = (turn.sin_cos(), tilt.sin_cos());
    let (v, h) = (0.535, 0.535 * 16. / 9.);
    [eye.x, eye.y, eye.z, s * u, t, -c * u, c * h, 0., s * h, -s * t * v, u * v, c * t * v]
}

/// What both can do.
trait Way {
    fn trace(&mut self, camera: &[f64], rays: u32);
    fn missing(&self, camera: &[f64]) -> f32;
    fn quads(&self) -> usize;
    fn sent(&mut self) -> usize;
    fn dig(&mut self, camera: &[f64]);
}

fn less(camera: &[f64]) -> [f32; 12] {
    std::array::from_fn(|i| camera[i] as f32)
}

struct First(first::View, f32);
impl Way for First {
    fn trace(&mut self, camera: &[f64], rays: u32) {
        self.0.trace(&less(camera), rays, self.1, 180);
    }
    fn missing(&self, camera: &[f64]) -> f32 {
        self.0.missing(&less(camera), SIZE.0, SIZE.1, 4)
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
    fn dig(&mut self, camera: &[f64]) {
        self.0.dig(&less(camera));
    }
}

impl Way for View {
    fn trace(&mut self, camera: &[f64], rays: u32) {
        View::trace(self, camera, SIZE.0, SIZE.1, rays);
        self.make_wanted(usize::MAX);
    }
    fn missing(&self, camera: &[f64]) -> f32 {
        self.check(camera, SIZE.0, SIZE.1, 4)[0]
    }
    fn quads(&self) -> usize {
        View::quads(self)
    }
    fn sent(&mut self) -> usize {
        let pages = |list: Vec<u32>| list.chunks(2).map(|c| c[1] as usize).sum::<usize>();
        pages(self.quads_changed()) * 1024 + pages(self.cells_changed()) * 8192 + pages(self.places_changed()) * 2048
    }
    fn dig(&mut self, camera: &[f64]) {
        self.edit(camera, 0, 0);
    }
}

/// Mean and worst share missing, of every fifth frame if there are many, time, rectangles, and bytes sent.
fn run(way: &mut dyn Way, rays: u32, cameras: impl ExactSizeIterator<Item = [f64; 12]>) -> String {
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

fn sightline(holes: f32, spread: bool) -> View {
    let mut view = View::gorge();
    view.configure(1., 0., holes, 60, 16000, spread, true, 256);
    // `viewtree` has its land from the start, so this should too.
    for x in -1..5 {
        for z in -1..5 {
            let tile = view.world().source.tile((0, x, z));
            view.give(tile);
        }
    }
    for i in 0..36 {
        let tile = view.world().source.tile((3, i % 6 - 2, i / 6 - 2));
        view.give(tile);
    }
    view
}

/// How long tiles take to make.
fn tiles() {
    let land = Land { seed: 1 };
    for level in 0..4 {
        let (start, mut bytes) = (Instant::now(), 0);
        for i in 0..100 {
            bytes += land.tile((level, i % 10 - 5, i / 10)).size();
        }
        println!("level {level}, {:4} wide: {:.2} ms, {} KB each", 64 << level, start.elapsed().as_secs_f64() * 10., bytes / 102400);
    }
}

/// Fly over endless land, with so many workers that make tiles while frames go on at 60 in a second.
fn endless(speed: f64, workers: usize, holes: f32, pixels: f32, keep: u32) {
    let mut view = View::new(Source::Land(Land { seed: 1 }), 2048);
    view.configure(pixels, 0., holes, 60, keep, true, true, 256);
    let land = Land { seed: 1 };
    // Seconds of work that the workers still have.
    let (mut busy, mut waiting) = (vec![0f64; workers], Vec::new());
    let (mut x, mut z, mut y) = (0.5f64, 0.5, 60f64);
    let (mut missing, mut coarse, mut times, mut made, mut worst) = (0., 0., vec![], 0, 0f32);
    let (frames, start) = (900, 300);
    for frame in 0..frames + start {
        if frame > start {
            z -= speed / 60.;
            x += speed / 60. * (frame as f64 / 200.).sin() * 0.5;
        }
        let high = (0..6).map(|i| view.high(x, z - i as f64 * 10.)).max().unwrap() as f64 + 14.;
        y += (high - y) * 0.05;
        let camera = camera_at(DVec3::new(x, y, z), (frame as f64 / 200.).sin() * 0.4, -0.12);
        let begun = Instant::now();
        waiting.retain(|(at, tile): &(usize, Vec<u8>)| {
            let done = *at <= frame;
            if done {
                view.deliver(tile);
            }
            !done
        });
        view.trace(&camera, SIZE.0, SIZE.1, 8192);
        let now = frame as f64 / 60.;
        let free = busy.iter().filter(|b| **b <= now).count();
        for key in view.take_wanted(free + waiting.len()).into_iter() {
            let Some(worker) = busy.iter_mut().find(|b| **b <= now) else { break };
            if waiting.iter().any(|(_, t)| t[..12] == [key.0 as i32, key.1, key.2].map(i32::to_le_bytes).concat()) {
                continue;
            }
            let t = Instant::now();
            let tile = land.tile(key).bytes();
            // A browser takes about twice as long.
            *worker = now + t.elapsed().as_secs_f64() * 2.;
            waiting.push(((*worker * 60.).ceil() as usize + 1, tile));
            made += 1;
            // Not part of this frame.
            times.push(-t.elapsed().as_secs_f64() * 1e3);
        }
        let apart: f64 = times.iter().filter(|t| **t < 0.).sum();
        times.retain(|t| *t >= 0.);
        times.push((begun.elapsed().as_secs_f64() * 1e3 + apart).max(0.));
        if frame > start && frame % 20 == 0 {
            let [m, c] = view.check(&camera, SIZE.0, SIZE.1, 8);
            (missing, coarse, worst) = (missing + m, coarse + c, worst.max(m));
        } else if frame == start {
            println!("  from nothing, after 5 s: {:?}, {made} tiles", view.check(&camera, SIZE.0, SIZE.1, 8));
            made = 0;
            times.clear();
        }
    }
    times.sort_by(f64::total_cmp);
    let n = (frames / 20) as f32;
    println!("  {speed:3} m/s, {workers} workers, holes {holes}: missing {:.4}% mean {:.3}% worst, too coarse {:.2}% | {:.1} ms median {:.1} 99% {:.1} worst | {:.1} tiles a second, {} kept, {} MB, {} bricks, {} quads",
        missing / n * 100., worst * 100., coarse / n * 100., times[times.len() / 2], times[times.len() * 99 / 100], times[times.len() - 1],
        made as f64 / 15., view.tiles(), view.land_bytes() >> 20, view.bricks(), View::quads(&view));
}

/// Parts are independent: `first`, `wide`, `new`, `random`, `plain`, `tiles`, `endless` or `same`. A second
/// argument is the number of rays in a frame, or how fast to fly, and a third the share of rays at holes.
fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    let number = |i: usize, default: f64| arguments.get(i).map_or(default, |r| r.parse().unwrap());
    let rays = number(2, 4096.) as u32;
    let part = arguments.get(1).map_or("new", |p| p.as_str());
    let first = |patch, focus| {
        let mut view = first::View::gorge();
        view.configure(patch, 4);
        First(view, focus)
    };
    println!("{}", arguments[1..].join(" "));
    match part {
        "same" => {
            let (new, old) = (lohko_sightline::scene::gorge(), first::View::gorge());
            for i in 0..256 * 128 * 256 {
                let p = IVec3::new(i % 256, i / 256 % 128, i / 256 / 128);
                assert_eq!(new.get(p), old.material(p), "{p}");
            }
            println!("the same cells in both");
        }
        "tiles" => tiles(),
        "endless" => endless(number(2, 30.), 4, number(3, 0.3) as f32, number(4, 2.) as f32, number(5, 8000.) as u32),
        "first" => scenes(&mut first(2, 0.4), rays),
        "wide" => scenes(&mut first(3, 0.), rays),
        "random" => scenes(&mut sightline(0., true), rays),
        "plain" => scenes(&mut sightline(0., false), rays),
        "new" => scenes(&mut sightline(number(3, 0.3) as f32, true), rays),
        _ => panic!("no part {part}"),
    }
}
