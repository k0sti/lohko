//! Demo state shared by the native window and the web page.

use std::sync::Arc;

use glam::{DVec3, Vec2, Vec3};
use lohko::{Link, Octree, Ray, Symmetry};
use lohko_physics::{EYE, Ground, Physics};

use crate::{
    camera::{Camera, Fly},
    contour,
    drawn::Map,
    flow::Line,
    grow::{
        recipe::Recipe,
        viewer::{Aim, Ask, Viewer},
    },
    landscape::START,
    mesh::View,
    models::Loose,
    now_ms,
    params::{Biome, Params, length},
    plants::models::{Forms, Models},
    render::{Chunks, Drawn, Pass, Renderer},
    scene::{PALETTE, Scene},
    solid::{File, Huge},
    stored::Stored,
    stream::Stream,
    terrain::{SEA_METRES, WORLD_METRES},
    things::{self, Things},
    world::World,
};
use lohko_pads::pad::Pads;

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
    /// Of the huge scene.
    pub mode: Mode,
    /// See [`CUBES`].
    pub cube: u8,
}

/// How the huge scene is seen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Fly,
    /// In first person, on the ground.
    Walk,
    /// Only a cube of it, from all sides.
    Cube,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Fly, Mode::Walk, Mode::Cube];

    pub fn name(self) -> &'static str {
        match self {
            Mode::Fly => "fly",
            Mode::Walk => "walk",
            Mode::Cube => "cube",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name() == name)
    }

    pub fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % Self::ALL.len()]
    }
}

/// The side of the cube is two to this many metres.
pub const CUBES: std::ops::RangeInclusive<u8> = 5..=22;

/// Where the camera around the cube starts.
pub const AROUND: Camera = Camera {
    target: Vec3::ZERO,
    yaw: 0.7,
    pitch: 0.5,
    distance: 1.8,
};

/// How near to the ground one flies, in metres.
const LOWEST: f64 = 3.0;

/// Metres per second, without hurry.
const PACE: f32 = 4.5;
/// How fast things are thrown.
const THROW: f32 = 14.0;

/// Chunks split closer than one chunk size at 32.
pub const MIN_DETAIL: f32 = 32.0;
/// Worlds from files split this much farther away: coarse cells swallow thin things,
/// such as window frames.
const WORLD_DETAIL: f32 = 5.0;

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
            mode: Mode::Fly,
            cube: 9,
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

enum Solid<'a> {
    Huge(Huge<'a>),
    File(File<'a>),
}

impl Solid<'_> {
    fn as_ground(&mut self) -> &mut dyn Ground {
        match self {
            Self::Huge(ground) => ground,
            Self::File(ground) => ground,
        }
    }
}

/// The huge world as it is set, on a map if there is one.
fn grown(settings: &Settings, map: Option<&Arc<Map>>) -> World {
    let forms = settings.plants.then_some(&settings.forms);
    let mut world = World::grown(&settings.params, forms);
    if let Some(map) = map {
        world.land.terrain.draw(map.clone());
    }
    world
}

struct Opened {
    stored: Stored,
    stream: Stream,
}

