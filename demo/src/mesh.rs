//! What a view asks for, and what the renderer draws.

use glam::Vec3;

use crate::{patch::Patch, plants::Plant};

#[derive(Clone, Copy, Debug)]
pub struct View {
    /// Viewer in root units: the root cube spans 0 to 1.
    pub eye: Vec3,
    pub max_lod: u8,
    /// Split cells nearer than `detail` times their size. 0 splits all.
    pub detail: f32,
    /// Colour by LOD instead of material.
    pub tint_lod: bool,
    /// Also emit outlines of the drawn cells.
    pub outlines: bool,
    /// How far corners move to the surface: 0 shows plain voxels, 1 slopes.
    pub smooth: f32,
}

impl View {
    pub(crate) fn splits(&self, coord: [u32; 3], lod: u8) -> bool {
        if lod >= self.max_lod {
            return false;
        }
        if self.detail <= 0.0 {
            return true;
        }
        let size = 1.0 / (1u32 << lod) as f32;
        let min = Vec3::from_array(coord.map(|c| c as f32 * size));
        let nearest = self.eye.clamp(min, min + size);
        (nearest - self.eye).length_squared() < (self.detail * size) * (self.detail * size)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [i8; 4],
    pub color: [u8; 4],
}

#[derive(Default)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// Vertex pairs.
    pub lines: Vec<Vertex>,
    /// Non-empty cells drawn.
    pub cells: usize,
    /// Surface that is not in `vertices`.
    pub patches: Vec<Patch>,
    /// How many of the last patches belong to the apron of each side of a chunk, and
    /// to its lids.
    pub aprons: [usize; 7],
    /// Plants on the ground, sorted by model.
    pub plants: Vec<Plant>,
}

impl Mesh {
    /// Patches that are always shown.
    pub fn surface(&self) -> &[Patch] {
        &self.patches[..self.patches.len() - self.aprons.iter().sum::<usize>()]
    }

    pub fn triangles(&self) -> usize {
        self.indices.len() / 3 + 2 * self.patches.len()
    }

    /// FNV-1a over the triangles, patches and plants, for comparing runtimes.
    pub fn checksum(&self) -> u64 {
        let bytes = bytemuck::cast_slice::<_, u8>(&self.vertices)
            .iter()
            .chain(bytemuck::cast_slice(&self.indices))
            .chain(bytemuck::cast_slice(&self.patches))
            .chain(
                self.plants
                    .iter()
                    .flat_map(|p| bytemuck::bytes_of(&p.instance)),
            );
        bytes.fold(0xcbf2_9ce4_8422_2325, |h, &b| {
            (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
        })
    }

    pub(crate) fn outline(&mut self, min: [f32; 3], size: f32) {
        let vertex = |corner: usize| Vertex {
            position: [0, 1, 2].map(|a| min[a] + (corner >> a & 1) as f32 * size),
            normal: [0; 4],
            color: [20, 24, 32, 255],
        };
        for axis in 0..3 {
            for corner in (0..8).filter(|c| c >> axis & 1 == 0) {
                self.lines
                    .extend([vertex(corner), vertex(corner | 1 << axis)]);
            }
        }
    }
}

pub fn lod_color(lod: u8) -> [u8; 3] {
    const COLORS: [[u8; 3]; 7] = [
        [214, 72, 72],
        [226, 138, 54],
        [222, 196, 70],
        [104, 178, 86],
        [62, 164, 176],
        [76, 112, 206],
        [152, 92, 196],
    ];
    COLORS[lod as usize % COLORS.len()]
}
