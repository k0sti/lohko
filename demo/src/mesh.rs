//! Turns a tree into triangles. A view picks which cells to draw (the "cut"),
//! and only faces open to non-solid space within that same cut are emitted, so
//! surfaces stay closed where levels of detail meet.

use atom::{Cell, CellRef, Model, Payload, PolygonModel, Transform};
use glam::Vec3;

use crate::{patch::Patch, plants::Plant, scene::PALETTE};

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
    /// Only for octrees.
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

/// What a mesh cannot know from its tree alone. Cells are given by coordinate
/// and LOD.
pub trait Surroundings {
    /// Is the side of a solid cell toward a direction (-x, +x, -y, +y, -z, +z)
    /// covered from outside the root?
    fn hidden(&self, _coord: [u32; 3], _lod: u8, _direction: usize) -> bool {
        false
    }

    /// Is everything in this cell drawn by other means?
    fn covered(&self, _coord: [u32; 3], _lod: u8) -> bool {
        false
    }

    /// Colour of a cell of some material.
    fn color(&self, _coord: [u32; 3], _lod: u8, material: u16) -> [u8; 3] {
        PALETTE[material as usize % PALETTE.len()]
    }
}

/// Open space around the root.
impl Surroundings for () {}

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
    /// Plants on the ground, sorted by model.
    pub plants: Vec<Plant>,
}

impl Mesh {
    pub fn build(root: &Cell, view: &View) -> Self {
        Self::build_within(root, view, &())
    }

    pub fn build_within(root: &Cell, view: &View, outside: &impl Surroundings) -> Self {
        let mut mesh = Self::default();
        let root = Node::new(root.view(), [0; 3], 0, view);
        mesh.visit(root, [None; 6], view, outside);
        mesh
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

    /// `around` holds the neighbours toward -x, +x, -y, +y, -z, +z: of the same
    /// size, or larger where the cut is coarser. None is outside the root.
    fn visit<'a>(
        &mut self,
        node: Node<'a>,
        around: [Option<Node<'a>>; 6],
        view: &View,
        outside: &impl Surroundings,
    ) {
        if outside.covered(node.coord, node.lod) {
            return;
        }
        if let Some(children) = node.children(view) {
            for (i, &child) in children.iter().enumerate() {
                let around = std::array::from_fn(|d| {
                    let (bit, toward) = (1 << (d / 2), d & 1);
                    if (i & bit != 0) != (toward == 1) {
                        return Some(children[i ^ bit]);
                    }
                    around[d].map(|n| n.child(i ^ bit, view).unwrap_or(n))
                });
                self.visit(child, around, view, outside);
            }
            return;
        }

        let material = match node.cell.stored_payload() {
            Payload::Empty => return,
            Payload::Voxel(m) => *m,
            Payload::Model(model) => model.material,
        };
        let [r, g, b] = if view.tint_lod {
            lod_color(node.lod)
        } else {
            outside.color(node.coord, node.lod, material)
        };
        let color = [r, g, b, 255];
        self.cells += 1;
        let size = 1.0 / (1u32 << node.lod) as f32;
        let min = node.coord.map(|c| c as f32 * size);
        if view.outlines {
            self.outline(min, size);
        }

        if let Payload::Model(model) = node.cell.stored_payload() {
            self.add_model(model, node.cell.transform(), min, size, color);
            return;
        }
        for (d, neighbour) in around.into_iter().enumerate() {
            if neighbour.is_none() && outside.hidden(node.coord, node.lod, d) {
                continue;
            }
            self.face(node.coord, node.lod, d, neighbour, color, view);
        }
    }

    /// Add a model, turned, in the cube of `size` with lowest corner `min`.
    fn add_model(
        &mut self,
        model: &Model,
        turn: Transform,
        min: [f32; 3],
        size: f32,
        color: [u8; 4],
    ) {
        let scale = size / PolygonModel::SIZE as f32;
        for t in model.triangles(turn) {
            let p = t.map(|v| Vec3::from_array([0, 1, 2].map(|a| min[a] + v[a] as f32 * scale)));
            let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero() * 127.0;
            self.polygon(
                p.map(|p| p.to_array()),
                [n.x as i8, n.y as i8, n.z as i8, 0],
                color,
            );
        }
    }

    /// The side toward `d` of a solid cube, less the parts a finer neighbour covers.
    fn face(
        &mut self,
        coord: [u32; 3],
        lod: u8,
        d: usize,
        neighbour: Option<Node>,
        color: [u8; 4],
        view: &View,
    ) {
        let (axis, positive) = (d / 2, d & 1 == 1);
        if let Some(neighbour) = neighbour {
            match neighbour.side(d ^ 1, view) {
                Some(true) => return,
                Some(false) => {}
                None => {
                    for i in (0..8).filter(|i| i >> axis & 1 == d & 1) {
                        let part = child_coord(coord, i);
                        self.face(
                            part,
                            lod + 1,
                            d,
                            neighbour.child(i ^ (1 << axis), view),
                            color,
                            view,
                        );
                    }
                    return;
                }
            }
        }
        let size = 1.0 / (1u32 << lod) as f32;
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let corner = |du: u32, dv: u32| {
            let mut c = coord;
            c[axis] += positive as u32;
            c[u] += du;
            c[v] += dv;
            c.map(|c| c as f32 * size)
        };
        let mut quad = [corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 1)];
        if !positive {
            quad.reverse();
        }
        let mut normal = [0; 4];
        normal[axis] = if positive { 127 } else { -127 };
        self.polygon(quad, normal, color);
    }

