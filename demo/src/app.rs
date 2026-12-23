//! Demo state shared by the native window and the web page.

use atom::{Link, Octree, Symmetry};
use glam::{DVec3, Vec3};

use crate::{
    camera::{Camera, Fly},
    contour,
    flow::Line,
    grow::{
        self,
        local::{Local, Pace},
        recipe::Recipe,
    },
    landscape::START,
    mesh::View,
    now_ms,
    params::{Biome, Params},
    plants::models::{Forms, Models},
    render::{Chunks, Drawn, Pass, Renderer},
    scene::{PALETTE, Scene},
    terrain::{SEA_METRES, WORLD_METRES},
    world::World,
};

/// Deepest tree of the scenes that are built whole.
pub const MAX_DEPTH: u8 = 9;
/// Time per frame for loading terrain chunks.
const STREAM_MS: f64 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub scene: Scene,
    /// Finest LOD built. The huge scene has its own.
    pub depth: u8,
    /// Finest LOD drawn, except in the huge scene.
    pub max_lod: u8,
    /// See [`View::detail`]. The huge scene needs at least `MIN_DETAIL`.
    pub detail: f32,
    pub tint_lod: bool,
    /// Edges of the drawn cells.
    pub outlines: bool,
    /// See [`View::smooth`].
    pub smooth: f32,
    /// Of the huge scene.
    pub plants: bool,
    /// Walls that hide steps between LODs in the huge scene.
    pub walls: bool,
    /// Of the huge scene.
    pub params: Params,
    /// Of the form scene.
    pub recipe: Recipe,
    /// What the plants of the huge scene are grown from.
    pub forms: Forms,
}

/// Chunks split closer than one chunk size at 32.
pub const MIN_DETAIL: f32 = 32.0;

