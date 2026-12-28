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
uniform vec2 part;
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

// What is behind, which is blurred already.
vec3 seen() {
    vec2 at = (box.xy + box.zw / 2.0 + v_at) / room;
    return texture(behind, vec2(at.x, 1.0 - at.y) * part).rgb;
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
        made = mix(tint, seen(), clear) * 0.86 + 0.025 * high;
        made += 0.13 * rim * lit;
    } else if (face == 1) {
        made = mix(tint * 1.2 + 0.03, seen(), clear * 0.4) + 0.02 * high;
        made += 0.08 * rim * lit + light;
    } else {
        made = mix(tint * 0.62, seen() * 0.6, clear * 0.7);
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

/// Makes a picture smaller: a quarter as wide first, and then half of that and blurred. After that a
/// pane needs a single look for each of its pixels, however large it is.
const LESS_VERTEX: &str = "
layout(location = 0) in vec2 at;
void main() { gl_Position = vec4(at, 0.0, 1.0); }";

const LESS_FRAGMENT: &str = "
uniform sampler2D from;
uniform float times;
uniform int blurs;
out vec4 colour;
void main() {
    vec2 one = 1.0 / vec2(textureSize(from, 0));
    vec2 at = gl_FragCoord.xy * times * one;
    vec3 all = vec3(0.0);
    if (blurs == 0) {
        // Each look is between four pixels, so these are all sixteen.
        for (int i = 0; i < 4; i++)
            all += texture(from, at + (vec2(i & 1, i >> 1) * 2.0 - 1.0) * one).rgb / 4.0;
    } else {
        all = texture(from, at).rgb * 2.0;
        for (int i = 0; i < 16; i++) {
            float a = float(i) * 0.7853982 + (i < 8 ? 0.0 : 0.3926991);
            all += texture(from, at + vec2(cos(a), sin(a)) * one * (i < 8 ? 2.2 : 4.4)).rgb;
        }
        all /= 18.0;
    }
    colour = vec4(all, 1.0);
}";

/// So many times smaller than the screen is each of them.
const LESS: [i32; 2] = [4, 8];
/// How far the blur looks, in pixels of the screen.
const REACH: i32 = 32;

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

/// What was drawn before the panels: as it is, smaller, and smaller and blurred.
struct Behind {
    size: (i32, i32),
    pictures: [glow::Texture; 3],
    targets: [glow::Framebuffer; 2],
}

pub(crate) struct Panels {
    program: glow::Program,
    places: Vec<Option<glow::UniformLocation>>,
    less: glow::Program,
    less_places: [Option<glow::UniformLocation>; 3],
    array: glow::VertexArray,
    behind: Option<Behind>,
}

const NAMES: [&str; 12] = [
    "room", "box", "beyond", "tint", "round_by", "edge", "clear", "sharp", "face", "light",
    "behind", "part",
];

/// The caller deletes it. The context must be current.
unsafe fn program(gl: &glow::Context, texts: [&str; 2]) -> Result<glow::Program, String> {
    // SAFETY: plain GL calls on a current context.
    unsafe {
        let program = gl.create_program()?;
        let kinds = [glow::VERTEX_SHADER, glow::FRAGMENT_SHADER];
        for (kind, text) in kinds.into_iter().zip(texts) {
            let shader = gl.create_shader(kind)?;
            gl.shader_source(shader, text);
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
        Ok(program)
    }
}

/// How large a picture of the screen is that is so many times smaller. None of the screen is lost.
fn smaller((width, height): (i32, i32), times: i32) -> (i32, i32) {
    ((width + times - 1) / times, (height + times - 1) / times)
}

impl Behind {
    fn new(gl: &glow::Context, size: (i32, i32)) -> Result<Self, String> {
        // SAFETY: plain GL calls on a current context.
        unsafe {
            let picture = |size: (i32, i32), kind: u32| {
                let texture = gl.create_texture()?;
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                gl.tex_storage_2d(glow::TEXTURE_2D, 1, kind, size.0.max(1), size.1.max(1));
                for (name, value) in [
                    (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                    (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                    (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                    (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                ] {
                    gl.tex_parameter_i32(glow::TEXTURE_2D, name, value as i32);
                }
                Ok::<_, String>(texture)
            };
            // The screen may have no alpha, so none is asked for.
            let pictures = [
                picture(size, glow::RGB8)?,
                picture(smaller(size, LESS[0]), glow::RGBA8)?,
                picture(smaller(size, LESS[1]), glow::RGBA8)?,
            ];
            let targets = [gl.create_framebuffer()?, gl.create_framebuffer()?];
            for (target, texture) in targets.into_iter().zip(&pictures[1..]) {
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(target));
                let (to, part) = (glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0);
                gl.framebuffer_texture_2d(to, part, glow::TEXTURE_2D, Some(*texture), 0);
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            Ok(Self {
                size,
                pictures,
                targets,
            })
        }
    }

    fn free(self, gl: &glow::Context) {
        // SAFETY: they are ours, and no longer used.
        unsafe {
            self.pictures.iter().for_each(|t| gl.delete_texture(*t));
            self.targets.iter().for_each(|t| gl.delete_framebuffer(*t));
        }
    }
}

impl Panels {
    /// The context must be current, now and in every later call.
    pub fn new(gl: &glow::Context, header: &str) -> Result<Self, String> {
        // SAFETY: plain GL calls on a current context. The attribute is two floats.
        unsafe {
            let text = format!("{header}#define BEYOND {SHADOW:.1}\n{FRAGMENT}");
            let program = program(gl, [&format!("{header}{VERTEX}"), &text])?;
            let less = [LESS_VERTEX, LESS_FRAGMENT].map(|text| format!("{header}{text}"));
            let less = self::program(gl, [&less[0], &less[1]])?;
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
                less,
                less_places: ["from", "times", "blurs"].map(|n| gl.get_uniform_location(less, n)),
                array,
                behind: None,
            })
        }
    }

    /// Keeps what is drawn so far, to be seen through glass within `part`: left, bottom, right and
    /// top in pixels, from the lower left. It is taken from the screen, which is drawn to after it.
    pub fn look(&mut self, gl: &glow::Context, size: (i32, i32), part: [i32; 4]) {
        if self.behind.as_ref().is_some_and(|b| b.size != size)
            && let Some(old) = self.behind.take()
        {
            old.free(gl);
        }
        if self.behind.is_none() {
            self.behind = Behind::new(gl, size).ok();
        }
        let Some(behind) = &self.behind else { return };
        // As much as is looked at, in whole pixels of the smallest picture.
        let [left, low, right, high] = part;
        let least = |v: i32| (v - REACH).max(0) / LESS[1];
        let most = |v: i32, all: i32| ((v + REACH).min(all) + LESS[1] - 1) / LESS[1];
        let (left, low) = (least(left), least(low));
        let (right, high) = (most(right, size.0), most(high, size.1));
        if right <= left || high <= low {
            return;
        }
        // SAFETY: the textures and targets are ours, and what is read is within the screen.
        unsafe {
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(behind.pictures[0]));
            let (x, y) = (left * LESS[1], low * LESS[1]);
            let wide = (right * LESS[1]).min(size.0) - x;
            let tall = (high * LESS[1]).min(size.1) - y;
            gl.copy_tex_sub_image_2d(glow::TEXTURE_2D, 0, x, y, x, y, wide, tall);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.disable(glow::BLEND);
            gl.enable(glow::SCISSOR_TEST);
            gl.use_program(Some(self.less));
            gl.bind_vertex_array(Some(self.array));
            let [from, times, blurs] = &self.less_places;
            gl.uniform_1_i32(from.as_ref(), 0);
            for i in 0..2 {
                let (w, h) = smaller(size, LESS[i]);
                let by = LESS[1] / LESS[i];
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(behind.targets[i]));
                gl.bind_texture(glow::TEXTURE_2D, Some(behind.pictures[i]));
                gl.viewport(0, 0, w, h);
                gl.scissor(left * by, low * by, (right - left) * by, (high - low) * by);
                gl.uniform_1_f32(times.as_ref(), if i == 0 { 4.0 } else { 2.0 });
                gl.uniform_1_i32(blurs.as_ref(), i as i32);
                gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
            }
            gl.disable(glow::SCISSOR_TEST);
            gl.bind_vertex_array(None);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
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
            gl.bind_texture(
                glow::TEXTURE_2D,
                self.behind.as_ref().map(|b| b.pictures[2]),
            );
            gl.uniform_1_i32(place("behind"), 0);
            // Its last pixels can be partly beyond the screen.
            let part = self.behind.as_ref().map_or([1.0; 2], |b| {
                let (w, h) = smaller(b.size, LESS[1]);
                [
                    b.size.0 as f32 / (w * LESS[1]) as f32,
                    b.size.1 as f32 / (h * LESS[1]) as f32,
                ]
            });
            gl.uniform_2_f32(place("part"), part[0], part[1]);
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
