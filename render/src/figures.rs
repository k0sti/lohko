//! Meshes that bend: each corner follows up to four bones. They are few, so each is drawn by itself.

use glam::{Mat4, Vec3, Vec4};
use glow::HasContext;

use crate::{
    draw::{Program, side_planes, vertex_array},
    light::{self, Ball, Lit},
    mesh::Vertex,
};

/// Bones of one mesh. Every graphics card takes three times as many rows, and more.
pub const MOST_BONES: usize = 32;

/// A mesh with its bones, in units of its own.
pub struct Bending<'a> {
    pub vertices: &'a [Vertex],
    pub indices: &'a [u32],
    /// For each vertex four bones, and how much each holds it, 255 in all.
    pub holds: &'a [[u8; 8]],
}

/// A mesh somewhere, bent.
#[derive(Clone, Debug)]
pub struct Posed {
    /// What [`crate::draw::Renderer::add_figure`] gave.
    pub mesh: usize,
    /// From places in the mesh to metres, for each bone.
    pub bones: Vec<Mat4>,
    /// 1 where what glows is dark: vertices with an alpha of 0.
    pub dark: f32,
    /// If not, there is only its shadow.
    pub seen: bool,
}

struct Mesh {
    array: glow::VertexArray,
    buffers: [glow::Buffer; 3],
    count: i32,
    ball: Ball,
}

pub(crate) struct Figures {
    program: Program,
    casts: Program,
    meshes: Vec<Mesh>,
    all: Vec<(Posed, Ball)>,
}

impl Figures {
    pub unsafe fn new(gl: &glow::Context, header: &str) -> Result<Self, String> {
        let header = format!("{header}#define BONES {MOST_BONES}\n");
        unsafe {
            Ok(Self {
                program: Program::new(gl, &format!("{header}#define SHADOWS\n"))?,
                casts: Program::new(gl, &format!("{header}#define CASTS\n"))?,
                meshes: Vec::new(),
                all: Vec::new(),
            })
        }
    }

    pub unsafe fn add(&mut self, gl: &glow::Context, mesh: &Bending) -> Result<usize, String> {
        let count = mesh.vertices.len();
        assert!(mesh.holds.len() == count && mesh.indices.iter().all(|i| (*i as usize) < count));
        // SAFETY: the slices outlive the calls, which copy them.
        unsafe {
            let (array, vertices) = vertex_array(gl)?;
            let bytes = bytemuck::cast_slice(mesh.vertices);
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STATIC_DRAW);
            let holds = gl.create_buffer()?;
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(holds));
            let bytes = bytemuck::cast_slice(mesh.holds);
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STATIC_DRAW);
            gl.vertex_attrib_pointer_i32(3, 4, glow::UNSIGNED_BYTE, 8, 0);
            gl.vertex_attrib_pointer_f32(4, 4, glow::UNSIGNED_BYTE, true, 8, 4);
            (3..5).for_each(|i| gl.enable_vertex_attrib_array(i));
            let indices = gl.create_buffer()?;
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(indices));
            let bytes = bytemuck::cast_slice(mesh.indices);
            gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, bytes, glow::STATIC_DRAW);
            gl.bind_vertex_array(None);
            self.meshes.push(Mesh {
                array,
                buffers: [vertices, holds, indices],
                count: mesh.indices.len() as i32,
                ball: light::ball(mesh.vertices.iter().map(|v| v.position)),
            });
        }
        Ok(self.meshes.len() - 1)
    }

    pub unsafe fn clear(&mut self, gl: &glow::Context) {
        self.all.clear();
        for mesh in self.meshes.drain(..) {
            // SAFETY: nothing draws them any more.
            unsafe {
                gl.delete_vertex_array(mesh.array);
                mesh.buffers.into_iter().for_each(|b| gl.delete_buffer(b));
            }
        }
    }

    pub fn place(&mut self, all: Vec<Posed>) {
        let known = |p: &Posed| {
            let mesh = self.meshes.get(p.mesh)?;
            let first = p.bones.first().filter(|_| p.bones.len() <= MOST_BONES)?;
            let (middle, reach) = mesh.ball;
            // Limbs may be stretched out farther than at rest.
            let size = first.x_axis.truncate().length();
            Some((first.transform_point3(middle), reach * size * 1.5))
        };
        let all = all.into_iter();
        self.all = all.filter_map(|p| known(&p).map(|b| (p, b))).collect();
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    pub fn balls(&self) -> impl Iterator<Item = Ball> {
        self.all.iter().map(|(_, ball)| *ball)
    }

    /// Draws them, or without `space` what throws their shadows. Gives the number of triangles.
    pub unsafe fn draw(
        &self,
        gl: &glow::Context,
        matrix: Mat4,
        space: Option<(f64, bool)>,
        around: Vec3,
        lit: &Lit,
    ) -> usize {
        let program = if space.is_some() {
            &self.program
        } else {
            &self.casts
        };
        let planes = side_planes(matrix);
        let inside = |(at, reach): Ball| {
            let far = |p: &Vec4| p.truncate().dot(at + around) + p.w;
            let mut planes = planes.iter();
            planes.all(|p| far(p) >= -reach * p.truncate().length())
        };
        let shown = |(p, ball): &&(Posed, Ball)| (p.seen || space.is_none()) && inside(*ball);
        let mut shown = self.all.iter().filter(shown).peekable();
        if shown.peek().is_none() {
            return 0;
        }
        let mut triangles = 0;
        // SAFETY: the counts are those of what was uploaded.
        unsafe {
            program.start(gl, matrix, space, lit);
            let [x, y, z] = around.to_array();
            gl.uniform_4_f32(program.placement.as_ref(), x, y, z, 1.0);
            let [bones, dark] = program.bones.each_ref().map(Option::as_ref);
            // Hair and cloth show both sides.
            gl.disable(glow::CULL_FACE);
            for (posed, _) in shown {
                let mesh = &self.meshes[posed.mesh];
                let mut rows = [[0.0; 4]; MOST_BONES * 3];
                for (own, bone) in rows.as_chunks_mut::<3>().0.iter_mut().zip(&posed.bones) {
                    *own = [0, 1, 2].map(|i| bone.row(i).to_array());
                }
                let rows = &rows[..posed.bones.len() * 3];
                gl.uniform_4_f32_slice(bones, rows.as_flattened());
                gl.uniform_1_f32(dark, posed.dark);
                gl.bind_vertex_array(Some(mesh.array));
                gl.draw_elements(glow::TRIANGLES, mesh.count, glow::UNSIGNED_INT, 0);
                triangles += mesh.count as usize / 3;
            }
            gl.enable(glow::CULL_FACE);
        }
        triangles
    }
}
