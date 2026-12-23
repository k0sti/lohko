//! One benchmark list for both runtimes. Every case also returns a checksum of
//! its result, which must agree between native and wasm.

use std::hint::black_box;

use atom::Address;
use atom_physics::{Ground, Physics};
use glam::{DVec3, Vec3};

use crate::{
    app::{App, Settings},
    camera::Camera,
    contour,
    landscape::Terrain,
    mesh::{Mesh, View},
    now_ms,
    params::Params,
    plants::models::Forms,
    scene::{PALETTE, Scene},
    solid::{Huge, Trunks, nth},
    terrain::{Column, SEA_METRES},
    world::{Key, Sink, World},
};

const SAMPLES: usize = 9;
const SAMPLE_MS: f64 = 25.0;
pub const FRAME_SIZE: (i32, i32) = (1280, 720);

#[derive(Clone, Debug)]
pub struct Measurement {
    pub name: &'static str,
    /// Median milliseconds for one run of the case.
    pub ms: f64,
    pub min_ms: f64,
    /// What `items` counts, and how many one run handles.
    pub unit: &'static str,
    pub items: usize,
    /// None for GPU cases, whose camera depends on platform trigonometry.
    pub checksum: Option<u64>,
}

impl Measurement {
    pub fn json(&self) -> String {
        let checksum = self
            .checksum
            .map_or("null".into(), |c| format!("\"{c:016x}\""));
        format!(
            r#"{{"name":"{}","ms":{:.6},"min_ms":{:.6},"unit":"{}","items":{},"checksum":{checksum}}}"#,
            self.name, self.ms, self.min_ms, self.unit, self.items
        )
    }
}

/// Median and minimum time of `run`, repeated enough for coarse browser clocks.
fn time(mut run: impl FnMut()) -> (f64, f64) {
    let mut sample = |repeats: usize| {
        let start = now_ms();
        (0..repeats).for_each(|_| run());
        now_ms() - start
    };
    let mut repeats = 1;
    loop {
        let elapsed = sample(repeats);
        if elapsed >= SAMPLE_MS {
            break;
        }
        repeats =
            (repeats as f64 * (SAMPLE_MS / elapsed.max(0.1)).clamp(1.5, 10.0)).ceil() as usize;
    }
    let mut times: Vec<f64> = (0..SAMPLES)
        .map(|_| sample(repeats) / repeats as f64)
        .collect();
    times.sort_by(f64::total_cmp);
    (times[SAMPLES / 2], times[0])
}

fn measure(
    name: &'static str,
    unit: &'static str,
    items: usize,
    checksum: u64,
    run: impl FnMut(),
) -> Measurement {
    let (ms, min_ms) = time(run);
    Measurement {
        name,
        ms,
        min_ms,
        unit,
        items,
        checksum: Some(checksum),
    }
}

fn view(detail: f32) -> View<'static> {
    View {
        palette: &PALETTE,
        eye: Vec3::new(1.25, 0.875, 1.25),
        max_lod: 7,
        detail,
        tint_lod: false,
        outlines: false,
        smooth: 1.0,
    }
}

/// Pseudorandom grid coordinates at `lod`.
fn coordinates(count: usize, lod: u8) -> Vec<[u64; 3]> {
    let mut state = 0x2545_F491_4F6C_DD1Du64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state >> (64 - lod)
    };
    (0..count).map(|_| [next(), next(), next()]).collect()
}

fn build(name: &'static str, scene: Scene, depth: u8) -> Measurement {
    let nodes = scene.build(depth).0.len();
    measure(name, "nodes", nodes, nodes as u64, || {
        black_box(scene.build(depth));
    })
}

fn mesh(name: &'static str, scene: Scene, detail: f32) -> Measurement {
    let (tree, root) = scene.build(7);
    let view = view(detail);
    let mesh = contour::build(&tree, root, &view);
    measure(name, "triangles", mesh.triangles(), mesh.checksum(), || {
        black_box(contour::build(&tree, black_box(root), &view));
    })
}

const LOOKUPS: usize = 100_000;

