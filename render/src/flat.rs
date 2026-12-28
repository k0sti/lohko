//! Triangles over the picture, for text and all else that is flat.

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use glow::HasContext;

use crate::panel::{Panel, Panels};

const VERTEX: &str = "
layout(location = 0) in vec2 at;
layout(location = 1) in vec2 uv;
layout(location = 2) in vec4 colour;
uniform vec2 room;
out vec2 v_uv;
out vec4 v_colour;
void main() {
    gl_Position = vec4(at.x / room.x * 2.0 - 1.0, 1.0 - at.y / room.y * 2.0, 0.0, 1.0);
    v_uv = uv;
    v_colour = colour;
}";
const FRAGMENT: &str = "
in vec2 v_uv;
in vec4 v_colour;
uniform sampler2D picture;
out vec4 colour;
void main() { colour = v_colour * texture(picture, v_uv); }";

/// A corner. Colours have their alpha worked in.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Corner {
    /// From the upper left of the screen, in points.
    pub at: [f32; 2],
    pub uv: [f32; 2],
    pub colour: [u8; 4],
}

/// Triangles with one picture.
pub struct Sheet<'a> {
    pub picture: u64,
    /// Left, top, width and height of what can be seen of it, in pixels.
    pub clip: [i32; 4],
    pub corners: &'a [Corner],
    pub indices: &'a [u32],
}

/// What is drawn, one after another.
pub enum Layer<'a> {
    Sheet(Sheet<'a>),
    /// And what can be seen of it, as of a sheet.
    Panel(Panel, [i32; 4]),
}

/// Pixels as red, green, blue and alpha, rows from the top.
pub struct Pixels<'a> {
    pub size: [usize; 2],
    pub rows: &'a [u8],
    /// Where they go in a picture that is there. None makes a new one of this size.
    pub at: Option<[usize; 2]>,
}

pub struct Flat {
    program: glow::Program,
    room: Option<glow::UniformLocation>,
    array: glow::VertexArray,
    corners: glow::Buffer,
    pictures: HashMap<u64, glow::Texture>,
    /// Made when the first is to be drawn. Without them, boxes are flat.
    panels: Option<Result<Panels, String>>,
}

fn header(gl: &glow::Context) -> &'static str {
    if gl.version().is_embedded {
        "#version 300 es\nprecision highp float;\n"
    } else {
        "#version 330 core\n"
    }
}