pub struct App {
    pub camera: Camera,
    pub fly: Fly,
    pub pads: Pads,
    /// What falls, rolls and walks.
    physics: Physics,
    /// What can be thrown, and how many were.
    things: Things,
    thrown: usize,
    /// Where the walker last stood.
    firm: DVec3,
    /// Around the cube, whose side is 1.
    pub around: Camera,
    pub renderer: Renderer,
    pub world: World,
    /// What the huge world follows.
    map: Option<Arc<Map>>,
    /// What the form scene shows.
    pub form: Viewer,
    /// The last picture of the form that was asked for.
    asked: Option<Aim>,
    models: Models,
    /// A world from a file, shown instead of the scene.
    opened: Option<Opened>,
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
            pads: Pads::default(),
            physics: Physics::new(DVec3::ZERO),
            things: Things::default(),
            thrown: 0,
            firm: DVec3::ZERO,
            around: AROUND,
            renderer: Renderer::new(gl)?,
            world: grown(&settings, None),
            map: None,
            form: Viewer::new(settings.recipe),
            asked: None,
            models: Models::new(&settings.forms),
            opened: None,
            settings,
            tree: Octree::new(Symmetry::None),
            root: Link::EMPTY,
            stats: Stats::default(),
            meshed_eye: None,
        };
        app.fly.position.y = app.ground() + 1500.0;
        if settings.mode == Mode::Walk {
            app.look(START[0], START[1], 0.0, app.fly.yaw, app.fly.pitch);
        }
        app.renderer
            .set_things(things::library(app.settings.smooth));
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
        new.cube = new.cube.clamp(*CUBES.start(), *CUBES.end());
        let old = std::mem::replace(&mut self.settings, new);
        if old.scene != new.scene {
            self.close();
            self.camera = new.scene.camera();
        }
        if old.recipe != new.recipe {
            self.form = Viewer::new(new.recipe);
        }
        if (old.scene, old.depth) != (new.scene, new.depth) {
            self.build_scene();
        }
        if old != new {
            (self.meshed_eye, self.asked) = (None, None);
        }
        if old.smooth != new.smooth {
            self.renderer.set_things(things::library(new.smooth));
        }
        if old.forms != new.forms {
            self.models.want(&new.forms);
        }
        // Trees are part of the ground.
        let (was, now) = (
            (old.params, old.forms, old.plants),
            (new.params, new.forms, new.plants),
        );
        if was != now {
            let above = self.fly.position.y - self.ground();
            std::mem::replace(&mut self.world, grown(&new, self.map.as_ref()))
                .clear(&mut self.renderer);
            if self.opened.is_none() {
                self.fly.position.y = self.ground() + above;
                // It would be in or over the new ground.
                self.physics.clear();
                self.physics.forget_ground();
                if new.mode == Mode::Walk {
                    self.stand();
                }
            }
        }
        if old.mode != new.mode && new.mode != Mode::Walk {
            self.sit();
        }
        if old.mode != new.mode && self.opened.is_some() {
            if new.mode == Mode::Walk {
                self.land();
            }
        } else if old.mode != new.mode {
            let p = self.fly.position;
            match new.mode {
                Mode::Walk => self.look(p.x, p.z, 0.0, self.fly.yaw, -0.05),
                // High enough to see the cube's surroundings again.
                Mode::Fly if old.mode == Mode::Cube => {
                    let above = 0.5 * 2f64.powi(new.cube as i32);
                    self.look(p.x, p.z, above, self.around.yaw, -0.5);
                }
                Mode::Fly => {}
                Mode::Cube => self.around = AROUND,
            }
        }
    }

    /// Let the huge world follow a map, and go to its middle. While it follows one already, one
    /// stays where one is, as high above the ground: the map is being edited.
    pub fn follow(&mut self, map: Map) {
        let (p, [x, z]) = (self.fly.position, map.middle());
        let stays = self.map.is_some().then(|| p.y - self.ground());
        self.map = Some(Arc::new(map));
        let world = grown(&self.settings, self.map.as_ref());
        std::mem::replace(&mut self.world, world).clear(&mut self.renderer);
        self.physics.clear();
        self.physics.forget_ground();
        let (yaw, pitch) = (self.fly.yaw, self.fly.pitch);
        match stays {
            Some(above) => self.look(p.x, p.z, above, yaw, pitch),
            None => self.look(x, z, 1500.0, yaw, pitch),
        }
    }

    /// Show a world from an `IOWORLD1` file until another scene is chosen.
    pub fn open(&mut self, file: &[u8]) -> Result<(), String> {
        let (stored, size) = Stored::from_io(file)?;
        self.enter(stored, size);
        Ok(())
    }

    /// Show an octree of `size` metres until another scene is chosen.
    pub fn enter(&mut self, stored: Stored, size: f64) {
        self.close();
        self.physics = Physics::new(DVec3::ZERO);
        // Its chunks would be in the way.
        let world = grown(&self.settings, self.map.as_ref());
        std::mem::replace(&mut self.world, world).clear(&mut self.renderer);
        self.opened = Some(Opened {
            stored,
            stream: Stream::new(size),
        });
        // The controls are those of the huge scene.
        self.settings.scene = Scene::Huge;
        self.fly = Fly {
            position: DVec3::new(0.5, 0.4, 0.0) * size,
            yaw: std::f32::consts::PI,
            pitch: -0.3,
        };
        // Where to stand has to be chosen first.
        self.settings.mode = Mode::Fly;
    }

    /// Is a world from a file shown?
    pub fn opened(&self) -> bool {
        self.opened.is_some()
    }

    /// Back to the scene.
    pub fn close(&mut self) {
        if let Some(Opened { stream, .. }) = self.opened.take() {
            stream.clear(&mut self.renderer);
            self.physics = Physics::new(DVec3::ZERO);
            self.fly.position = DVec3::new(START[0], 0.0, START[1]);
            self.fly.position.y = self.ground() + 1500.0;
            if self.settings.mode == Mode::Walk {
                self.stand();
            }
        }
    }

    /// Grow the form of the form scene: `step`, `run` step by step, `pause`, `finish` at
    /// once, or `reset` to a single cell. False if there is no such thing to do.
    pub fn grow(&mut self, what: &str) -> bool {
        let ask = match what {
            "step" => Ask::Step,
            "run" => Ask::Run,
            "pause" => Ask::Pause,
            "finish" => Ask::Finish,
            "reset" => Ask::Reset,
            _ => return false,
        };
        self.form.ask(ask);
        true
    }

    /// Put the flying camera down where it is, looking ahead.
    pub fn land(&mut self) {
        let p = self.fly.position;
        if let Some(Opened { stored, stream }) = &mut self.opened {
            let size = stream.size();
            let down = Ray {
                origin: (p / size).to_array(),
                direction: [0.0, -1.0 / size, 0.0],
            };
            if let Some(hit) = stored.tree.cast(stored.root, down, lohko::MOST) {
                self.fly.position.y += EYE - hit.distance;
                self.fly.pitch = -0.05;
            }
            if self.mode() == Mode::Walk {
                self.stand();
            }
            return;
        }
        self.look(p.x, p.z, 3.0, self.fly.yaw, -0.05);
    }

    /// Is it a world to fly in, not a scene to turn around?
    fn huge(&self) -> bool {
        self.opened.is_some() || self.settings.scene == Scene::Huge
    }

    /// How it is seen: no cube is cut from worlds from files.
    pub fn mode(&self) -> Mode {
        match self.settings.mode {
            Mode::Cube if self.opened.is_some() => Mode::Fly,
            mode => mode,
        }
    }

    /// From where the huge scene is seen.
    fn viewer(&self) -> Fly {
        if self.mode() != Mode::Cube {
            return self.fly;
        }
        // Around the middle of the cube's nearest place, as it moves by steps.
        let (low, size) = self.world.shown();
        let p = self.fly.position;
        // A little lower, as the upper half is mostly air. The target moves it.
        let height = low.y + size * (0.35 + self.around.target.y as f64);
        let middle = DVec3::new(p.x, height, p.z);
        let from = self.around.eye() - self.around.target;
        Fly {
            position: middle + from.as_dvec3() * size,
            yaw: self.around.yaw,
            pitch: -self.around.pitch,
        }
    }

    fn build_scene(&mut self) {
        let start = now_ms();
        (self.tree, self.root) = self.settings.scene.build(self.settings.depth);
        self.stats.build_ms = now_ms() - start;
        self.stats.nodes = (self.tree.len(), self.tree.bytes());
        (self.meshed_eye, self.asked) = (None, None);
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
        if self.huge() && self.mode() == Mode::Cube {
            self.around.orbit(dx, dy)
        } else if self.huge() {
            self.fly.turn(dx, dy)
        } else {
            self.camera.orbit(dx, dy)
        }
    }

    pub fn scroll(&mut self, steps: f32) {
        if self.huge() {
            match self.mode() {
                Mode::Fly => self.travel(Vec3::Z * steps, 0.15),
                Mode::Walk => {}
                Mode::Cube => self.around.zoom(steps),
            }
        } else {
            self.camera.zoom(steps)
        }
    }

    /// Do what the gamepads and keys ask for in a frame: `keys` go right, up and forward.
    /// True if a gamepad changed the settings.
    pub fn steer(&mut self, keys: Vec3, seconds: f32) -> bool {
        let wish = self.pads.take();
        let mode = wish.mode && self.huge();
        if mode {
            self.set(Settings {
                mode: self.settings.mode.next(),
                ..self.settings
            });
        }
        if wish.land && self.huge() {
            self.land();
        }
        if wish.clear {
            self.clear();
        }
        if wish.turn != Vec2::ZERO {
            let by = wish.turn * seconds;
            self.drag(by.x, by.y);
        }
        // Flying, the wheel only goes ahead, as the stick does.
        if wish.zoom != 0.0 && !(self.huge() && self.mode() == Mode::Fly) {
            self.scroll(wish.zoom * seconds);
        }
        if wish.throw {
            self.throw();
        }
        self.travel(keys + wish.direction, seconds);
        mode
    }

    /// Fly right, up and forward for some seconds. Speed grows with altitude. In the
    /// small scenes the point that the camera turns around moves, and so does the cube.
    /// This also lets time pass for what falls, so it should be called in each frame.
    pub fn travel(&mut self, direction: Vec3, seconds: f32) {
        if self.huge() && self.mode() == Mode::Walk {
            let (s, c) = self.fly.yaw.sin_cos();
            let ahead = Vec3::new(c, 0.0, -s) * direction.x + Vec3::new(-s, 0.0, -c) * direction.z;
            let wish = ahead * PACE + Vec3::Y * direction.y;
            self.pass_time(wish, seconds as f64);
            let Some(feet) = self.physics.feet() else {
                self.stand();
                return;
            };
            self.fly.position = feet + DVec3::Y * EYE;
            if self.physics.stands() {
                self.firm = feet;
            } else if feet.y < lohko_physics::GONE {
                // Over the edge of the world, and back.
                self.fly.position = self.firm + DVec3::Y * EYE;
                self.stand();
            }
            return;
        }
        if self.huge() {
            self.pass_time(Vec3::ZERO, seconds as f64);
        }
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
        if self.mode() == Mode::Cube {
            let (s, c) = self.around.yaw.sin_cos();
            let by = Vec3::new(c, 0.0, -s) * direction.x - Vec3::new(s, 0.0, c) * direction.z;
            let speed = 0.4 * 2f32.powi(self.settings.cube as i32) * seconds;
            self.place(self.fly.position + (by * speed).as_dvec3());
            self.fly.position.y = self.ground() + LOWEST;
            return;
        }
        let altitude = (self.fly.position.y - self.ground()).max(0.0);
        let speed = match self.opened {
            Some(_) => 6.0,
            None => (altitude * 1.5).clamp(15.0, 100_000.0),
        } * seconds as f64;
        let step = self.fly.right() * direction.x
            + Vec3::Y * direction.y
            + self.fly.forward() * direction.z;
        self.place(self.fly.position + step.as_dvec3() * speed);
    }

    /// Let things move for some seconds, and the walker go where it wants.
    fn pass_time(&mut self, wish: Vec3, seconds: f64) {
        let (physics, mut ground) = self.solid();
        physics.go(ground.as_ground(), wish, seconds);
    }

    /// The physics, and what is solid for it.
    fn solid(&mut self) -> (&mut Physics, Solid<'_>) {
        let ground = match &mut self.opened {
            Some(Opened { stored, stream }) => Solid::File(File {
                size: stream.size(),
                stored,
            }),
            None => Solid::Huge(Huge {
                land: &mut self.world.land,
                hard_water: false,
            }),
        };
        (&mut self.physics, ground)
    }

    /// Put a walker where the camera is.
    fn stand(&mut self) {
        let feet = self.fly.position - DVec3::Y * EYE;
        let (physics, mut ground) = self.solid();
        physics.stand(ground.as_ground(), Some(feet));
        if let Some(feet) = self.physics.feet() {
            self.fly.position = feet + DVec3::Y * EYE;
        }
    }

    /// Nobody walks any more.
    fn sit(&mut self) {
        let (physics, mut ground) = self.solid();
        physics.stand(ground.as_ground(), None);
    }

    /// Throw something ahead, or drop it over the cube. False in scenes without physics.
    pub fn throw(&mut self) -> bool {
        if !self.huge() {
            return false;
        }
        let (place, speed) = if self.mode() == Mode::Cube {
            // Around the middle, each at another place.
            let by = |k: usize| ((self.thrown * k % 17) as f64 - 8.0) * 0.4;
            let p = self.fly.position;
            let ground = self.ground();
            (
                DVec3::new(p.x + by(5), ground + 12.0, p.z + by(7)),
                Vec3::ZERO,
            )
        } else {
            let ahead = self.fly.forward();
            let place = self.fly.position + (ahead * 1.2).as_dvec3();
            (place, ahead * THROW + Vec3::Y * 2.0)
        };
        let (kind, shape) = self.things.nth(self.thrown);
        self.physics.throw(kind, shape, place, speed);
        self.thrown += 1;
        true
    }

    /// Drop a heap of things before the camera, or into the cube, and let some seconds pass.
    pub fn drop_heap(&mut self, count: usize, seconds: f64) {
        let ahead = if self.mode() == Mode::Cube { 0.0 } else { 6.0 };
        self.physics.clear();
        self.thrown = 0;
        let middle = self.fly.position + self.line_ahead() * ahead;
        for i in 0..count {
            let by = |k: usize| ((i * k % 11) as f64 - 5.0) * 0.16;
            let place = middle + DVec3::new(by(3), i as f64 * 0.45, by(7));
            let (kind, shape) = self.things.nth(i);
            self.physics.throw(kind, shape, place, Vec3::ZERO);
        }
        self.thrown = count;
        for _ in 0..(seconds * lohko_physics::RATE as f64) as u32 {
            let (physics, mut ground) = self.solid();
            physics.step(ground.as_ground(), Vec3::ZERO);
        }
    }

    /// Take away all that was thrown.
    pub fn clear(&mut self) {
        self.physics.clear();
    }

    /// Start the simulation anew, so that nothing depends on what was before.
    pub(crate) fn restart(&mut self) {
        self.physics = Physics::new(DVec3::ZERO);
        self.thrown = 0;
    }

    /// How many things are loose.
    pub fn loose(&self) -> usize {
        self.physics.counts().0
    }

    fn line_ahead(&self) -> DVec3 {
        let [x, z] = self.line(1.0).along;
        DVec3::new(x, 0.0, z)
    }

    /// Give the renderer what is loose, as it is now.
    fn show_loose(&mut self) {
        let around = self.fly.position;
        // Only the cube is shown.
        let (low, size) = self.world.shown();
        let cut = self.mode() == Mode::Cube;
        let inside = |p: DVec3| !cut || (p.clamp(low, low + size) == p);
        let things = self.physics.loose().filter(|t| inside(t.position));
        let things = things.map(|t| Loose {
            model: t.what,
            casts: t.what,
            middle: (t.position - around).as_vec3().to_array(),
            turn: t.turn,
            size: [1.0; 3],
            dark: 0.0,
            own: false,
            block: false,
            bend: Default::default(),
        });
        self.renderer
            .set_loose(&things.collect::<Vec<_>>(), around, None);
    }

    /// Move the flying camera, keeping it inside the world and above ground.
    pub fn place(&mut self, position: DVec3) {
        if self.opened.is_some() {
            self.fly.position = position;
            return;
        }
        self.fly.position = position.clamp(DVec3::ONE, DVec3::splat(WORLD_METRES - 1.0));
        self.fly.position.y = self.fly.position.y.max(self.ground() + self.lowest());
    }

    /// How near to the ground eyes come.
    fn lowest(&self) -> f64 {
        match self.mode() {
            Mode::Walk => EYE,
            _ => LOWEST,
        }
    }

    /// Fly to the nearest land that is mostly this biome. False if none was found.
    pub fn visit(&mut self, biome: Biome) -> bool {
        let p = self.fly.position;
        let found = self.world.land.terrain.find(biome, [p.x, p.z]);
        if let Some([x, z]) = found {
            let above = match self.mode() {
                Mode::Walk => 0.0,
                _ => (p.y - self.ground()).clamp(100.0, 1500.0),
            };
            self.look(x, z, above, self.fly.yaw, self.fly.pitch);
        }
        found.is_some()
    }

    /// Put the flying camera at a place, `above` the ground.
    pub fn look(&mut self, x: f64, z: f64, above: f64, yaw: f32, pitch: f32) {
        (self.fly.yaw, self.fly.pitch) = (yaw, pitch);
        if self.opened.is_some() {
            self.fly.position = DVec3::new(x, above, z);
            if self.mode() == Mode::Walk {
                self.stand();
            }
            return;
        }
        // Nobody can stand in a tree.
        let [x, z] = match self.mode() {
            Mode::Walk => self.world.land.clearing([x, z]),
            _ => [x, z],
        };
        self.place(DVec3::new(x, WORLD_METRES, z));
        self.fly.position.y = self.ground() + above.max(self.lowest());
        if self.mode() == Mode::Walk {
            self.stand();
        }
    }

    fn eye(&self) -> Vec3 {
        self.camera.eye()
    }

    /// Bring what is drawn up to date, loading terrain for `budget_ms`.
    fn update(&mut self, budget_ms: f64) {
        self.show_loose();
        if let Some(Opened { stored, stream }) = &mut self.opened {
            let start = now_ms();
            let late = |_| now_ms() - start >= budget_ms;
            let late: Option<&dyn Fn(bool) -> bool> = budget_ms.is_finite().then_some(&late);
            let detail = match self.settings.detail {
                detail if detail <= 0.0 => f64::INFINITY,
                detail => (detail * WORLD_DETAIL).max(MIN_DETAIL) as f64,
            };
            stream.update(
                stored,
                self.fly.position,
                detail,
                None,
                late,
                &mut self.renderer,
            );
            return;
        }
        if self.huge() {
            let detail = self.settings.detail.max(MIN_DETAIL) as f64;
            let middle = DVec3::new(self.fly.position.x, self.ground(), self.fly.position.z);
            let cube = (self.mode() == Mode::Cube).then_some((middle, self.settings.cube));
            self.world.crop(cube, &mut self.renderer);
            self.world.update(
                self.viewer().position,
                detail,
                budget_ms,
                &mut self.renderer,
            );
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
            let aim = Aim {
                eye,
                detail: self.settings.detail,
                depth: self.settings.max_lod,
                smooth: self.settings.smooth,
                tint_lod: self.settings.tint_lod,
                outlines: self.settings.outlines,
            };
            if !fresh && self.asked != Some(aim) {
                self.form.ask(Ask::Aim(aim));
                self.asked = Some(aim);
            }
            if let Some(picture) = self.form.work(budget_ms) {
                self.renderer.upload(&picture.mesh);
                self.stats.nodes = picture.nodes;
                self.stats.mesh_ms = picture.mesh_ms;
                self.stats.drawn_cells = picture.mesh.cells;
                self.meshed_eye = Some(picture.eye);
            }
            return;
        }
        if fresh {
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
        let mesh = contour::build(
            &self.tree,
            self.root,
            &View {
                palette: &PALETTE,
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
        let viewer = self.viewer();
        let eye = viewer.position;
        let stream = match &self.opened {
            Some(opened) => &opened.stream,
            None => &self.world.stream,
        };
        Pass {
            view_projection: viewer.view_projection(aspect),
            chunks: Some(Chunks {
                keys: &stream.drawn,
                size: stream.size(),
                borders: &stream.borders,
                eye,
                haze: self.mode() != Mode::Cube,
                tint_lod: self.settings.tint_lod,
                edges: self.settings.outlines,
                smooth: self.settings.smooth,
                plants: self.settings.plants,
                walls: self.settings.walls,
                cut: None,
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
        let things = match self.loose() {
            0 => String::new(),
            1 => ", 1 thing thrown".into(),
            n => format!(", {n} things thrown"),
        };
        if let Some(Opened { stored, stream }) = &self.opened {
            let p = self.fly.position;
            return format!(
                "world of {} m | {:.1}, {:.1}, {:.1}{things} | detail {} | {} of {} chunks, {} loading | {} triangles | {} nodes, {:.1} MB | {:.0} MB on the GPU",
                stream.size(),
                p.x,
                p.y,
                p.z,
                set.detail,
                s.drawn.chunks,
                stream.stats.chunks,
                stream.stats.pending,
                s.drawn.triangles,
                stored.tree.len(),
                stored.tree.bytes() as f64 / 1e6,
                self.renderer.chunk_bytes() as f64 / 1e6,
            );
        }
        if self.huge() {
            let p = self.fly.position;
            return format!(
                "huge | {:.0}, {:.0} | {}{things} | {} | detail {} | {} of {} chunks, {} loading | {} plants{} | {} triangles | cells down to {} m | {} nodes, {:.0} MB | {:.0} MB of terrain on the GPU",
                p.x,
                p.z,
                match set.mode {
                    Mode::Fly => format!("{:.0} m above ground", p.y - self.ground()),
                    Mode::Walk => "on foot".into(),
                    Mode::Cube => format!("cube of {}", length(2f64.powi(set.cube as i32))),
                },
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
                self.form.status(),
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
