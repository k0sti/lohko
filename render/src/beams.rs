//! A few sheets of light down the length of each cone. Depth hides the parts
//! behind the ground, people and walls, even when the eye is inside the cone.
use glow::HasContext;

use crate::{air::Sight, light::LAMPS, shader};

const VERTEX: &str = "
uniform mat4 view;
uniform vec3 eye;
uniform float depth;
uniform vec4 start[LAMPS];
uniform vec4 aim[LAMPS];
uniform vec4 light[LAMPS];
out vec3 at;
flat out vec3 colour;
void main() {
    int i = gl_InstanceID;
    vec3 along = aim[i].xyz;
    vec3 way = eye - start[i].xyz;
    vec3 across = cross(way, along);
    if (dot(across, across) < 1e-6) across = cross(along, abs(along.y) < 0.9 ? vec3(0,1,0) : vec3(1,0,0));
    across = normalize(across);
    float slice = float(gl_VertexID / 48 - 2) * 0.32;
    int k = gl_VertexID % 6;
    float side = k == 1 || k == 2 || k == 4 ? 1.0 : -1.0;
    // Short steps keep log depth close to the ground.
    float t = (float(gl_VertexID / 6 % 8) + (k == 2 || k >= 4 ? 1.0 : 0.0)) / 8.0;
    float reach = inversesqrt(start[i].w);
    float width = tan(min(acos(aim[i].w), 0.56));
    float d = t * reach * 0.75;
    vec3 offset = across * side + cross(along, across) * slice;
    float radius = 0.095 + width * d;
    vec3 p = start[i].xyz + d * along + radius * offset;
    gl_Position = view * vec4(p, 1.0);
    if (depth > 0.0) gl_Position.z = (log2(1.0 + max(gl_Position.w, 0.0)) * depth - 1.0) * gl_Position.w;
    at = vec3(side * radius, t, radius);
    colour = light[i].rgb * (1.0 - 1.7 * slice * slice);
}";

const FRAGMENT: &str = "
in vec3 at;
flat in vec3 colour;
uniform float strength;
out vec4 fragment;
void main() {
    float side = at.x / at.z;
    float edge = 1.0 - side * side;
    float far = 1.0 - at.y;
    fragment = vec4(colour * (strength * edge * edge * far * far), 0.0);
}";

pub(crate) struct Beams {
    program: glow::Program,
    array: glow::VertexArray,
    places: [Option<glow::UniformLocation>; 7],
}

impl Beams {
    pub unsafe fn new(gl: &glow::Context, header: &str) -> Result<Self, String> {
        unsafe {
            let program = shader(
                gl,
                &format!("{header}#define LAMPS {LAMPS}\n"),
                VERTEX,
                FRAGMENT,
            )?;
            let places = ["view", "eye", "depth", "start", "aim", "light", "strength"]
                .map(|s| gl.get_uniform_location(program, s));
            Ok(Self {
                program,
                array: gl.create_vertex_array()?,
                places,
            })
        }
    }

    pub unsafe fn draw(&self, gl: &glow::Context, sight: &Sight, fade: f32) {
        let lit = sight.lit;
        let lamps = &lit.lamps;
        let night = lit.air.as_ref().map_or(0., |a| {
            ((0.2 - a.sun.y) * 6.)
                .clamp(0., 1.)
                .max(a.rain.map_or(0., |r| r.amount))
        });
        let fog = if lit.fog > 0. {
            (200. / lit.fog - 0.1).clamp(0., 1.)
        } else {
            0.
        };
        let strength = fade * night.max(fog);
        if strength <= 0. {
            return;
        }
        let mut start = [[0.; 4]; LAMPS];
        let mut aim = start;
        let mut light = start;
        let mut n = 0;
        for i in 0..lamps.count as usize {
            if lamps.to[i][3] < 0. {
                continue;
            }
            start[n] = lamps.at[i];
            aim[n] = lamps.to[i];
            light[n] = lamps.colours[i];
            n += 1;
        }
        if n == 0 {
            return;
        }
        let [view, eye, depth, from, to, colour, power] =
            self.places.each_ref().map(Option::as_ref);
        unsafe {
            gl.use_program(Some(self.program));
            gl.bind_vertex_array(Some(self.array));
            gl.uniform_matrix_4_f32_slice(view, false, sight.matrix.as_ref());
            gl.uniform_3_f32_slice(eye, &sight.viewer.to_array());
            gl.uniform_1_f32(depth, sight.log_depth);
            gl.uniform_4_f32_slice(from, start[..n].as_flattened());
            gl.uniform_4_f32_slice(to, aim[..n].as_flattened());
            gl.uniform_4_f32_slice(colour, light[..n].as_flattened());
            gl.uniform_1_f32(power, 0.135 * strength);
            gl.depth_mask(false);
            gl.disable(glow::CULL_FACE);
            gl.enable(glow::BLEND);
            gl.blend_func(glow::ONE, glow::ONE);
            gl.draw_arrays_instanced(glow::TRIANGLES, 0, 240, n as i32);
            gl.disable(glow::BLEND);
            gl.enable(glow::CULL_FACE);
            gl.depth_mask(true);
        }
    }
}