impl Flat {
    /// The context must be current, now and in every later call.
    pub fn new(gl: &glow::Context) -> Result<Self, String> {
        let header = header(gl);
        // SAFETY: plain GL calls on a current context. The attributes are those of `Corner`.
        unsafe {
            let program = gl.create_program()?;
            for (kind, text) in [
                (glow::VERTEX_SHADER, VERTEX),
                (glow::FRAGMENT_SHADER, FRAGMENT),
            ] {
                let shader = gl.create_shader(kind)?;
                gl.shader_source(shader, &format!("{header}{text}"));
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
            let array = gl.create_vertex_array()?;
            let (corners, indices) = (gl.create_buffer()?, gl.create_buffer()?);
            gl.bind_vertex_array(Some(array));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(corners));
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(indices));
            let wide = size_of::<Corner>() as i32;
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, wide, 0);
            gl.vertex_attrib_pointer_f32(1, 2, glow::FLOAT, false, wide, 8);
            gl.vertex_attrib_pointer_f32(2, 4, glow::UNSIGNED_BYTE, true, wide, 16);
            (0..3).for_each(|i| gl.enable_vertex_attrib_array(i));
            gl.bind_vertex_array(None);
            Ok(Self {
                room: gl.get_uniform_location(program, "room"),
                program,
                array,
                corners,
                pictures: HashMap::new(),
                panels: None,
            })
        }
    }

    pub fn has(&self, picture: u64) -> bool {
        self.pictures.contains_key(&picture)
    }

    /// Forgets all pictures but those that `stays` names.
    pub fn keep(&mut self, gl: &glow::Context, stays: impl Fn(u64) -> bool) {
        for (_, texture) in self.pictures.extract_if(|number, _| !stays(*number)) {
            // SAFETY: it is ours, and no longer used.
            unsafe { gl.delete_texture(texture) }
        }
    }

    pub fn set(&mut self, gl: &glow::Context, picture: u64, pixels: &Pixels) {
        let [width, height] = pixels.size.map(|n| n as i32);
        assert_eq!(pixels.rows.len(), pixels.size[0] * pixels.size[1] * 4);
        // SAFETY: there are as many pixels as the size says.
        unsafe {
            gl.active_texture(glow::TEXTURE0);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            let known = self.pictures.get(&picture).copied();
            if let (Some([x, y]), Some(texture)) = (pixels.at, known) {
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                gl.tex_sub_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    x as i32,
                    y as i32,
                    width,
                    height,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(pixels.rows)),
                );
            } else {
                let Some(texture) = known.or_else(|| gl.create_texture().ok()) else {
                    return;
                };
                self.pictures.insert(picture, texture);
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                for (name, value) in [
                    (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                    (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                    (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                    (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                ] {
                    gl.tex_parameter_i32(glow::TEXTURE_2D, name, value as i32);
                }
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    width,
                    height,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(pixels.rows)),
                );
            }
            gl.bind_texture(glow::TEXTURE_2D, None);
        }
    }

    /// Over what is there, on a screen of `size` pixels with `sharp` of them in a point.
    pub fn draw(&mut self, gl: &glow::Context, all: &[Layer], size: (i32, i32), sharp: f32) {
        // Where panels are, from the lower left.
        let parts = all.iter().filter_map(|layer| match layer {
            Layer::Panel(panel, [left, top, wide, high]) if *wide > 0 && *high > 0 => {
                let [x, y, w, h] = panel.rect.map(|v| v * sharp);
                let (right, foot) = ((x + w).ceil() as i32, (y + h).ceil() as i32);
                Some([
                    (x as i32).max(*left),
                    size.1 - foot.min(top + high),
                    right.min(left + wide),
                    size.1 - (y as i32).max(*top),
                ])
            }
            _ => None,
        });
        let part = parts.reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        });
        let glass = part.and_then(|part| {
            let made = || Panels::new(gl, header(gl));
            let panels = self.panels.get_or_insert_with(made).as_mut().ok()?;
            panels.look(gl, size, part);
            Some(&*panels)
        });
        // SAFETY: the slices outlive the calls, which copy them, and indices stay within them.
        unsafe {
            gl.viewport(0, 0, size.0, size.1);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.enable(glow::SCISSOR_TEST);
            gl.enable(glow::BLEND);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            let room = (size.0 as f32 / sharp, size.1 as f32 / sharp);
            gl.active_texture(glow::TEXTURE0);
            let mut ready = false;
            for layer in all {
                let sheet = match layer {
                    Layer::Sheet(sheet) => sheet,
                    Layer::Panel(panel, [left, top, width, height]) => {
                        if let Some(panels) = glass
                            && *width > 0
                            && *height > 0
                        {
                            gl.scissor(*left, size.1 - top - height, *width, *height);
                            panels.draw(gl, panel, room, sharp);
                            ready = false;
                        }
                        continue;
                    }
                };
                if !ready {
                    gl.use_program(Some(self.program));
                    gl.uniform_2_f32(self.room.as_ref(), room.0, room.1);
                    gl.bind_vertex_array(Some(self.array));
                    gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.corners));
                    ready = true;
                }
                let Some(texture) = self.pictures.get(&sheet.picture) else {
                    continue;
                };
                let [left, top, width, height] = sheet.clip;
                if width <= 0 || height <= 0 {
                    continue;
                }
                gl.scissor(left, size.1 - top - height, width, height);
                gl.bind_texture(glow::TEXTURE_2D, Some(*texture));
                let corners = bytemuck::cast_slice(sheet.corners);
                gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, corners, glow::STREAM_DRAW);
                let indices = bytemuck::cast_slice(sheet.indices);
                gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, indices, glow::STREAM_DRAW);
                gl.draw_elements(
                    glow::TRIANGLES,
                    sheet.indices.len() as i32,
                    glow::UNSIGNED_INT,
                    0,
                );
            }
            gl.bind_vertex_array(None);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.disable(glow::BLEND);
            gl.disable(glow::SCISSOR_TEST);
        }
    }
}
