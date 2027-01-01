//! What a view asks for, and what the renderer draws.

use glam::Vec3;

use crate::patch::Patch;

#[derive(Clone, Copy, Debug)]
pub struct View<'a> {
    /// Colours of the octree's materials.
    pub palette: &'a [[u8; 3]],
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

impl View<'_> {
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
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable, PartialEq)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [i8; 4],
    pub color: [u8; 4],
}

/// A model standing somewhere, relative to its chunk, in metres.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Instance {
    pub position: [f32; 3],
    pub width: f32,
    pub height: f32,
    /// Cosine and sine of the turn around y.
    pub turn: [f32; 2],
    /// Colour of the parts that take one, such as leaves.
    pub color: [u8; 4],
}

/// An instance of a model in [`crate::models::Library`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plant {
    pub model: u16,
    pub instance: Instance,
}

#[derive(Clone, Default)]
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
    /// Number of see-through patches, after those. Their colours are from
    /// [`crate::patch::clear`].
    pub clear: usize,
    /// Number of patches of water that moves, after all others.
    pub seas: usize,
    /// The first patches are leaves. Each byte says which of the four corners may sway.
    pub leaves: Vec<u8>,
    /// Optional light directions at the four corners of each surface patch.
    pub normals: Vec<[u8; 4]>,
    /// Plants on the ground, sorted by model.
    pub plants: Vec<Plant>,
    /// Tops of chimneys, in metres from the corner of the chunk.
    pub chimneys: Vec<[f32; 3]>,
}

impl Mesh {
    /// Patches that are always shown.
    pub fn surface(&self) -> &[Patch] {
        let others = self.seas + self.clear + self.aprons.iter().sum::<usize>();
        &self.patches[..self.patches.len() - others]
    }

    /// Those and the water that moves: all that closes the ground from outside.
    pub fn outside(&self) -> impl Iterator<Item = &Patch> {
        let seas = &self.patches[self.patches.len() - self.seas..];
        self.surface().iter().chain(seas)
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

/// Colour of a material that the palette does not have.
const UNKNOWN: [u8; 3] = [255, 0, 255];

pub fn color(palette: &[[u8; 3]], material: u16) -> [u8; 3] {
    palette.get(material as usize).copied().unwrap_or(UNKNOWN)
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

/// Blend coincident contour corners independent of finish. The crease angle
/// is in radians. See [`crate::surface::SurfaceMap`] for per-face control.
pub fn smooth_normals(vertices: &mut [Vertex], axes: [bool; 3], crease: f32) {
    let rule = crate::surface::SurfaceStyle::smooth(axes, crease.to_degrees()).rule(false);
    if rule.active() {
        lohko::finish(crate::surface::blend_in_parts(vertices, |_, _| rule));
    }
}

#[test]
fn smoothing_respects_local_axes_and_creases_across_finishes() {
    let corner = |normal| Vertex {
        position: [1.; 3],
        normal,
        color: [42; 4],
    };
    let mut v = [
        corner([127, 0, 0, 2]),
        corner([110, 63, 0, 2]),
        corner([110, 0, 63, 2]),
        corner([0, 127, 0, 2]),
        corner([110, 63, 0, 5]),
    ];
    v[4].color[0] = 50;
    let original = v;
    smooth_normals(&mut v, [true, true, false], 40_f32.to_radians());
    assert_eq!(v[0].normal, v[1].normal);
    assert!(v[0].normal[1] > 0);
    assert_eq!(v[0].normal[3], 2);
    assert_eq!(v[2..4], original[2..4]);
    assert_eq!(v[4].normal[..3], v[0].normal[..3]);
    assert_eq!(v[4].normal[3], 5);
    assert_eq!(v[4].color, original[4].color);
}
