//! Models that are drawn many times: on chunks, such as plants, or anywhere, such as
//! things that move.

use std::cell::RefCell;

use bytemuck::Zeroable;
use glam::{Mat4, Vec3};
use glow::HasContext;

use crate::{
    draw::{ChunkBuffers, Drawn, Program, vertex_array},
    mesh::{Instance, Plant, Vertex},
};

/// All models, one after another. [`Plant::model`] is the place in `ranges`.
#[derive(Clone, Default)]
pub struct Library {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// First index and number of indices per model.
    pub ranges: Vec<(u32, u32)>,
    /// No model reaches farther than this from its foot, in metres before scaling.
    pub tallest: f32,
}

/// Draws all visible plants of a model at once.
pub(crate) struct Plants {
    program: Program,
    array: glow::VertexArray,
    /// Vertices and indices of the models.
    models: [glow::Buffer; 2],
    instances: glow::Buffer,
    /// First index and number of indices per model.
    ranges: Vec<(u32, u32)>,
    tallest: f32,
    /// Reused between frames.
    visible: RefCell<Vec<Instance>>,
}

impl Plants {
    /// Shows nothing until it gets models.
    pub unsafe fn new(gl: &glow::Context, header: &str) -> Result<Self, String> {
        unsafe {
            let program = Program::new(gl, header)?;
            let (array, vertices) = vertex_array(gl)?;
            let indices = gl.create_buffer()?;
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(indices));
            for i in 3..6 {
                gl.enable_vertex_attrib_array(i);
                gl.vertex_attrib_divisor(i, 1);
            }
            gl.bind_vertex_array(None);
            Ok(Self {
                program,
                array,
                models: [vertices, indices],
                instances: gl.create_buffer()?,
                ranges: Vec::new(),
                tallest: 0.0,
                visible: RefCell::default(),
            })
        }
    }

    pub unsafe fn upload(&mut self, gl: &glow::Context, library: Library) {
        unsafe { upload(gl, self.array, self.models, &library) };
        self.ranges = library.ranges;
        self.tallest = library.tallest;
    }

    pub fn tallest(&self) -> f32 {
        self.tallest
    }

    /// Draw the plants of chunks, given with their origins, in a root of `size`.
    pub unsafe fn draw(
        &self,
        gl: &glow::Context,
        matrix: Mat4,
        space: (f64, bool),
        holes: &[f32],
        chunks: &[(&ChunkBuffers, Vec3)],
    ) -> Drawn {
        let models = self.ranges.len();
        let known = |plant: &&Plant| (plant.model as usize) < models;
        let mut starts = vec![0; models + 1];
        for (chunk, _) in chunks {
            for plant in chunk.plants.iter().filter(known) {
                starts[plant.model as usize + 1] += 1;
            }
        }
        for i in 0..models {
            starts[i + 1] += starts[i];
        }
        let mut drawn = Drawn {
            plants: starts[models],
            ..Drawn::default()
        };
        if drawn.plants == 0 {
            return drawn;
        }
        let mut visible = self.visible.borrow_mut();
        visible.resize(drawn.plants, Instance::zeroed());
        let mut next = starts.clone();
        for (chunk, origin) in chunks {
            for plant in chunk.plants.iter().filter(known) {
                let slot = &mut next[plant.model as usize];
                let position = Vec3::from_array(plant.instance.position) + *origin;
                visible[*slot] = Instance {
                    position: position.to_array(),
                    ..plant.instance
                };
                *slot += 1;
            }
        }
        // SAFETY: the instance ranges lie within the uploaded data.
        unsafe {
            self.program.start(gl, matrix, Some(space));
            gl.uniform_4_f32_slice(self.program.holes.as_ref(), holes);
            // Leaves and blades show both sides.
            gl.disable(glow::CULL_FACE);
            gl.bind_vertex_array(Some(self.array));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.instances));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                bytemuck::cast_slice(&visible),
                glow::STREAM_DRAW,
            );
            let stride = size_of::<Instance>() as i32;
            for (model, &(first, count)) in self.ranges.iter().enumerate() {
                let instances = starts[model + 1] - starts[model];
                if instances == 0 {
                    continue;
                }
                let at = starts[model] as i32 * stride;
                gl.vertex_attrib_pointer_f32(3, 3, glow::FLOAT, false, stride, at);
                gl.vertex_attrib_pointer_f32(4, 4, glow::FLOAT, false, stride, at + 12);
                gl.vertex_attrib_pointer_f32(5, 4, glow::UNSIGNED_BYTE, true, stride, at + 28);
                gl.draw_elements_instanced(
                    glow::TRIANGLES,
                    count as i32,
                    glow::UNSIGNED_INT,
                    first as i32 * 4,
                    instances as i32,
                );
                drawn.triangles += instances * count as usize / 3;
            }
        }
        drawn
    }
}

