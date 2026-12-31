//! A worker makes unedited children. The page owns selection, the root and all
//! edits so parents remain visible until all eight children have been uploaded.
use lohko_render::{
    chunk::Mesher,
    mesh::{Mesh, Plant},
    stream::{Key, Loaded, Source},
};
use lohko_terrain::{
    terrain::cell_size,
    world::{Changed, Land},
};
use std::collections::{BTreeMap, BTreeSet};
use wasm_bindgen::prelude::*;

use crate::land::Lay;

#[derive(Default)]
pub(crate) struct Queue {
    pub enabled: bool,
    generation: u32,
    recipe: Option<Vec<u8>>,
    started: bool,
    wanted: Vec<Key>,
    pending: BTreeSet<Key>,
    ready: BTreeMap<Key, Vec<u8>>,
}

impl Queue {
    pub fn reset(&mut self) {
        *self = Self {
            enabled: self.enabled,
            generation: self.generation.wrapping_add(1),
            ..Self::default()
        };
    }

    pub fn begin(&mut self, lay: &Lay) {
        if self.enabled && !self.started {
            self.recipe = Some(lay.recipe());
            self.started = true;
        }
        self.wanted.clear();
    }

    pub fn recipe(&mut self) -> Option<Vec<u8>> {
        self.recipe.take()
    }

    pub fn requests(&mut self) -> Vec<u32> {
        let mut keys = Vec::new();
        for key @ (lod, [x, y, z]) in self.wanted.drain(..) {
            if self.pending.len() >= 24 {
                break;
            }
            if self.pending.insert(key) {
                keys.extend([self.generation, u32::from(lod), x, y, z]);
            }
        }
        keys
    }

    pub fn receive(&mut self, job: &[u32], bytes: Vec<u8>) {
        if let &[generation, lod, x, y, z] = job
            && generation == self.generation
        {
            let key = (lod as u8, [x, y, z]);
            if self.pending.remove(&key) {
                if self.ready.len() >= 64 {
                    self.ready.pop_last();
                }
                self.ready.insert(key, bytes);
            }
        }
    }
}

pub(crate) struct Background<'a, 'b> {
    pub queue: &'a mut Queue,
    pub local: &'a mut Changed<'b>,
}

impl Background<'_, '_> {
    fn local(&self, (lod, coord): Key) -> bool {
        let size = cell_size(lod);
        // Same four-cell margin as Land::load_with.
        let margin = size / 8;
        self.local
            .changes
            .meets(coord.map(|c| c as i32 * size - margin), size + margin * 2)
    }
}

impl Source for Background<'_, '_> {
    fn request(&mut self, wanted: &[(bool, f64, Key)]) {
        self.queue.wanted.clear();
        for &(_, _, key) in wanted.iter().take(48) {
            if !self.queue.ready.contains_key(&key)
                && !self.queue.pending.contains(&key)
                && !self.local(key)
            {
                self.queue.wanted.push(key);
            }
        }
    }

    fn ready(&mut self, key: Key) -> bool {
        self.queue.ready.contains_key(&key) || self.local(key)
    }

    fn load(&mut self, key: Key, mesher: &mut Mesher) -> Loaded {
        if let Some(bytes) = self.queue.ready.remove(&key)
            && !self.local(key)
            && let Some(chunk) = unpack(&bytes)
        {
            return chunk;
        }
        self.local.load(key, mesher)
    }
}

#[wasm_bindgen]
pub struct ChunkMaker(Land, Mesher);

#[wasm_bindgen]
impl ChunkMaker {
    #[wasm_bindgen(constructor)]
    pub fn new(recipe: &[u8]) -> Result<ChunkMaker, JsError> {
        let land = Lay::from_recipe(recipe).ok_or_else(|| JsError::new("invalid land"))?;
        Ok(Self(land, Mesher::default()))
    }

    pub fn hard_trees(&mut self) {
        self.0.hard_trees = true;
    }

    pub fn make(&mut self, job: &[u32]) -> Vec<u8> {
        let &[_, lod, x, y, z] = job else {
            return Vec::new();
        };
        let chunk = self.0.load((lod as u8, [x, y, z]), &mut self.1);
        pack(chunk)
    }
}

// Keep contiguous buffers contiguous. Plant has padding, so encode its
// instance and model separately. Both ends run the same wasm module.
fn pack(chunk: Loaded) -> Vec<u8> {
    let mut out = vec![chunk.finer as u8];
    let Some(mesh) = chunk.mesh else {
        return out;
    };
    let header = (
        mesh.cells,
        mesh.aprons,
        mesh.clear,
        mesh.seas,
        mesh.vertices.len(),
        mesh.indices.len(),
        mesh.lines.len(),
        mesh.patches.len(),
        mesh.leaves.len(),
        mesh.normals.len(),
        mesh.chimneys.len(),
    );
    out.extend(postcard::to_stdvec(&header).unwrap());
    out.extend_from_slice(bytemuck::cast_slice(&mesh.vertices));
    out.extend_from_slice(bytemuck::cast_slice(&mesh.indices));
    out.extend_from_slice(bytemuck::cast_slice(&mesh.lines));
    out.extend_from_slice(bytemuck::cast_slice(&mesh.patches));
    out.extend(mesh.leaves);
    out.extend_from_slice(bytemuck::cast_slice(&mesh.normals));
    out.extend_from_slice(bytemuck::cast_slice(&mesh.chimneys));
    for plant in mesh.plants {
        out.extend(plant.model.to_le_bytes());
        out.extend_from_slice(bytemuck::bytes_of(&plant.instance));
    }
    out
}

fn read<T: bytemuck::Pod>(bytes: &mut &[u8], n: usize) -> Option<Vec<T>> {
    let size = size_of::<T>();
    let (own, rest) = bytes.split_at_checked(n.checked_mul(size)?)?;
    *bytes = rest;
    Some(
        own.chunks_exact(size)
            .map(bytemuck::pod_read_unaligned)
            .collect(),
    )
}

fn unpack(bytes: &[u8]) -> Option<Loaded> {
    let (&flag, rest) = bytes.split_first()?;
    let finer = flag != 0;
    if rest.is_empty() {
        return Some(Loaded { mesh: None, finer });
    }
    let ((cells, aprons, clear, seas, v, i, l, p, leaves, normals, c), mut rest) =
        postcard::take_from_bytes(rest).ok()?;
    let mut mesh = Mesh {
        cells,
        aprons,
        clear,
        seas,
        vertices: read(&mut rest, v)?,
        indices: read(&mut rest, i)?,
        lines: read(&mut rest, l)?,
        patches: read(&mut rest, p)?,
        leaves: read(&mut rest, leaves)?,
        normals: read(&mut rest, normals)?,
        chimneys: read(&mut rest, c)?,
        plants: Vec::new(),
    };
    while !rest.is_empty() {
        let (model, more) = rest.split_at_checked(2)?;
        let (instance, more) = more.split_at_checked(size_of::<lohko_render::mesh::Instance>())?;
        mesh.plants.push(Plant {
            model: u16::from_le_bytes(model.try_into().ok()?),
            instance: bytemuck::pod_read_unaligned(instance),
        });
        rest = more;
    }
    Some(Loaded {
        mesh: Some(mesh),
        finer,
    })
}
