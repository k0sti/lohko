//! Mesh rigid, single-part guest models away from the page. Local models
//! are already made during validation. A model needed for physics must
//! still be available synchronously through Models::get.
use super::*;
use crate::{Files, web::WebApp};
use lohko_models::{Bulk, Far, Piece};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use wasm_bindgen::prelude::*;

#[derive(Default)]
pub(super) struct Jobs {
    enabled: bool,
    pending: BTreeSet<Look>,
    local: BTreeSet<Look>,
    next: Vec<Look>,
}

impl Jobs {
    pub(super) fn schedule(&mut self, look: &Look) -> bool {
        if !self.enabled || self.local.contains(look) {
            return false;
        }
        if self.pending.len() < 8 && self.pending.insert(look.clone()) {
            self.next.push(look.clone());
        }
        true
    }
}

#[derive(Serialize, Deserialize)]
struct Shape {
    vertices: Vec<u8>,
    solid: Option<Vec<[f32; 3]>>,
    far: Vec<(f32, Vec<u8>)>,
    volume: f64,
    weight: f64,
    centre: [f64; 3],
    squares: [f64; 6],
    touch: [f64; 3],
}

impl Shape {
    fn from(piece: &Piece) -> Option<Self> {
        if piece.skin.is_some() || piece.moves() || piece.part != 0 {
            return None;
        }
        let bulk = &piece.bulk;
        Some(Self {
            vertices: bytemuck::cast_slice(&piece.vertices).to_vec(),
            solid: piece.solid.clone(),
            far: piece
                .far
                .iter()
                .map(|f| (f.wide, bytemuck::cast_slice(&f.vertices).to_vec()))
                .collect(),
            volume: bulk.volume,
            weight: bulk.weight,
            centre: bulk.centre.into(),
            squares: bulk.squares,
            touch: bulk.touch,
        })
    }

    fn piece(self) -> Option<Piece> {
        fn vertices(bytes: &[u8]) -> Option<Vec<lohko_render::mesh::Vertex>> {
            let size = size_of::<lohko_render::mesh::Vertex>();
            if !bytes.len().is_multiple_of(size * 3) {
                return None;
            }
            Some(
                bytes
                    .chunks_exact(size)
                    .map(bytemuck::pod_read_unaligned)
                    .collect(),
            )
        }
        let bulk = Bulk {
            volume: self.volume,
            weight: self.weight,
            centre: self.centre.into(),
            squares: self.squares,
            touch: self.touch,
        };
        let mut piece = Piece::still(vertices(&self.vertices)?, bulk);
        piece.solid = self.solid;
        piece.far = self
            .far
            .into_iter()
            .map(|(wide, v)| {
                Some(Far {
                    wide,
                    vertices: vertices(&v)?,
                })
            })
            .collect::<Option<_>>()?;
        Some(piece)
    }
}

#[wasm_bindgen]
pub struct ModelMaker(Models);

#[wasm_bindgen]
impl ModelMaker {
    #[wasm_bindgen(constructor)]
    pub fn new(files: &[u8]) -> Result<ModelMaker, JsError> {
        let files = postcard::from_bytes(files)?;
        let package = Package::load(files, vec![]).map_err(|_| JsError::new("model files"))?;
        let mut faults = Vec::new();
        let models = Models::load(&Rc::new(package), &mut faults);
        if !faults.is_empty() {
            return Err(JsError::new("model scripts"));
        }
        Ok(Self(models))
    }

    pub fn make(&self, job: &[u8]) -> Option<Vec<u8>> {
        let look: Look = postcard::from_bytes(job).ok()?;
        let model = self
            .0
            .with(&look, |maker, _| Ok(maker.build()))
            .ok()?
            .ok()?;
        if model.parts.len() != 1 {
            return None;
        }
        let shapes = model
            .pieces
            .iter()
            .map(Shape::from)
            .collect::<Option<Vec<_>>>()?;
        postcard::to_stdvec(&(model.voxels, shapes)).ok()
    }
}

#[wasm_bindgen]
impl WebApp {
    pub fn model_files(&self) -> Option<Vec<u8>> {
        let app = self.0.app()?;
        let world = app.world();
        let models = &world.models;
        if !models.waiting {
            return None;
        }
        let package = models.package.as_ref()?;
        let mut files = Files {
            folder: "guest".into(),
            texts: BTreeMap::new(),
            bytes: BTreeMap::new(),
        };
        files.texts.insert(
            "app.toml".into(),
            "api = 1\nid = \"guest\"\nname = \"Guest\"\nversion = \"1\"\n".into(),
        );
        files.texts.insert("nodes/app.toml".into(), String::new());
        for (path, (_, value)) in &package.files {
            if path.starts_with("models/")
                || path.starts_with("data/materials")
                || path == "data/model-round.toml"
                || path.starts_with("data/details")
            {
                files.texts.insert(path.clone(), value.clone());
            }
        }
        let bytes = postcard::to_stdvec(&files).ok()?;
        models.jobs.borrow_mut().enabled = true;
        Some(bytes)
    }

    pub fn model_stop(&self) {
        if let Some(app) = self.0.app() {
            app.world().models.jobs.take();
        }
    }

    pub fn next_model(&self) -> Option<Vec<u8>> {
        let look = self.0.app()?.world().models.jobs.borrow_mut().next.pop()?;
        postcard::to_stdvec(&look).ok()
    }

    pub fn model_received(&self, job: &[u8], bytes: &[u8]) {
        let Some(app) = self.0.app() else { return };
        let world = app.world();
        let models = &world.models;
        let Ok(look) = postcard::from_bytes::<Look>(job) else {
            return;
        };
        if !models.jobs.borrow_mut().pending.remove(&look) || !models.waits(&look) {
            return;
        }
        if let Ok((voxels, shapes)) = postcard::from_bytes::<(usize, Vec<Shape>)>(bytes)
            && let Some(pieces) = shapes.into_iter().map(Shape::piece).collect::<Option<_>>()
            && models.keep(&look, Ok(Model::rigid(pieces, voxels))).is_ok()
        {
            return;
        }
        models.jobs.borrow_mut().local.insert(look);
    }
}