fn address() -> Measurement {
    let grid = coordinates(LOOKUPS, 7);
    let checksum = grid
        .iter()
        .filter(|&&c| Address::from_grid(c, 7).is_some())
        .count();
    measure(
        "address from grid",
        "addresses",
        LOOKUPS,
        checksum as u64,
        || {
            for &c in &grid {
                black_box(Address::from_grid(black_box(c), 7));
            }
        },
    )
}

fn sample() -> Measurement {
    let (tree, root) = Scene::Terrain.build(7);
    let addresses: Vec<_> = coordinates(LOOKUPS, 7)
        .into_iter()
        .map(|c| Address::from_grid(c, 7).unwrap())
        .collect();
    let sum = || {
        addresses.iter().fold(0u64, |sum, a| {
            sum + tree.material(tree.get(root, black_box(a))).unwrap_or(0) as u64
        })
    };
    measure("sample terrain", "lookups", LOOKUPS, sum(), || {
        black_box(sum());
    })
}

/// Combines chunk checksums; the order they load in does not matter.
#[derive(Default)]
struct Collect {
    triangles: usize,
    checksum: u64,
}

impl Sink for Collect {
    fn insert(&mut self, _: Key, mesh: &Mesh) {
        self.triangles += mesh.triangles();
        self.checksum = self.checksum.wrapping_add(mesh.checksum());
    }
    fn remove(&mut self, _: Key) {}
}

/// Discards meshes, so that only making them is timed.
struct Discard;

impl Sink for Discard {
    fn insert(&mut self, _: Key, mesh: &Mesh) {
        black_box(mesh);
    }
    fn remove(&mut self, _: Key) {}
}

fn huge_column() -> Measurement {
    let terrain = Terrain::new(&Params::wide());
    let run = || Column::new(&terrain, 19, 262_500, 262_500);
    let (lo, hi) = run().range();
    measure(
        "huge: heights of a column",
        "samples",
        33 * 33,
        ((lo as u64) << 32) | hi as u64,
        || {
            black_box(run());
        },
    )
}

fn huge_load() -> Measurement {
    let eye = DVec3::new(2_100_000.0, SEA_METRES + 2000.0, 2_100_000.0);
    let mut collect = Collect::default();
    let mut world = World::new(&Params::wide());
    world.update(eye, 96.0, f64::INFINITY, &mut collect);
    measure(
        "huge: load a whole view",
        "chunks",
        world.stream.stats.chunks,
        collect.checksum,
        || {
            World::new(&Params::wide()).update(eye, 96.0, f64::INFINITY, &mut Discard);
        },
    )
}

/// How many things fall in a heap.
const HEAP: usize = 60;

fn physics_heap() -> Measurement {
    let (x, z) = (2_193_000.0, 2_152_000.0);
    let mut land = World::new(&Params::default()).land;
    let mut plants = Trunks::new(&Forms::default());
    let top = DVec3::new(x, land.terrain.floor(x, 1e7, z).max(SEA_METRES), z);
    let mut ground = Huge {
        land: &mut land,
        plants: &mut plants,
        grown: true,
    };
    let mut fall = || {
        let mut physics = Physics::new(top);
        for i in 0..HEAP {
            let by = |k: usize| ((i * k % 11) as f64 - 5.0) * 0.16;
            let place = top + DVec3::new(by(3), 1.0 + i as f64 * 0.45, by(7));
            physics.throw(nth(i), place, Vec3::ZERO);
        }
        for _ in 0..120 {
            physics.step(&mut ground, Vec3::ZERO);
        }
        physics.hash()
    };
    let hash = fall();
    let name = "physics: a heap, 120 steps";
    measure(name, "thing steps", 120 * HEAP, hash, || {
        black_box(fall());
    })
}