/// Give a vertex array its models.
unsafe fn upload(
    gl: &glow::Context,
    array: glow::VertexArray,
    [vertices, indices]: [glow::Buffer; 2],
    library: &Library,
) {
    // SAFETY: the slices outlive the calls, which copy them.
    unsafe {
        gl.bind_vertex_array(Some(array));
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(vertices));
        let bytes = bytemuck::cast_slice(&library.vertices);
        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STATIC_DRAW);
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(indices));
        let bytes = bytemuck::cast_slice(&library.indices);
        gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, bytes, glow::STATIC_DRAW);
        gl.bind_vertex_array(None);
    }
}

/// A model anywhere, at any turn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Loose {
    /// Its place in [`Library::ranges`].
    pub model: usize,
    pub middle: [f32; 3],
    /// A quaternion: x, y, z and w.
    pub turn: [f32; 4],
    /// How much larger it is along its own axes. 1 is as made.
    pub size: [f32; 3],
    /// 1 where what glows is dark: vertices with an alpha of 0.
    pub dark: f32,
}

/// Draws all things of a model at once.
pub(crate) struct Things {
    program: Program,
    array: glow::VertexArray,
    models: [glow::Buffer; 2],
    instances: glow::Buffer,
    ranges: Vec<(u32, u32)>,
    /// How many of each model, one after another in `instances`.
    counts: Vec<usize>,
}

/// Of a middle, a turn, a size and how dark it is.
const NUMBERS: usize = 11;

impl Things {
    pub unsafe fn new(gl: &glow::Context, header: &str) -> Result<Self, String> {
        unsafe {
            let program = Program::new(gl, header)?;
            let (array, vertices) = vertex_array(gl)?;
            let indices = gl.create_buffer()?;
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(indices));
            for i in 3..6 {
                gl.enable_vertex_attrib_array(i);
                gl.vertex_attrib_divisor(i, 1);
            }
            gl.bind_vertex_array(None);
            Ok(Self {
                program,
                array,
                models: [vertices, indices],
                instances: gl.create_buffer()?,
                ranges: Vec::new(),
                counts: Vec::new(),
            })
        }
    }

    pub unsafe fn upload(&mut self, gl: &glow::Context, library: Library) {
        unsafe { upload(gl, self.array, self.models, &library) };
        self.ranges = library.ranges;
    }

    pub unsafe fn place(&mut self, gl: &glow::Context, things: &[Loose]) {
        self.counts = vec![0; self.ranges.len()];
        let mut numbers: Vec<[f32; NUMBERS]> = Vec::with_capacity(things.len());
        for (model, count) in self.counts.iter_mut().enumerate() {
            for thing in things.iter().filter(|t| t.model == model) {
                let ([a, b, c], [x, y, z, w]) = (thing.middle, thing.turn);
                let [u, v, t] = thing.size;
                numbers.push([a, b, c, x, y, z, w, u, v, t, thing.dark]);
                *count += 1;
            }
        }
        if numbers.is_empty() {
            return;
        }
        // SAFETY: the slice outlives the call, which copies it.
        unsafe {
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.instances));
            let bytes = bytemuck::cast_slice(&numbers);
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STREAM_DRAW);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.counts.iter().all(|c| *c == 0)
    }

    /// Draw them all, around a place, in a root of a size. Gives the number of triangles.
    pub unsafe fn draw(
        &self,
        gl: &glow::Context,
        matrix: Mat4,
        space: (f64, bool),
        around: Vec3,
    ) -> usize {
        let stride = (NUMBERS * size_of::<f32>()) as i32;
        let (mut first_thing, mut triangles) = (0, 0);
        // SAFETY: the instance ranges lie within the uploaded data.
        unsafe {
            self.program.start(gl, matrix, Some(space));
            let [x, y, z] = around.to_array();
            gl.uniform_4_f32(self.program.placement.as_ref(), x, y, z, 1.0);
            gl.enable(glow::CULL_FACE);
            gl.bind_vertex_array(Some(self.array));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.instances));
            for (&(first, count), &things) in self.ranges.iter().zip(&self.counts) {
                if things == 0 {
                    continue;
                }
                let at = first_thing * stride;
                gl.vertex_attrib_pointer_f32(3, 3, glow::FLOAT, false, stride, at);
                gl.vertex_attrib_pointer_f32(4, 4, glow::FLOAT, false, stride, at + 12);
                gl.vertex_attrib_pointer_f32(5, 4, glow::FLOAT, false, stride, at + 28);
                gl.draw_elements_instanced(
                    glow::TRIANGLES,
                    count as i32,
                    glow::UNSIGNED_INT,
                    first as i32 * 4,
                    things as i32,
                );
                first_thing += things as i32;
                triangles += things * count as usize / 3;
            }
        }
        triangles
    }
}
