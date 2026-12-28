//! Boxes of the 2D tree with depth: panes of glass with a thin bright edge, flat keys and wells.
//! Their light comes from above, and what is behind glass is seen through it, blurred.

use glow::HasContext;

/// How far a shadow goes beyond a box, in points.
const SHADOW: f32 = 18.0;

const VERTEX: &str = "
layout(location = 0) in vec2 at;
uniform vec2 room;
uniform vec4 box;
uniform float beyond;
out vec2 v_at;
void main() {
    vec2 half_size = box.zw / 2.0;
    v_at = at * (half_size + beyond);
    vec2 p = box.xy + half_size + v_at;
    gl_Position = vec4(p.x / room.x * 2.0 - 1.0, 1.0 - p.y / room.y * 2.0, 0.0, 1.0);
}";

const FRAGMENT: &str = "
in vec2 v_at;
uniform vec2 room;
uniform vec4 box;
uniform sampler2D behind;
uniform vec3 tint;
uniform float round_by;
uniform float edge;
uniform float clear;
uniform float sharp;
uniform int face;
uniform float light;
out vec4 colour;

// How far a place is outside of the box, and which way is out.
float away(vec2 p, out vec2 outward) {
    vec2 q = abs(p) - box.zw / 2.0 + round_by;
    vec2 side = vec2(p.x < 0.0 ? -1.0 : 1.0, p.y < 0.0 ? -1.0 : 1.0);
    if (q.x > 0.0 && q.y > 0.0) {
        float far = length(q);
        outward = side * q / max(far, 1e-4);
        return far - round_by;
    }
    outward = q.x > q.y ? vec2(side.x, 0.0) : vec2(0.0, side.y);
    return max(q.x, q.y) - round_by;
}

// What is behind, moved by so many points and blurred.
vec3 seen(vec2 by, float blur) {
    vec2 at = (box.xy + box.zw / 2.0 + v_at + by) / room;
    at.y = 1.0 - at.y;
    vec2 one = exp2(blur) / vec2(textureSize(behind, 0));
    vec3 all = textureLod(behind, at, blur).rgb * 2.0;
    for (int i = 0; i < 8; i++) {
        float a = float(i) * 0.7853982;
        all += textureLod(behind, at + vec2(cos(a), sin(a)) * one * 1.4, blur).rgb;
    }
    return all / 10.0;
}

void main() {
    vec2 outward;
    float d = away(v_at, outward);
    float inside = clamp(0.5 - d * sharp, 0.0, 1.0);
    // 1 on the edge, which is a line even if it is thinner than a pixel, and 0 within.
    float rim = clamp((edge + d) * sharp + 0.5, 0.0, 1.0);
    float high = 1.0 - (v_at.y + box.w / 2.0) / box.w;
    // The edge is brighter where it looks up.
    float lit = 0.6 - 0.4 * outward.y;
    vec3 made;
    if (face == 0) {
        made = mix(tint, seen(vec2(0.0), 3.6), clear) * 0.86 + 0.025 * high;
        made += 0.13 * rim * lit;
    } else if (face == 1) {
        made = mix(tint * 1.2 + 0.03, seen(vec2(0.0), 3.0), clear * 0.4) + 0.02 * high;
        made += 0.08 * rim * lit + light;
    } else {
        made = mix(tint * 0.62, seen(vec2(0.0), 3.0) * 0.6, clear * 0.7);
        made += 0.05 * rim * (1.6 - 1.4 * lit) + light;
    }
    // The shadow that it throws. A well throws none.
    float shadow = 0.0;
    if (face != 2) {
        float tall = face == 0 ? 0.8 : 0.15;
        vec2 other;
        float under = away(v_at - vec2(0.0, 6.0) * tall, other);
        shadow = 0.32 * exp(-max(under, 0.0) / (7.0 * tall)) * smoothstep(BEYOND, BEYOND * 0.5, d);
    }
    float alpha = inside + shadow * (1.0 - inside);
    colour = vec4(clamp(made, 0.0, 1.0) * inside, alpha);
}";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Face {
    /// A pane with a bright edge.
    Glass = 0,
    /// A key that stands out.
    Raised = 1,
    /// A well.
    Sunk = 2,
}

