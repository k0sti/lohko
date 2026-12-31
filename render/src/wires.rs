//! Thin lines in the world, of the same width near and far. What is behind or inside something is
//! seen through it, faint and grey.

use glam::Vec3;
use glow::HasContext;

use crate::{
    draw::{Pass, depth},
    light::Sky,
    shader,
};

/// From one place to another, which count from the eye.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wire {
    pub from: Vec3,
    pub to: Vec3,
    /// In pixels.
    pub width: f32,
    /// Alpha isn't worked in.
    pub colour: [f32; 4],
    /// How much of it is left where something covers it.
    pub through: f32,
}

const VERTEX: &str = "
layout(location=0) in vec2 corner; // along and across
layout(location=1) in vec4 from;
layout(location=2) in vec4 to;
layout(location=3) in vec4 paint;
uniform mat4 view;
uniform vec2 pixels;
uniform float covered;
out float across; // times w, as it is to be even on the screen
flat out float half_width;
flat out vec4 tint;

void main() {
    vec4 a = view * vec4(from.xyz, 1.0);
    vec4 b = view * vec4(to.xyz, 1.0);
    const float NEAR = 0.05;
    if (a.w < NEAR && b.w < NEAR) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        return;
    }
    if (a.w < NEAR) a = mix(b, a, (b.w - NEAR) / (b.w - a.w));
    if (b.w < NEAR) b = mix(a, b, (a.w - NEAR) / (a.w - b.w));
    vec2 way = (b.xy / b.w - a.xy / a.w) * pixels;
    way = length(way) > 0.001 ? normalize(way) : vec2(1.0, 0.0);
    gl_Position = corner.x > 0.5 ? b : a;
    half_width = 0.5 * from.w;
    float wide = half_width + 0.75;
    across = corner.y * wide * gl_Position.w;
    gl_Position.xy += vec2(-way.y, way.x) * corner.y * wide * 2.0 / pixels * gl_Position.w;
    float grey = dot(paint.rgb, vec3(0.3, 0.6, 0.1));
    tint = paint;
    if (covered > 0.5) {
        tint.rgb = mix(vec3(0.72 * grey), paint.rgb, 0.1);
        tint.a *= to.w;
    } else {
        tint.rgb = clamp(mix(vec3(grey), paint.rgb, 1.5), 0.0, 1.0);
    }
}";

const FRAGMENT: &str = "
in float across;
flat in float half_width;
flat in vec4 tint;
uniform float log_depth;
out vec4 fragment;
void main() {
    float side = abs(across * gl_FragCoord.w);
    float a = clamp(half_width + 0.5 - side, 0.0, 1.0) * min(1.0, 2.0 * half_width);
    if (a <= 0.0) discard;
    fragment = vec4(tint.rgb, tint.a * a);
    // Long lines need their depth at each pixel. A little nearer, so that the edges of what is
    // built don't flicker.
    float metres = 0.997 / gl_FragCoord.w - 0.004;
    gl_FragDepth = log_depth > 0.0 ? log2(1.0 + max(metres, 0.0)) * (0.5 * log_depth)
                                   : gl_FragCoord.z - 0.00001;
}";

/// What draws them.
pub(crate) struct Wires {
    program: glow::Program,
    uniforms: [Option<glow::UniformLocation>; 4],
    array: glow::VertexArray,
    buffer: glow::Buffer,
}

impl Wires {
    pub(crate) unsafe fn new(gl: &glow::Context, header: &str) -> Result<Self, String> {
        unsafe {
            let program = shader(gl, header, VERTEX, FRAGMENT)?;
            let uniforms = ["view", "pixels", "covered", "log_depth"]
                .map(|name| gl.get_uniform_location(program, name));
            let array = gl.create_vertex_array()?;
            gl.bind_vertex_array(Some(array));
            let quad = [
                [0.0f32, -1.0],
                [1.0, -1.0],
                [1.0, 1.0],
                [0.0, -1.0],
                [1.0, 1.0],
                [0.0, 1.0],
            ];
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(gl.create_buffer()?));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                bytemuck::cast_slice(&quad),
                glow::STATIC_DRAW,
            );
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 0, 0);
            let buffer = gl.create_buffer()?;
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
            for i in 1..=3 {
                gl.enable_vertex_attrib_array(i);
                gl.vertex_attrib_pointer_f32(i, 4, glow::FLOAT, false, 48, (i as i32 - 1) * 16);
                gl.vertex_attrib_divisor(i, 1);
            }
            gl.bind_vertex_array(None);
            Ok(Self {
                program,
                uniforms,
                array,
                buffer,
            })
        }
    }

    pub(crate) unsafe fn draw(
        &self,
        gl: &glow::Context,
        pass: &Pass,
        [_, _, width, height]: [i32; 4],
        sky: &Sky,
        wires: &[Wire],
    ) {
        if wires.is_empty() || width <= 0 || height <= 0 {
            return;
        }
        let all: Vec<[[f32; 4]; 3]> = wires
            .iter()
            .map(|w| {
                [
                    w.from.extend(w.width).to_array(),
                    w.to.extend(w.through).to_array(),
                    w.colour,
                ]
            })
            .collect();
        let space = pass.chunks.as_ref().map(|c| (c.size, c.haze));
        let (_, log_depth) = depth(space, sky.fog, sky.air.is_some());
        unsafe {
            let u = |i: usize| self.uniforms[i].as_ref();
            gl.use_program(Some(self.program));
            gl.uniform_matrix_4_f32_slice(u(0), false, &pass.view_projection.to_cols_array());
            gl.uniform_2_f32(u(1), width as f32, height as f32);
            gl.uniform_1_f32(u(3), log_depth);
            gl.bind_vertex_array(Some(self.array));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.buffer));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                bytemuck::cast_slice(&all),
                glow::STREAM_DRAW,
            );
            gl.disable(glow::CULL_FACE);
            gl.enable(glow::DEPTH_TEST);
            gl.depth_mask(false);
            gl.enable(glow::BLEND);
            gl.blend_func_separate(
                glow::SRC_ALPHA,
                glow::ONE_MINUS_SRC_ALPHA,
                glow::ZERO,
                glow::ONE,
            );
            for (covered, test) in [(1.0, glow::GREATER), (0.0, glow::LEQUAL)] {
                gl.uniform_1_f32(u(2), covered);
                gl.depth_func(test);
                gl.draw_arrays_instanced(glow::TRIANGLES, 0, 6, all.len() as i32);
            }
            gl.disable(glow::BLEND);
            gl.bind_vertex_array(None);
            gl.enable(glow::CULL_FACE);
            gl.depth_mask(true);
        }
    }
}