    /// Convex polygon as a triangle fan.
    fn polygon<const N: usize>(&mut self, points: [[f32; 3]; N], normal: [i8; 4], color: [u8; 4]) {
        let base = self.vertices.len() as u32;
        self.vertices.extend(points.map(|position| Vertex {
            position,
            normal,
            color,
        }));
        for i in 1..N as u32 - 1 {
            self.indices.extend([base, base + i, base + i + 1]);
        }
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

/// A cell of the cut or above it.
#[derive(Clone, Copy)]
struct Node<'a> {
    cell: CellRef<'a>,
    coord: [u32; 3],
    lod: u8,
    split: bool,
}

impl<'a> Node<'a> {
    fn new(cell: CellRef<'a>, coord: [u32; 3], lod: u8, view: &View) -> Self {
        let split = cell.has_children() && view.splits(coord, lod);
        Self {
            cell,
            coord,
            lod,
            split,
        }
    }

    fn child(&self, i: usize, view: &View) -> Option<Self> {
        if !self.split {
            return None;
        }
        Some(Self::new(
            self.cell.child(i as u8)?,
            child_coord(self.coord, i),
            self.lod + 1,
            view,
        ))
    }

    fn children(&self, view: &View) -> Option<[Self; 8]> {
        let children = self.cell.children().filter(|_| self.split)?;
        Some(std::array::from_fn(|i| {
            Self::new(children[i], child_coord(self.coord, i), self.lod + 1, view)
        }))
    }

    /// Is the side toward `d` solid? None if only in part.
    fn side(&self, d: usize, view: &View) -> Option<bool> {
        if !self.split {
            return Some(match self.cell.stored_payload() {
                Payload::Empty => false,
                Payload::Voxel(_) => true,
                Payload::Model(model) => model.fills(d as u8, self.cell.transform()),
            });
        }
        let mut parts = (0..8)
            .filter(|i| i >> (d / 2) & 1 == d & 1)
            .map(|i| self.child(i, view).unwrap().side(d, view));
        let first = parts.next().unwrap()?;
        parts.all(|p| p == Some(first)).then_some(first)
    }
}

fn child_coord(coord: [u32; 3], i: usize) -> [u32; 3] {
    [0, 1, 2].map(|a| coord[a] * 2 + (i as u32 >> a & 1))
}