/// A box with depth. Lengths are in points, places from the upper left of the screen.
#[derive(Clone, Copy, Debug)]
pub struct Panel {
    /// Left, top, width and height.
    pub rect: [f32; 4],
    pub face: Face,
    pub tint: [u8; 3],
    /// Radius of the corners.
    pub round: f32,
    /// How wide the line around it is.
    pub edge: f32,
    /// How much of what is behind is seen, 0 to 1.
    pub clear: f32,
    /// Lighter by so much, as one under the pointer.
    pub light: f32,
}

pub(crate) struct Panels {
    program: glow::Program,
    places: Vec<Option<glow::UniformLocation>>,
    array: glow::VertexArray,
    behind: glow::Texture,
}

const NAMES: [&str; 11] = [
    "room", "box", "beyond", "tint", "round_by", "edge", "clear", "sharp", "face", "light",
    "behind",
];

impl Panels {
    /// The context must be current, now and in every later call.
    pub fn new(gl: &glow::Context, header: &str) -> Result<Self, String> {
        // SAFETY: plain GL calls on a current context. The attribute is two floats.
        unsafe {
            let program = gl.create_program()?;
            for (kind, text) in [
                (glow::VERTEX_SHADER, VERTEX),
                (glow::FRAGMENT_SHADER, FRAGMENT),
            ] {
                let shader = gl.create_shader(kind)?;
                let text = format!("{header}#define BEYOND {SHADOW:.1}\n{text}");
                gl.shader_source(shader, &text);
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
            let places = NAMES.map(|name| gl.get_uniform_location(program, name));
            let array = gl.create_vertex_array()?;
            let corners = gl.create_buffer()?;
            gl.bind_vertex_array(Some(array));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(corners));
            let all: [f32; 8] = [-1.0, -1.0, 1.0, -1.0, -1.0, 1.0, 1.0, 1.0];
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                bytemuck::cast_slice(&all),
                glow::STATIC_DRAW,
            );
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 0, 0);
            gl.enable_vertex_attrib_array(0);
            gl.bind_vertex_array(None);
            Ok(Self {
                program,
                places: places.into(),
                array,
                behind: gl.create_texture()?,
            })
        }
    }

    /// Keeps what is drawn so far, to be seen through glass.
    pub fn look(&self, gl: &glow::Context, (width, height): (i32, i32)) {
        // SAFETY: the texture is ours, and what is read is within the screen.
        unsafe {
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.behind));
            // The screen may have no alpha, so none is asked for.
            gl.copy_tex_image_2d(glow::TEXTURE_2D, 0, glow::RGB, 0, 0, width, height, 0);
            gl.generate_mipmap(glow::TEXTURE_2D);
            for (name, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, name, value as i32);
            }
            gl.bind_texture(glow::TEXTURE_2D, None);
        }
    }

    /// Draws one. The caller has set the viewport, the clip and how colours mix.
    pub fn draw(&self, gl: &glow::Context, panel: &Panel, room: (f32, f32), sharp: f32) {
        let [x, y, wide, high] = panel.rect;
        let least = wide.min(high) / 2.0;
        // One with no room for its insides, or whose place isn't known, has nothing to draw.
        if !(least > 0.0 && x.is_finite() && y.is_finite()) {
            return;
        }
        let place = |name: &str| {
            let at = NAMES.iter().position(|n| *n == name);
            at.and_then(|at| self.places[at].as_ref())
        };
        // SAFETY: the program and its array are ours.
        unsafe {
            gl.use_program(Some(self.program));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.behind));
            gl.uniform_1_i32(place("behind"), 0);
            gl.uniform_2_f32(place("room"), room.0, room.1);
            gl.uniform_4_f32(place("box"), x, y, wide, high);
            let beyond = if panel.face == Face::Sunk {
                1.0
            } else {
                SHADOW
            };
            gl.uniform_1_f32(place("beyond"), beyond);
            let [r, g, b] = panel.tint.map(|c| f32::from(c) / 255.0);
            gl.uniform_3_f32(place("tint"), r, g, b);
            gl.uniform_1_f32(place("round_by"), panel.round.clamp(0.0, least));
            gl.uniform_1_f32(place("edge"), panel.edge.clamp(0.5, least.max(0.5)));
            gl.uniform_1_f32(place("clear"), panel.clear);
            gl.uniform_1_f32(place("sharp"), sharp);
            gl.uniform_1_i32(place("face"), panel.face as i32);
            gl.uniform_1_f32(place("light"), panel.light);
            gl.bind_vertex_array(Some(self.array));
            gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
        }
    }
}
