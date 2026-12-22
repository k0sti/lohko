//! The renderer, on the GL subset shared by OpenGL 3.3 and WebGL2.

use glam::Mat4;
use glow::HasContext;

use crate::mesh::{Mesh, Vertex};

const VERTEX: &str = "
layout(location = 0) in vec3 position;
layout(location = 1) in vec4 normal;
layout(location = 2) in vec4 color;
uniform mat4 view_projection;
out vec3 v_color;
void main() {
    gl_Position = view_projection * vec4(position, 1.0);
    vec3 n = normal.xyz;
    float sun = max(dot(n, normalize(vec3(0.5, 0.8, 0.3))), 0.0);
    float light = dot(n, n) < 0.01 ? 1.0 : 0.42 + 0.12 * n.y + 0.55 * sun;
    v_color = color.rgb * light;
}";

const FRAGMENT: &str = "
in vec3 v_color;
out vec4 fragment;
void main() { fragment = vec4(v_color, 1.0); }";

pub struct Renderer {
    gl: glow::Context,
    program: glow::Program,
    view_projection: Option<glow::UniformLocation>,
    triangles: (glow::VertexArray, glow::Buffer),
    indices: glow::Buffer,
    lines: (glow::VertexArray, glow::Buffer),
    index_count: i32,
    line_count: i32,
    offscreen: Option<Offscreen>,
}

struct Offscreen {
    size: (i32, i32),
    framebuffer: glow::Framebuffer,
    buffers: [glow::Renderbuffer; 2],
}

