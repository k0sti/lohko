//! What is solid and liquid in the demo's worlds, for [`lohko_physics`].

use glam::DVec3;
use lohko_physics::{Ground, Solid};
use lohko_render::{
    chunk::Mesher,
    mesh::Mesh,
    stored::Stored,
    stream::{Key, Source, lod_size},
};

use crate::world::Land;

/// The huge world at its finest: what is drawn near the camera, but not
/// leaves, and the sea floor instead of water.
pub struct Huge<'a> {
    pub land: &'a mut Land,
    /// Water carries things, as ice does.
    pub hard_water: bool,
}

/// A world from a file.
pub struct File<'a> {
    pub stored: &'a mut Stored,
    pub size: f64,
}

fn key(lod: u8, chunk: [i32; 3]) -> Option<Key> {
    let inside = chunk.iter().all(|c| (0..1 << lod).contains(c));
    inside.then(|| (lod, chunk.map(|c| c as u32)))
}

/// The surface of a chunk that is `size` metres wide, see-through parts included.
fn surface(mesh: &Mesh, size: f64) -> Vec<[[f32; 3]; 3]> {
    let clear = &mesh.patches[mesh.patches.len() - mesh.clear - mesh.seas..];
    let patches = mesh.surface().iter().chain(clear);
    let triangles = patches.flat_map(|p| p.triangles());
    triangles
        .map(|t| t.map(|p| p.map(|v| v * size as f32)))
        .collect()
}

impl Ground for Huge<'_> {
    fn size(&self) -> f64 {
        lod_size(crate::terrain::WORLD_METRES, self.land.finest())
    }

    fn load(&mut self, chunk: [i32; 3]) -> Option<Solid> {
        let key = key(self.land.finest(), chunk)?;
        let mesh = self.land.near(key, self.hard_water, None)?;
        Some(Solid {
            triangles: surface(&mesh, self.size()),
        })
    }

    fn liquid(&mut self, place: DVec3) -> Option<f64> {
        if self.hard_water {
            return None;
        }
        self.land.water(place)
    }
}

impl Ground for File<'_> {
    fn size(&self) -> f64 {
        lod_size(self.size, self.stored.finest())
    }

    fn load(&mut self, chunk: [i32; 3]) -> Option<Solid> {
        let key = key(self.stored.finest(), chunk)?;
        let mesh = self.stored.load(key, &mut Mesher::default()).mesh?;
        Some(Solid {
            triangles: surface(&mesh, self.size()),
        })
    }
}