impl Default for Settings {
    fn default() -> Self {
        Self {
            scene: Scene::Huge,
            depth: 7,
            max_lod: 7,
            detail: 96.0,
            tint_lod: false,
            outlines: false,
            smooth: 1.0,
            plants: true,
            walls: true,
            params: Params::default(),
            recipe: Recipe::default(),
            forms: Forms::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    /// Distinct nodes, and their bytes.
    pub nodes: (usize, usize),
    pub drawn_cells: usize,
    pub build_ms: f64,
    pub mesh_ms: f64,
    pub drawn: Drawn,
}

pub struct App {
    pub camera: Camera,
    pub fly: Fly,
    pub renderer: Renderer,
    pub world: World,
    /// What the form scene shows.
    pub local: Local,
    models: Models,
    settings: Settings,
    tree: Octree,
    root: Link,
    stats: Stats,
    meshed_eye: Option<Vec3>,
}

impl App {
    pub fn new(gl: glow::Context, settings: Settings) -> Result<Self, String> {
        let mut app = Self {
            camera: settings.scene.camera(),
            fly: Fly {
                position: DVec3::new(START[0], 0.0, START[1]),
                yaw: 1.5,
                pitch: -0.15,
            },
            renderer: Renderer::new(gl)?,
            world: World::new(&settings.params),
            local: Local::new(settings.recipe),
            models: Models::new(&settings.forms, settings.smooth > 0.0),
            settings,
            tree: Octree::new(Symmetry::None),
            root: Link::EMPTY,
            stats: Stats::default(),
            meshed_eye: None,
        };
        app.fly.position.y = app.ground() + 1500.0;
        app.build_scene();
        Ok(app)
    }

    pub fn settings(&self) -> Settings {
        self.settings
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }

    pub fn set(&mut self, mut new: Settings) {
        new.depth = new.depth.clamp(1, MAX_DEPTH);
        new.max_lod = new.max_lod.min(new.depth);
        new.smooth = new.smooth.clamp(0.0, 1.0);
        let old = std::mem::replace(&mut self.settings, new);
        if old.scene != new.scene {
            self.camera = new.scene.camera();
        }
        if old.recipe != new.recipe {
            self.local = Local::new(new.recipe);
        }
        if (old.scene, old.depth) != (new.scene, new.depth) {
            self.build_scene();
        }
        if old != new {
            self.meshed_eye = None;
        }
        if (old.forms, old.smooth > 0.0) != (new.forms, new.smooth > 0.0) {
            self.models.want(&new.forms, new.smooth > 0.0);
        }
        if old.params != new.params {
            let above = self.fly.position.y - self.ground();
            std::mem::replace(&mut self.world, World::new(&new.params)).clear(&mut self.renderer);
            self.fly.position.y = self.ground() + above;
        }
    }

    /// Grow the form of the form scene: `step`, `run` step by step, `pause`, `finish` at
    /// once, or `reset` to a single cell. False if there is no such thing to do.
    pub fn grow(&mut self, what: &str) -> bool {
        let local = &mut self.local;
        match what {
            "step" => local.step(),
            "run" => {
                if local.grown() {
                    local.reset();
                }
                local.pace = Pace::Steady;
            }
            "pause" => local.pace = Pace::Paused,
            "finish" => local.pace = Pace::Fast,
            "reset" => local.reset(),
            _ => return false,
        }
        true
    }

    /// Put the flying camera down where it is, looking ahead.
    pub fn land(&mut self) {
        let p = self.fly.position;
        self.look(p.x, p.z, 3.0, self.fly.yaw, -0.05);
    }

    fn huge(&self) -> bool {
        self.settings.scene == Scene::Huge
    }

    fn build_scene(&mut self) {
        let start = now_ms();
        (self.tree, self.root) = self.settings.scene.build(self.settings.depth);
        self.stats.build_ms = now_ms() - start;
        self.stats.nodes = (self.tree.len(), self.tree.bytes());
        self.meshed_eye = None;
    }

    /// Ground or water height under the flying camera.
    fn ground(&self) -> f64 {
        let p = self.fly.position;
        self.world.land.terrain.floor(p.x, p.y, p.z).max(SEA_METRES)
    }

    /// A line this long through the flying camera, the way it looks.
    pub fn line(&self, metres: f64) -> Line {
        let (p, ahead) = (self.fly.position, self.fly.forward().as_dvec3());
        let length = ahead.x.hypot(ahead.z).max(1e-6);
        Line {
            place: [p.x, p.z],
            along: [ahead.x / length, ahead.z / length],
            metres,
        }
    }

    /// Turn by a pointer movement in pixels.
    pub fn drag(&mut self, dx: f32, dy: f32) {
        if self.huge() {
            self.fly.turn(dx, dy)
        } else {
            self.camera.orbit(dx, dy)
        }
    }

    pub fn scroll(&mut self, steps: f32) {
        if self.huge() {
            self.travel(Vec3::Z * steps, 0.15)
        } else {
            self.camera.zoom(steps)
        }
    }

    /// Fly right, up and forward for some seconds. Speed grows with altitude. In the
    /// small scenes the point that the camera turns around moves.
    pub fn travel(&mut self, direction: Vec3, seconds: f32) {
        if direction == Vec3::ZERO {
            return;
        }
        if !self.huge() {
            let ahead = (self.camera.target - self.camera.eye()).normalize();
            let right = ahead.cross(Vec3::Y).normalize();
            // Forward stays level, as up and down have keys of their own.
            let forward = Vec3::Y.cross(right);
            let by = right * direction.x + Vec3::Y * direction.y + forward * direction.z;
            let speed = 0.4 * self.camera.distance * seconds;
            let target = self.camera.target + by * speed;
            self.camera.target = target.clamp(Vec3::ZERO, Vec3::ONE);
            return;
        }
        let altitude = (self.fly.position.y - self.ground()).max(0.0);
        let speed = (altitude * 1.5).clamp(15.0, 100_000.0) * seconds as f64;
        let step = self.fly.right() * direction.x
            + Vec3::Y * direction.y
            + self.fly.forward() * direction.z;
        self.place(self.fly.position + step.as_dvec3() * speed);
    }

    /// Move the flying camera, keeping it inside the world and above ground.
    pub fn place(&mut self, position: DVec3) {
        self.fly.position = position.clamp(DVec3::ONE, DVec3::splat(WORLD_METRES - 1.0));
        self.fly.position.y = self.fly.position.y.max(self.ground() + 3.0);
    }

    /// Fly to the nearest land that is mostly this biome. False if none was found.
    pub fn visit(&mut self, biome: Biome) -> bool {
        let p = self.fly.position;
        let found = self.world.land.terrain.find(biome, [p.x, p.z]);
        if let Some([x, z]) = found {
            let above = (p.y - self.ground()).clamp(100.0, 1500.0);
            self.look(x, z, above, self.fly.yaw, self.fly.pitch);
        }
        found.is_some()
    }

    /// Put the flying camera at a place, `above` the ground.
    pub fn look(&mut self, x: f64, z: f64, above: f64, yaw: f32, pitch: f32) {
        (self.fly.yaw, self.fly.pitch) = (yaw, pitch);
        self.place(DVec3::new(x, WORLD_METRES, z));
        self.fly.position.y = self.ground() + above.max(3.0);
    }

    fn eye(&self) -> Vec3 {
        self.camera.eye()
    }

    /// Bring what is drawn up to date, loading terrain for `budget_ms`.
    fn update(&mut self, budget_ms: f64) {
        if self.huge() {
            let detail = self.settings.detail.max(MIN_DETAIL) as f64;
            self.world
                .update(self.fly.position, detail, budget_ms, &mut self.renderer);
            // Nobody needs them while plants are hidden.
            if self.settings.plants
                && let Some(library) = self.models.work(budget_ms)
            {
                self.renderer.set_models(library);
            }
            return;
        }
        let eye = self.eye();
        let fresh = self.meshed_eye.is_some_and(|old| {
            self.settings.detail <= 0.0 || old.distance(eye) < 0.02 * self.camera.distance
        });
        if self.settings.scene == Scene::Form {
            if !fresh {
                let Settings {
                    detail,
                    max_lod,
                    smooth,
                    ..
                } = self.settings;
                self.local.aim(eye, detail, max_lod, smooth > 0.0);
            }
            let start = now_ms();
            let changed = self.local.work(budget_ms);
            if changed {
                self.stats.build_ms = now_ms() - start;
                let tree = self.local.tree().0;
                self.stats.nodes = (tree.len(), tree.bytes());
            }
            if !(changed || !fresh && self.local.complete()) {
                return;
            }
        } else if fresh {
            return;
        }
        self.remesh();
    }

    pub fn remesh(&mut self) {
        let start = now_ms();
        let eye = self.eye();
        let Settings {
            max_lod,
            detail,
            tint_lod,
            outlines,
            smooth,
            ..
        } = self.settings;
        let (tree, root, palette, detail, max_lod): (_, _, &[[u8; 3]], _, _) =
            match self.settings.scene {
                Scene::Form => {
                    let (tree, root) = self.local.tree();
                    // It has only the cells that should be drawn.
                    (tree, root, &grow::PALETTE, 0.0, grow::DEEPEST)
                }
                _ => (&self.tree, self.root, &PALETTE, detail, max_lod),
            };
        let mesh = contour::build(
            tree,
            root,
            &View {
                palette,
                eye,
                max_lod,
                detail,
                tint_lod,
                outlines,
                smooth,
            },
        );
        self.renderer.upload(&mesh);
        self.stats.mesh_ms = now_ms() - start;
        self.stats.drawn_cells = mesh.cells;
        self.meshed_eye = Some(eye);
    }

    fn pass(&self, (width, height): (i32, i32)) -> Pass<'_> {
        let aspect = width as f32 / height.max(1) as f32;
        if !self.huge() {
            return Pass {
                view_projection: self.camera.view_projection(aspect),
                chunks: None,
            };
        }
        let eye = self.fly.position;
        Pass {
            view_projection: self.fly.view_projection(aspect),
            chunks: Some(Chunks {
                keys: &self.world.stream.drawn,
                size: self.world.stream.size(),
                borders: &self.world.stream.borders,
                eye,
                tint_lod: self.settings.tint_lod,
                edges: self.settings.outlines,
                smooth: self.settings.smooth,
                plants: self.settings.plants,
                walls: self.settings.walls,
            }),
        }
    }

    /// Draw a frame to the window or canvas.
    pub fn frame(&mut self, size: (i32, i32)) {
        self.update(STREAM_MS);
        self.stats.drawn = self.renderer.draw(&self.pass(size), size, 1.0);
    }

    /// Draw a complete frame offscreen.
    pub fn frame_and_wait(&mut self, size: (i32, i32)) -> Result<(), String> {
        self.update(f64::INFINITY);
        self.stats.drawn = self.offscreen(size, (1, 1))?.1;
        Ok(())
    }

    /// A complete frame as RGBA rows, top first. Alpha is 0 where nothing was
    /// drawn.
    pub fn pixels(&mut self, size: (i32, i32)) -> Result<Vec<u8>, String> {
        self.update(f64::INFINITY);
        let (pixels, drawn) = self.offscreen(size, size)?;
        self.stats.drawn = drawn;
        Ok(pixels
            .chunks(size.0 as usize * 4)
            .rev()
            .flatten()
            .copied()
            .collect())
    }

    /// Draw offscreen, then read `read` pixels, bottom row first. Reading is
    /// the only wait for the GPU that WebGL honours.
    fn offscreen(
        &mut self,
        size: (i32, i32),
        read: (i32, i32),
    ) -> Result<(Vec<u8>, Drawn), String> {
        self.renderer.prepare_offscreen(size)?;
        Ok(self.renderer.draw_offscreen(&self.pass(size), read))
    }

    /// In the last frame.
    pub fn triangles(&self) -> usize {
        self.stats.drawn.triangles
    }

    pub fn status(&self) -> String {
        let (set, s) = (self.settings, self.stats);
        if self.huge() {
            let p = self.fly.position;
            return format!(
                "huge | {:.0}, {:.0} | {:.0} m above ground | {} | detail {} | {} of {} chunks, {} loading | {} plants{} | {} triangles | cells down to {} m | {} nodes, {:.0} MB | {:.0} MB of terrain on the GPU",
                p.x,
                p.z,
                p.y - self.ground(),
                self.world.land.terrain.ground(p.x, p.z, 1.0).1.biome.name(),
                set.detail.max(MIN_DETAIL),
                s.drawn.chunks,
                self.world.stream.stats.chunks,
                self.world.stream.stats.pending,
                s.drawn.plants,
                match self.models.missing() {
                    0 => String::new(),
                    n => format!(", {n} models still growing"),
                },
                s.drawn.triangles,
                self.world.finest_drawn(),
                self.world.land.ground.tree.len(),
                self.world.land.ground.tree.bytes() as f64 / 1e6,
                self.renderer.chunk_bytes() as f64 / 1e6,
            );
        }
        if set.scene == Scene::Form {
            return format!(
                "form | {} | detail {}, cells down to 1/{} | {} cells drawn | {} triangles | {} nodes, {:.1} kB | mesh {:.1} ms",
                self.local.status(),
                set.detail,
                1u32 << set.max_lod,
                s.drawn_cells,
                s.drawn.triangles,
                s.nodes.0,
                s.nodes.1 as f64 / 1e3,
                s.mesh_ms,
            );
        }
        format!(
            "{} | LOD {}/{} | detail {} | {} cells drawn | {} nodes, {:.1} kB | {} triangles | build {:.1} ms | mesh {:.1} ms",
            set.scene.name(),
            set.max_lod,
            set.depth,
            set.detail,
            s.drawn_cells,
            s.nodes.0,
            s.nodes.1 as f64 / 1e3,
            s.drawn.triangles,
            s.build_ms,
            s.mesh_ms,
        )
    }
}