/// What a step may have to wait for when something comes to new ground.
fn physics_ground() -> Measurement {
    let (x, z) = (2_193_000.0, 2_152_000.0);
    let mut land = World::new(&Params::default()).land;
    let mut plants = Trunks::new(&Forms::default());
    let y = land.terrain.floor(x, 1e7, z).max(SEA_METRES);
    let mut at = 0;
    let mut load = |steps: i32| {
        let mut ground = Huge {
            land: &mut land,
            plants: &mut plants,
            grown: true,
        };
        let first = (DVec3::new(x, y, z) / ground.size()).floor().as_ivec3();
        let mut triangles = 0;
        for _ in 0..steps {
            // Never the same, as columns are kept.
            at += 1;
            let solid = ground.load([first.x + at % 64, first.y, first.z + at / 64]);
            triangles += solid.map_or(0, |s| s.triangles.len());
        }
        triangles
    };
    let count = load(16);
    measure(
        "physics: ground of 16 chunks",
        "chunks",
        16,
        count as u64,
        || {
            black_box(load(16));
        },
    )
}

/// Pure CPU cases.
pub const CPU: &[fn() -> Measurement] = &[
    address,
    sample,
    || build("build terrain, LOD 7", Scene::Terrain, 7),
    || build("build world, LOD 7", Scene::World, 7),
    || build("build sierpinski, LOD 7", Scene::Sierpinski, 7),
    || mesh("mesh terrain, uniform", Scene::Terrain, 0.0),
    || mesh("mesh terrain, distance LOD", Scene::Terrain, 64.0),
    || mesh("mesh world, distance LOD", Scene::World, 64.0),
    || mesh("mesh sierpinski, uniform", Scene::Sierpinski, 0.0),
    || mesh("mesh shapes, uniform", Scene::Shapes, 0.0),
    huge_column,
    huge_load,
    physics_heap,
    physics_ground,
];

const FOREST: &str = "huge: frame, over a jungle";

type GpuCase = fn(&mut App) -> Result<Measurement, String>;

/// Offscreen frames at `FRAME_SIZE`, including the wait for the GPU.
pub const GPU: &[GpuCase] = &[
    |app| frames(app, "frame, still camera", Scene::World, |_| {}),
    |app| {
        frames(app, "frame, remesh and upload", Scene::World, |app| {
            app.camera.orbit(4.0, 0.0);
            app.remesh();
        })
    },
    |app| frames(app, "huge: frame, still camera", Scene::Huge, |_| {}),
    |app| frames(app, FOREST, Scene::Huge, |_| {}),
    // 10 m per frame is 600 per second at 60 fps. Turning back after a
    // while keeps the ground alike between runs.
    |app| {
        let mut step = 0;
        frames(app, "huge: frame, flying", Scene::Huge, move |app| {
            step += 1;
            let forward = if step / 500 % 2 == 0 { 10.0 } else { -10.0 };
            app.place(app.fly.position + DVec3::new(forward, 0.0, 0.0));
        })
    },
];

fn frames(
    app: &mut App,
    name: &'static str,
    scene: Scene,
    mut advance: impl FnMut(&mut App),
) -> Result<Measurement, String> {
    let (settings, camera, fly) = (app.settings(), app.camera, app.fly);
    app.set(Settings {
        scene,
        params: Params::wide(),
        ..Settings::default()
    });
    app.camera = Camera::default();
    app.fly.position = DVec3::new(2_100_000.0, SEA_METRES + 2000.0, 2_100_000.0);
    (app.fly.yaw, app.fly.pitch) = (0.6, -0.25);
    if name == FOREST {
        app.look(2_193_000.0, 2_152_000.0, 45.0, 0.6, -0.12);
    }
    let mut result = app.frame_and_wait(FRAME_SIZE);
    let items = app.stats().drawn.triangles;
    let (ms, min_ms) = if result.is_ok() {
        time(|| {
            advance(app);
            if let Err(e) = app.frame_and_wait(FRAME_SIZE) {
                result = Err(e);
            }
        })
    } else {
        (0.0, 0.0)
    };
    (app.camera, app.fly) = (camera, fly);
    app.set(settings);
    result.map(|()| Measurement {
        name,
        ms,
        min_ms,
        unit: "triangles",
        items,
        checksum: None,
    })
}