impl Renderer {
    /// The context must be current, now and in every later call.
    pub fn new(gl: glow::Context) -> Result<Self, String> {
        let header = if gl.version().is_embedded {
            "#version 300 es\nprecision highp float;\n"
        } else {
            "#version 330 core\n"
        };
        // SAFETY: plain GL calls on a current context; buffers match the
        // attribute layout of `Vertex`.
        unsafe {
            let program = gl.create_program()?;
            for (kind, source) in [
                (glow::VERTEX_SHADER, VERTEX),
                (glow::FRAGMENT_SHADER, FRAGMENT),
            ] {
                let shader = gl.create_shader(kind)?;
                gl.shader_source(shader, &format!("{header}{source}"));
                gl.compile_shader(shader);
                if !gl.get_shader_compile_status(shader) {
                    return Err(gl.get_shader_info_log(shader));
                }
                gl.attach_shader(program, shader);
                gl.delete_shader(shader);
            }
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                return Err(gl.get_program_info_log(program));
            }
            let triangles = vertex_array(&gl)?;
            let indices = gl.create_buffer()?;
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(indices));
            let lines = vertex_array(&gl)?;
            gl.bind_vertex_array(None);
            Ok(Self {
                view_projection: gl.get_uniform_location(program, "view_projection"),
                gl,
                program,
                triangles,
                indices,
                lines,
                index_count: 0,
                line_count: 0,
                offscreen: None,
            })
        }
    }

    pub fn description(&self) -> String {
        // SAFETY: simple query.
        unsafe {
            let get = |name| self.gl.get_parameter_string(name);
            format!("{} | {}", get(glow::RENDERER), get(glow::VERSION))
        }
    }

    pub fn upload(&mut self, mesh: &Mesh) {
        let gl = &self.gl;
        // SAFETY: the slices outlive the calls, which copy them.
        unsafe {
            gl.bind_vertex_array(Some(self.triangles.0));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.triangles.1));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                bytemuck::cast_slice(&mesh.vertices),
                glow::DYNAMIC_DRAW,
            );
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.indices));
            gl.buffer_data_u8_slice(
                glow::ELEMENT_ARRAY_BUFFER,
                bytemuck::cast_slice(&mesh.indices),
                glow::DYNAMIC_DRAW,
            );
            gl.bind_vertex_array(None);
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.lines.1));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                bytemuck::cast_slice(&mesh.lines),
                glow::DYNAMIC_DRAW,
            );
        }
        self.index_count = mesh.indices.len() as i32;
        self.line_count = mesh.lines.len() as i32;
    }

    /// Draw to the bound framebuffer.
    pub fn draw(&self, view_projection: Mat4, (width, height): (i32, i32)) {
        let gl = &self.gl;
        // SAFETY: counts match the uploaded buffers.
        unsafe {
            gl.viewport(0, 0, width, height);
            gl.clear_color(0.70, 0.79, 0.88, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
            gl.enable(glow::DEPTH_TEST);
            gl.depth_func(glow::LEQUAL);
            gl.enable(glow::CULL_FACE);
            gl.use_program(Some(self.program));
            gl.uniform_matrix_4_f32_slice(
                self.view_projection.as_ref(),
                false,
                view_projection.as_ref(),
            );
            gl.bind_vertex_array(Some(self.triangles.0));
            gl.draw_elements(glow::TRIANGLES, self.index_count, glow::UNSIGNED_INT, 0);
            if self.line_count > 0 {
                gl.bind_vertex_array(Some(self.lines.0));
                gl.draw_arrays(glow::LINES, 0, self.line_count);
            }
            gl.bind_vertex_array(None);
        }
    }

    /// Draw to an offscreen target and wait for the GPU. Reading a pixel back
    /// is the only wait that WebGL honours.
    pub fn draw_and_wait(&mut self, view_projection: Mat4, size: (i32, i32)) -> Result<(), String> {
        self.offscreen(view_projection, size, (1, 1)).map(drop)
    }

    /// Draw offscreen and return RGBA rows, top first.
    pub fn draw_pixels(
        &mut self,
        view_projection: Mat4,
        size: (i32, i32),
    ) -> Result<Vec<u8>, String> {
        let pixels = self.offscreen(view_projection, size, size)?;
        Ok(pixels
            .chunks(size.0 as usize * 4)
            .rev()
            .flatten()
            .copied()
            .collect())
    }

    fn offscreen(
        &mut self,
        view_projection: Mat4,
        size: (i32, i32),
        read: (i32, i32),
    ) -> Result<Vec<u8>, String> {
        if self.offscreen.as_ref().is_none_or(|o| o.size != size) {
            self.free_offscreen();
            self.offscreen = Some(self.new_offscreen(size)?);
        }
        let mut pixels = vec![0; (read.0 * read.1 * 4) as usize];
        // SAFETY: `pixels` holds exactly the area read.
        unsafe {
            self.gl.bind_framebuffer(
                glow::FRAMEBUFFER,
                self.offscreen.as_ref().map(|o| o.framebuffer),
            );
            self.draw(view_projection, size);
            self.gl.read_pixels(
                0,
                0,
                read.0,
                read.1,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut pixels)),
            );
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
        Ok(pixels)
    }

    fn new_offscreen(&self, size: (i32, i32)) -> Result<Offscreen, String> {
        let gl = &self.gl;
        // SAFETY: plain object creation.
        unsafe {
            let framebuffer = gl.create_framebuffer()?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
            let buffers = [gl.create_renderbuffer()?, gl.create_renderbuffer()?];
            for (buffer, format, attachment) in [
                (buffers[0], glow::RGBA8, glow::COLOR_ATTACHMENT0),
                (buffers[1], glow::DEPTH_COMPONENT24, glow::DEPTH_ATTACHMENT),
            ] {
                gl.bind_renderbuffer(glow::RENDERBUFFER, Some(buffer));
                gl.renderbuffer_storage(glow::RENDERBUFFER, format, size.0, size.1);
                gl.framebuffer_renderbuffer(
                    glow::FRAMEBUFFER,
                    attachment,
                    glow::RENDERBUFFER,
                    Some(buffer),
                );
            }
            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            if status != glow::FRAMEBUFFER_COMPLETE {
                return Err(format!("incomplete framebuffer: {status:#x}"));
            }
            Ok(Offscreen {
                size,
                framebuffer,
                buffers,
            })
        }
    }

    fn free_offscreen(&mut self) {
        if let Some(old) = self.offscreen.take() {
            // SAFETY: the objects are ours and no longer used.
            unsafe {
                self.gl.delete_framebuffer(old.framebuffer);
                for buffer in old.buffers {
                    self.gl.delete_renderbuffer(buffer);
                }
            }
        }
    }
}

unsafe fn vertex_array(gl: &glow::Context) -> Result<(glow::VertexArray, glow::Buffer), String> {
    unsafe {
        let array = gl.create_vertex_array()?;
        let buffer = gl.create_buffer()?;
        gl.bind_vertex_array(Some(array));
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
        let stride = size_of::<Vertex>() as i32;
        gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, stride, 0);
        gl.vertex_attrib_pointer_f32(1, 4, glow::BYTE, true, stride, 12);
        gl.vertex_attrib_pointer_f32(2, 4, glow::UNSIGNED_BYTE, true, stride, 16);
        (0..3).for_each(|i| gl.enable_vertex_attrib_array(i));
        Ok((array, buffer))
    }
}
