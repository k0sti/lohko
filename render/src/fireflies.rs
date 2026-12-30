//! A few lights above warm grass and reeds. The plants already give their places and turns.

use glow::HasContext;

use crate::{air::Sight, shader};

const VERTEX: &str = "
layout(location = 3) in vec3 foot;
layout(location = 4) in vec4 shape;
layout(location = 5) in vec4 leaves;
uniform mat4 view_projection;
uniform vec3 viewer;
uniform vec4 time_size; // seconds, dusk, and the size of one pixel in clip space
uniform float log_depth;
out vec2 at;
out float light;
void main() {
    gl_Position = vec4(2., 2., 2., 1.);
    // The turn of each blade is random and fixed, even when the eye changes origin.
    float seed = fract(shape.z * 57.31 + shape.w * 91.73);
    if (leaves.a < 1.0 || seed > 0.045 || distance(foot, viewer) > 20.0) return;
    float phase = seed * 1200.0;
    float t = time_size.x * (0.7 + seed * 14.0) + phase;
    vec3 p = foot + vec3(0.57 * sin(t), 1.05 + 0.46 * sin(t * 1.4), 0.5 * cos(0.82 * t));
    vec4 clip = view_projection * vec4(p, 1.);
    float d = clip.w;
    if (d < 0.5) return;
    light = time_size.y * smoothstep(0.5, 2., d) * (1.0 - smoothstep(12., 20., distance(p, viewer)));
    light *= smoothstep(-0.55, 0.95, sin(t * 1.8 + phase));
    at = vec2(gl_VertexID & 1, gl_VertexID >> 1) * 2.0 - 1.0;
    clip.xy += at * time_size.zw * clamp(58.0 / d, 4.0, 14.0) * d;
    if (log_depth > 0.0) clip.z = (log2(1.0 + d) * log_depth - 1.0) * d;
    gl_Position = clip;
}";

const FRAGMENT: &str = "
in vec2 at;
in float light;
out vec4 fragment;
void main() {
    float r = dot(at, at);
    float bright = exp(-85.0 * r) + 0.24 * exp(-4.5 * r);
    fragment = vec4(vec3(0.9, 1.0, 0.28) * bright * light, 0.0);
}";

pub(crate) struct Fireflies(glow::Program);

impl Fireflies {
    pub unsafe fn new(gl: &glow::Context, header: &str) -> Result<Self, String> {
        unsafe { shader(gl, header, VERTEX, FRAGMENT).map(Self) }
    }

    pub unsafe fn draw(
        &self,
        gl: &glow::Context,
        sight: &Sight,
        count: usize,
        array: glow::VertexArray,
        instances: glow::Buffer,
    ) {
        let lit = sight.lit;
        let seconds = lit.waves[3];
        let Some(air) = &lit.air else { return };
        if !lit.effects.fireflies
            || seconds == 0.0
            || count == 0
            || air.sun.y >= 0.10
            || air.rain.is_some()
            || air.gloom > 0.45
        {
            return;
        }
        let dusk = ((0.1 - air.sun.y) * 6.).min(1.);
        let (w, h) = sight.size;
        let uniform = |name| unsafe { gl.get_uniform_location(self.0, name) };
        unsafe {
            gl.use_program(Some(self.0));
            gl.uniform_matrix_4_f32_slice(
                uniform("view_projection").as_ref(),
                false,
                sight.matrix.as_ref(),
            );
            gl.uniform_3_f32_slice(uniform("viewer").as_ref(), &sight.viewer.to_array());
            gl.uniform_4_f32(
                uniform("time_size").as_ref(),
                seconds,
                dusk,
                2. / w as f32,
                2. / h as f32,
            );
            gl.uniform_1_f32(uniform("log_depth").as_ref(), sight.log_depth);
            gl.bind_vertex_array(Some(array));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(instances));
            let stride = size_of::<crate::mesh::Instance>() as i32;
            gl.vertex_attrib_pointer_f32(3, 3, glow::FLOAT, false, stride, 0);
            gl.vertex_attrib_pointer_f32(4, 4, glow::FLOAT, false, stride, 12);
            gl.vertex_attrib_pointer_f32(5, 4, glow::UNSIGNED_BYTE, true, stride, 28);
            gl.enable(glow::BLEND);
            gl.blend_func(glow::ONE, glow::ONE);
            gl.depth_mask(false);
            gl.draw_arrays_instanced(glow::TRIANGLE_STRIP, 0, 4, count as i32);
            gl.depth_mask(true);
            gl.disable(glow::BLEND);
        }
    }
}
