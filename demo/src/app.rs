//! Demo state shared by the native window and the web page.

use atom::Cell;
use glam::Vec3;

use crate::{
    camera::Camera,
    mesh::{Mesh, View},
    now_ms,
    render::Renderer,
    scene::{self, Scene},
};

pub const MAX_DEPTH: u8 = 9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub scene: Scene,
    /// Finest LOD built.
    pub depth: u8,
    /// Finest LOD drawn.
    pub max_lod: u8,
    /// See [`View::detail`].
    pub detail: f32,
    pub tint_lod: bool,
    pub outlines: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            scene: Scene::World,
            depth: 7,
            max_lod: 7,
            detail: 96.0,
            tint_lod: false,
            outlines: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub tree_cells: usize,
    pub drawn_cells: usize,
    pub triangles: usize,
    pub build_ms: f64,
    pub mesh_ms: f64,
}

pub struct App {
    pub camera: Camera,
    pub renderer: Renderer,
    settings: Settings,
    root: Cell,
    stats: Stats,
    meshed_eye: Option<Vec3>,
}

impl App {
    pub fn new(gl: glow::Context, settings: Settings) -> Result<Self, String> {
        let mut app = Self {
            camera: Camera::default(),
            renderer: Renderer::new(gl)?,
            settings,
            root: Cell::default(),
            stats: Stats::default(),
            meshed_eye: None,
        };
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
        let old = std::mem::replace(&mut self.settings, new);
        if (old.scene, old.depth) != (new.scene, new.depth) {
            self.build_scene();
        }
        if old != new {
            self.meshed_eye = None;
        }
    }

    fn build_scene(&mut self) {
        let start = now_ms();
        self.root = self.settings.scene.build(self.settings.depth);
        self.stats.build_ms = now_ms() - start;
        self.stats.tree_cells = scene::count(&self.root);
        self.meshed_eye = None;
    }

    /// Cut, mesh and upload if the settings changed or the eye moved enough.
    fn update(&mut self) {
        let eye = self.camera.eye();
        let fresh = self.meshed_eye.is_some_and(|old| {
            self.settings.detail <= 0.0 || old.distance(eye) < 0.02 * self.camera.distance
        });
        if !fresh {
            self.remesh();
        }
    }

    pub fn remesh(&mut self) {
        let start = now_ms();
        let eye = self.camera.eye();
        let Settings {
            max_lod,
            detail,
            tint_lod,
            outlines,
            ..
        } = self.settings;
        let mesh = Mesh::build(
            &self.root,
            &View {
                eye,
                max_lod,
                detail,
                tint_lod,
                outlines,
            },
        );
        self.renderer.upload(&mesh);
        self.stats.mesh_ms = now_ms() - start;
        self.stats.drawn_cells = mesh.cells;
        self.stats.triangles = mesh.triangles();
        self.meshed_eye = Some(eye);
    }

    /// Draw a frame to the window or canvas.
    pub fn frame(&mut self, (width, height): (i32, i32)) {
        self.update();
        let aspect = width as f32 / height.max(1) as f32;
        self.renderer
            .draw(self.camera.view_projection(aspect), (width, height));
    }

    pub fn frame_and_wait(&mut self, size: (i32, i32)) -> Result<(), String> {
        self.update();
        self.renderer.draw_and_wait(
            self.camera.view_projection(size.0 as f32 / size.1 as f32),
            size,
        )
    }

    /// RGBA rows, top first.
    pub fn pixels(&mut self, size: (i32, i32)) -> Result<Vec<u8>, String> {
        self.update();
        self.renderer.draw_pixels(
            self.camera.view_projection(size.0 as f32 / size.1 as f32),
            size,
        )
    }

    pub fn status(&self) -> String {
        let (set, s) = (self.settings, self.stats);
        format!(
            "{} | LOD {}/{} | detail {} | {} of {} cells | {} triangles | build {:.1} ms | mesh {:.1} ms",
            set.scene.name(),
            set.max_lod,
            set.depth,
            set.detail,
            s.drawn_cells,
            s.tree_cells,
            s.triangles,
            s.build_ms,
            s.mesh_ms,
        )
    }
}
