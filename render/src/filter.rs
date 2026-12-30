//! What is done to a picture of the world after it is drawn: darker corners, and styles.
//!
//! The world is drawn into textures first. From how far away things are, their places and the way
//! that they face are worked out again, so nothing that is drawn needs to know of filters.

use glam::{DVec3, Mat4, Vec3, Vec4Swizzles};
use glow::HasContext;

use crate::shader;

/// How a picture of the world looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Style {
    #[default]
    Plain,
    /// Few steps of light, and lines around things.
    Cartoon,
    /// Printed with few inks, where lines cut in wood are the shadows.
    Woodcut,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Filter {
    pub style: Style,
    /// How much darker it gets where little light from all around comes: 0 to 1.
    pub corners: f32,
}

impl Filter {
    /// Does it leave pictures as they are?
    pub fn is_none(&self) -> bool {
        self.style == Style::Plain && self.corners <= 0.0
    }
}

/// How the view was drawn that is filtered.
pub(crate) struct Seen {
    /// Around the eye.
    pub matrix: Mat4,
    pub eye: DVec3,
    /// As in the shaders of what is drawn; 0 for ordinary depth.
    pub log_depth: f32,
    /// One over the metres after which haze hides about two thirds.
    pub haze: f32,
    /// Is there a sky with clouds?
    pub air: bool,
    pub bloom: bool,
    pub glow: f32,
}

/// A triangle over all of it.
const VERTEX: &str = "
void main() {
    gl_Position = vec4(vec2(gl_VertexID & 1, gl_VertexID >> 1) * 4.0 - 1.0, 0.0, 1.0);
}";

/// Shared by both steps.
const PLACES: &str = "
uniform sampler2D depths;
uniform sampler2D colours;
uniform bool air; // whether clouds may be there
uniform vec4 lens; // half the width and height at one metre, and the depth: its shift and scale
uniform float log_depth;
uniform vec2 size;
const float NOTHING = 1e9;
ivec2 inside(ivec2 at) { return clamp(at, ivec2(0), ivec2(size) - 1); }
// How much light a cloud has, or less than 0 for what is none.
float cloud(ivec2 at) {
    if (!air) return -1.0;
    float a = texelFetch(colours, inside(at), 0).a;
    return a > 0.898 && a < 0.996 ? max((a - 0.90) / 0.063, 0.0) : -1.0;
}
bool behind(ivec2 at) {
    if (!air) return false;
    float a = texelFetch(colours, inside(at), 0).a;
    return a > 0.892 && a < 0.996;
}
// Metres along the view. Clouds are as far as the sky.
float away(ivec2 at) {
    float depth = texelFetch(depths, inside(at), 0).x;
    if (depth >= 1.0 || behind(at)) return NOTHING;
    depth = depth * 2.0 - 1.0;
    if (log_depth > 0.0) return exp2((depth + 1.0) / log_depth) - 1.0;
    return lens.w / (depth - lens.z);
}
// From the eye: right, up and ahead.
vec3 ray(vec2 at) { return vec3((at / size * 2.0 - 1.0) * lens.xy, 1.0); }
vec3 place(ivec2 at) { return ray(vec2(inside(at)) + 0.5) * away(at); }
// The nearer neighbour on each axis is on the same surface.
vec3 facing(ivec2 at, vec3 here) {
    vec3 left = here - place(at - ivec2(1, 0)), right = place(at + ivec2(1, 0)) - here;
    vec3 below = here - place(at - ivec2(0, 1)), above = place(at + ivec2(0, 1)) - here;
    // At the sides of the picture there is only one.
    bvec2 low = equal(at, ivec2(0)), high = equal(at, ivec2(size) - 1);
    vec3 x = !low.x && (high.x || abs(left.z) < abs(right.z)) ? left : right;
    vec3 y = !low.y && (high.y || abs(below.z) < abs(above.z)) ? below : above;
    vec3 n = cross(y, x);
    float wide = length(n);
    return wide > 0.0 ? n / wide : vec3(0.0, 0.0, -1.0);
}
";

/// How much light from all around comes to each pixel.
const CORNERS: &str = "
out float light;
const int TAPS = 8;
const float REACH = 0.6; // metres
void main() {
    ivec2 at = ivec2(gl_FragCoord.xy) * 2;
    vec3 here = place(at);
    light = 1.0;
    if (here.z >= 60.0) return;
    vec3 normal = facing(at, here);
    // Neither all of the screen for what is close, nor nothing for what is far.
    float metre = size.y * 0.5 / (lens.y * here.z);
    float wide = clamp(REACH * metre, 6.0, size.y * 0.12);
    float reach = wide / metre;
    float turn = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
    float sum = 0.0;
    for (int i = 0; i < TAPS; i++) {
        float part = (float(i) + 0.5) / float(TAPS);
        float angle = (float(i) * 0.618034 + turn) * 6.2831853;
        ivec2 to = at + ivec2(round(vec2(cos(angle), sin(angle)) * wide * part));
        if (to != inside(to)) continue;
        vec3 way = place(to) - here;
        float far = dot(way, way);
        float rise = dot(way, normal) - 0.002 * here.z;
        float near = max(1.0 - far / (reach * reach), 0.0);
        sum += max(rise, 0.0) / sqrt(far + 1e-6) * near;
    }
    // On what is flat, a little comes from depths not being exact.
    light = mix(clamp(1.12 - 3.2 * sum / float(TAPS), 0.0, 1.0), 1.0, smoothstep(35.0, 60.0, here.z));
}";

// Pick out marked lights, then blur along one axis at a time at a quarter of the size.
const LIGHTS: &str = "
out vec4 fragment;
void main() {
    ivec2 at = ivec2(gl_FragCoord.xy) * 4;
    vec3 sum = vec3(0.0);
    for (int y = 0; y < 4; y++) for (int x = 0; x < 4; x++) {
        vec4 c = texelFetch(colours, inside(at + ivec2(x, y)), 0);
        sum += c.rgb * smoothstep(0.22, 0.50, c.a);
    }
    fragment = vec4(sum / 16.0, 1.0);
}";

const BLUR: &str = "
uniform sampler2D halo;
out vec4 fragment;
void main() {
    vec2 scale = 1.0 / vec2(textureSize(halo, 0));
    vec2 last = ceil(size * 0.25) - 0.5;
    vec3 sum = vec3(0.0);
    for (int i = -16; i <= 16; i++) {
        float x = float(i);
        vec2 p = clamp(gl_FragCoord.xy + AXIS * x * 2.0, vec2(0.5), last);
        vec3 c = texture(halo, p * scale).rgb;
#ifdef SECOND
        c *= c;
#endif
        sum += c * (0.080 * exp(-0.020 * x * x));
    }
    // Store the square root to keep faint light smooth in eight bits.
    fragment = vec4(sqrt(sum), 1.0);
}";

const PICTURE: &str = "
uniform sampler2D halo;
uniform bool bloom;
uniform float glow;
uniform sampler2D corners;
uniform float strength;
uniform float haze;
uniform vec3 axes[3]; // right, up and ahead
uniform vec3 eye;
uniform vec2 from; // the lower left of the part of the screen
out vec4 fragment;
vec3 colour(ivec2 at) { return texelFetch(colours, inside(at), 0).rgb; }
float grey(vec3 c) { return dot(c, vec3(0.299, 0.587, 0.114)); }
// Without the grain of the few places that each pixel looks at.
float corner(ivec2 at, float here) {
    if (strength <= 0.0 || here >= NOTHING) return 1.0;
    vec2 uv = min(vec2(at) * 0.5 + 0.5, ceil(size * 0.5) - 0.5);
    float open = texture(corners, uv / vec2(textureSize(corners, 0))).x;
    return mix(1.0, open, strength * exp(-here * haze));
}
#ifdef DRAWN
const vec3 LINE = vec3(0.06, 0.08, 0.10);
// Lines where one thing ends before another, and along edges. `w` is how many pixels wide.
float outline(ivec2 at, vec3 here, vec3 normal, int w) {
    float line = 0.0;
    vec3 toward = ray(vec2(at) + 0.5);
    for (int i = 0; i < 4; i++) {
        ivec2 by = i == 0 ? ivec2(w, 0) : i == 1 ? ivec2(-w, 0) : i == 2 ? ivec2(0, w) : ivec2(0, -w);
        ivec2 to = inside(at + by);
        vec3 there = place(to);
        if (here.z >= NOTHING && there.z >= NOTHING) continue;
        // The line is on what is behind, so it is as wide around all things.
        if (here.z >= NOTHING) { line = 1.0; continue; }
        if (there.z >= NOTHING) continue;
        // How far it is off the surface that is here.
        float off = dot(there - here, normal);
        line = max(line, smoothstep(0.02, 0.04, off / there.z) * step(there.z, here.z));
        float turned = dot(facing(to, there), normal);
        line = max(line, 0.8 * smoothstep(0.6, 0.3, turned) * step(there.z, here.z));
    }
    return line;
}
#endif
#ifdef DRAWN
// Where a cloud ends before the sky.
float edge(ivec2 at, int w) {
    if (!air || cloud(at) >= 0.0) return 0.0;
    float most = max(max(cloud(at + ivec2(w, 0)), cloud(at - ivec2(w, 0))),
        max(cloud(at + ivec2(0, w)), cloud(at - ivec2(0, w))));
    return step(0.0, most);
}
#endif
// How much light falls on it: 1 in the sun of a clear day.
float lit(ivec2 at) { return 2.0 * texelFetch(colours, inside(at), 0).a; }
#ifdef CARTOON
vec3 styled(ivec2 at, vec3 here, float open) {
    vec3 c = colour(at);
    int w = max(int(round(size.y / 900.0)), 1);
    if (here.z >= NOTHING) {
        if (cloud(at) >= 0.0) {
            float tone = max(grey(c), 0.01) * 7.0, part = fract(tone);
            c *= (floor(tone) + smoothstep(0.4, 0.6, part)) / tone;
        }
        c = mix(c, LINE, 0.25 * edge(at, w));
        return mix(c, LINE, 0.85 * outline(at, here, vec3(0.0), w));
    }
    float light = lit(at);
    float soft = clamp(fwidth(light), 0.01, 0.05);
    float steps = 0.40 + 0.26 * smoothstep(0.52 - soft, 0.52 + soft, light)
        + 0.40 * smoothstep(0.80 - soft, 0.80 + soft, light);
    // In the dark there are no more steps.
    steps = min(steps, light * 1.35) * open;
    float seen = exp(-here.z * haze);
    c *= mix(1.0, steps / max(lit(at), 0.01), seen);
    c = clamp(mix(vec3(grey(c)), c, 1.0 + 0.2 * seen), 0.0, 1.0);
    return mix(c, LINE, 0.85 * seen * outline(at, here, facing(at, here), w));
}
#endif
#ifdef WOODCUT
const vec3 INK = vec3(0.090, 0.188, 0.165);
const vec3 PAPER = vec3(0.945, 0.918, 0.847);
const int INKS = 7;
const vec3 COLOURS[INKS] = vec3[INKS](
    vec3(0.561, 0.741, 0.690), // sea
    vec3(0.525, 0.631, 0.227), // moss
    vec3(0.878, 0.376, 0.173), // ember
    vec3(0.910, 0.706, 0.180), // birch
    vec3(0.290, 0.482, 0.816), // blue
    vec3(0.859, 0.373, 0.659), // pink
    vec3(0.541, 0.388, 0.824)  // violet
);
// The nearest ink, however bright it is, or paper for what is less coloured than `least`.
vec3 inked(vec3 c, float least) {
    vec3 hue = c / max(max(c.r, c.g), max(c.b, 0.004));
    if (1.0 - min(hue.r, min(hue.g, hue.b)) < least) return PAPER;
    vec3 best = PAPER;
    vec3 by = PAPER / PAPER.r - hue;
    float nearest = dot(by, by);
    for (int i = 0; i < INKS; i++) {
        vec3 ink = COLOURS[i];
        by = ink / max(max(ink.r, ink.g), ink.b) - hue;
        float far = dot(by, by);
        if (far < nearest) { nearest = far; best = ink; }
    }
    return best;
}
float dice(vec2 at) {
    vec3 p = fract(vec3(at.xyx) * 0.1031);
    p += dot(p, p.yzx + 33.33);
    return fract((p.x + p.y) * p.z);
}
float noise(vec2 at) {
    vec2 cell = floor(at), part = fract(at);
    part = part * part * (3.0 - 2.0 * part);
    return mix(mix(dice(cell), dice(cell + vec2(1, 0)), part.x),
        mix(dice(cell + vec2(0, 1)), dice(cell + vec2(1, 1)), part.x), part.y);
}
// Which side of a block it is on decides which way its lines go: across, and along.
vec2 grain(vec3 p, vec3 n) {
    vec3 a = abs(n);
    if (a.y > a.x && a.y > a.z) return p.zx;
    return a.x > a.z ? p.zy : p.yx;
}
// Lines cut into the surface itself, so they stay where they are when the eye moves. They are about
// as wide on the screen at any distance: between two lines, new ones grow as one comes closer.
float carved(ivec2 at, vec3 here, vec3 normal, float dark) {
    if (dark <= 0.02) return 0.0;
    if (dark >= 0.98) return 1.0;
    mat3 turn = mat3(axes[0], axes[1], axes[2]);
    vec3 n = turn * normal;
    vec2 p = grain(turn * here + eye, n);
    // The same on the plane of the surface, a pixel to the side and one up.
    float flat_ = dot(normal, here);
    vec3 side = ray(vec2(at) + vec2(1.5, 0.5)), up = ray(vec2(at) + vec2(0.5, 1.5));
    side *= flat_ / min(dot(normal, side), -0.02);
    up *= flat_ / min(dot(normal, up), -0.02);
    float pixel = length(vec2(grain(turn * side + eye, n).x, grain(turn * up + eye, n).x) - p.x);
    pixel = clamp(pixel, 1e-5, 1e4);
    float wanted = log2(pixel * max(size.y / 100.0, 6.0));
    float level = ceil(wanted), wide = exp2(level), grown = level - wanted;
    // A hand is not steady.
    vec2 q = p / wide;
    float wobble = mix(noise(q * vec2(0.5, 0.25)), noise(q * vec2(1.0, 0.5)) * 0.5, grown);
    float x = q.x + 1.1 * wobble;
    float first = abs(fract(x + 0.5) - 0.5), second = 0.5 - first;
    float half_ = dark / (2.0 * (1.0 + grown));
    float soft = 0.7 * pixel / wide;
    float line = 1.0 - smoothstep(half_ - soft, half_ + soft, first);
    float between = half_ * grown;
    return max(line, (1.0 - smoothstep(between - soft, between + soft, second)) * min(between / soft, 1.0));
}
// Lines across the sky, thicker where it is darker.
float ruled(ivec2 at, float dark) {
    vec3 way = normalize(mat3(axes[0], axes[1], axes[2]) * ray(vec2(at) + 0.5));
    float along = atan(way.x, way.z) * 9.0;
    float up = asin(way.y) * size.y / (lens.y * max(size.y / 50.0, 14.0));
    up += 0.9 * noise(vec2(along, up * 0.35));
    float soft = fwidth(up);
    // Where it turns around behind us.
    soft = soft > 0.5 ? 0.1 : soft;
    float far = abs(fract(up) - 0.5) * 2.0;
    return dark <= 0.02 ? 0.0 : 1.0 - smoothstep(dark - soft, dark + soft, far);
}
vec3 styled(ivec2 at, vec3 here, float open) {
    // Small specks would be too small to cut.
    vec3 c = colour(at) * 0.4;
    int w = max(int(round(size.y / 700.0)), 1);
    c += 0.15 * (colour(at + ivec2(w, 0)) + colour(at - ivec2(w, 0)));
    c += 0.15 * (colour(at + ivec2(0, w)) + colour(at - ivec2(0, w)));
    // Grey stone stands out from the sky, which may be as grey.
    vec3 ink = inked(c, here.z >= NOTHING ? 0.1 : 0.27);
    if (here.z >= NOTHING) {
        float line = outline(at, here, vec3(0.0), w);
        if (air) {
            float light = cloud(at), bright = max(c.r, max(c.g, c.b));
            float dark = light >= 0.0 ? 1.15 * (0.92 - light) : 1.6 * (0.52 - bright);
            if (light >= 0.0) ink = PAPER;
            line = max(max(line, 0.8 * edge(at, w)), ruled(at, clamp(dark, 0.0, 0.8)));
        }
        return mix(ink, INK, line);
    }
    vec3 normal = facing(at, here);
    // What is in the light is left clean, but for what is nearly black by itself.
    float light = lit(at);
    float own = max(c.r, max(c.g, c.b)) / max(light, 0.05);
    float dark = clamp((0.86 - light * open) / 0.62, 0.0, 1.0);
    dark = min(dark + clamp((0.26 - own) * 3.0, 0.0, 0.6), 1.0);
    // At night, things keep some of their colours.
    if (air) dark = min(dark, 0.78);
    dark *= exp(-here.z * haze);
    float line = carved(at, here, normal, dark);
    return mix(ink, INK, max(line, outline(at, here, normal, w)));
}
#endif
void main() {
    ivec2 at = ivec2(gl_FragCoord.xy - from);
    vec3 here = place(at);
    float open = corner(at, here.z);
#ifdef DRAWN
    fragment = vec4(styled(at, here, open), 1.0);
#else
    vec3 c = colour(at) * open;
    if (bloom) {
        vec2 p = min((vec2(at) + 0.5) * 0.25, ceil(size * 0.25) - 0.5);
        vec3 light = texture(halo, p / vec2(textureSize(halo, 0))).rgb;
        float peak = max(light.r, max(light.g, light.b));
        vec3 spread = light * light * (glow / (0.14 + peak * peak));
        c += spread * vec3(1.0, 0.77, 0.51) * (1.0 - c) * (1.0 - texelFetch(colours, at, 0).a);
    }
    fragment = vec4(c, 1.0);
#endif
}";

/// Where the world is drawn before it is filtered.
struct Target {
    size: (i32, i32),
    /// With several samples in each pixel, or it would have rough edges.
    many: glow::Framebuffer,
    buffers: [glow::Renderbuffer; 2],
    /// The same with one: colours and depths.
    one: glow::Framebuffer,
    textures: [glow::Texture; 2],
    corners: glow::Framebuffer,
    light: glow::Texture,
    blur: [(glow::Framebuffer, glow::Texture); 2],
}

/// Its places, which are looked up by name once.
struct Step {
    program: glow::Program,
    lens: Option<glow::UniformLocation>,
    log_depth: Option<glow::UniformLocation>,
    size: Option<glow::UniformLocation>,
    glow: Option<glow::UniformLocation>,
    bloom: Option<glow::UniformLocation>,
    strength: Option<glow::UniformLocation>,
    haze: Option<glow::UniformLocation>,
    axes: Option<glow::UniformLocation>,
    eye: Option<glow::UniformLocation>,
    from: Option<glow::UniformLocation>,
    air: Option<glow::UniformLocation>,
}

impl Step {
    unsafe fn new(gl: &glow::Context, header: &str, fragment: &str) -> Result<Self, String> {
        unsafe {
            let program = shader(gl, &format!("{header}{PLACES}"), VERTEX, fragment)?;
            let uniform = |name| gl.get_uniform_location(program, name);
            gl.use_program(Some(program));
            // Unit 1 is for the shadows.
            for (name, unit) in [("colours", 2), ("depths", 3), ("corners", 4), ("halo", 5)] {
                gl.uniform_1_i32(uniform(name).as_ref(), unit);
            }
            Ok(Self {
                lens: uniform("lens"),
                log_depth: uniform("log_depth"),
                size: uniform("size"),
                bloom: uniform("bloom"),
                glow: uniform("glow"),
                strength: uniform("strength"),
                haze: uniform("haze"),
                axes: uniform("axes"),
                eye: uniform("eye"),
                from: uniform("from"),
                air: uniform("air"),
                program,
            })
        }
    }

    unsafe fn start(&self, gl: &glow::Context, seen: &Seen, strength: f32, part: [i32; 4]) {
        let row = |i| seen.matrix.row(i);
        let [x, y, z, w] = [0, 1, 2, 3].map(row);
        // The depth is `shift + scale / metres`.
        let shift = z.xyz().dot(w.xyz());
        let scale = z.w - shift * w.w;
        let axes = [x, y, w].map(|v| v.xyz().normalize_or_zero().to_array());
        // Lines are cut anew each kilometre, where f32 would get too coarse for them.
        let eye = seen.eye.rem_euclid(DVec3::splat(1024.0)).as_vec3();
        unsafe {
            gl.use_program(Some(self.program));
            let wide = 1.0 / x.xyz().length();
            let high = 1.0 / y.xyz().length();
            gl.uniform_4_f32(self.lens.as_ref(), wide, high, shift, scale);
            gl.uniform_1_f32(self.log_depth.as_ref(), seen.log_depth);
            gl.uniform_2_f32(self.size.as_ref(), part[2] as f32, part[3] as f32);
            gl.uniform_1_f32(self.glow.as_ref(), seen.glow);
            gl.uniform_1_i32(self.bloom.as_ref(), i32::from(seen.bloom));
            gl.uniform_1_f32(self.strength.as_ref(), strength);
            gl.uniform_1_f32(self.haze.as_ref(), seen.haze);
            gl.uniform_1_i32(self.air.as_ref(), i32::from(seen.air));
            gl.uniform_3_f32_slice(self.axes.as_ref(), axes.as_flattened());
            let [x, y, z] = Vec3::to_array(&eye);
            gl.uniform_3_f32(self.eye.as_ref(), x, y, z);
            gl.uniform_2_f32(self.from.as_ref(), part[0] as f32, part[1] as f32);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
        }
    }
}

/// All that filters need.
pub(crate) struct Filters {
    corners: Step,
    bloom: [Step; 3],
    /// Of each [`Style`].
    styles: [Step; 3],
    nothing: glow::VertexArray,
    target: Option<Target>,
}

impl Filters {
    pub unsafe fn new(gl: &glow::Context, header: &str) -> Result<Self, String> {
        let style = |name: &str| unsafe {
            let more = match name {
                "" => String::new(),
                name => format!("#define DRAWN\n#define {name}\n"),
            };
            Step::new(gl, &format!("{header}{more}"), PICTURE)
        };
        Ok(Self {
            corners: unsafe { Step::new(gl, header, CORNERS)? },
            bloom: unsafe {
                [
                    Step::new(gl, header, LIGHTS)?,
                    Step::new(gl, &format!("{header}#define AXIS vec2(1.,0.)\n"), BLUR)?,
                    Step::new(
                        gl,
                        &format!("{header}#define SECOND\n#define AXIS vec2(0.,1.)\n"),
                        BLUR,
                    )?,
                ]
            },
            styles: [style("")?, style("CARTOON")?, style("WOODCUT")?],
            nothing: unsafe { gl.create_vertex_array()? },
            target: None,
        })
    }

    /// Where to draw a view of this size. Views that share a screen share it.
    pub unsafe fn target(
        &mut self,
        gl: &glow::Context,
        size: (i32, i32),
    ) -> Result<glow::Framebuffer, String> {
        let had = self.target.as_ref().map_or((0, 0), |t| t.size);
        if had.0 < size.0 || had.1 < size.1 {
            unsafe {
                if let Some(old) = self.target.take() {
                    old.free(gl);
                }
                let size = (had.0.max(size.0), had.1.max(size.1));
                self.target = Some(Target::new(gl, size)?);
            }
        }
        let target = self.target.as_ref();
        target.map(|t| t.many).ok_or("no target".to_owned())
    }

    /// Puts what was drawn there on the screen, in a part of it: left, lower side, width, height.
    pub unsafe fn draw(&self, gl: &glow::Context, filter: &Filter, seen: &Seen, part: [i32; 4]) {
        let Some(target) = &self.target else {
            return;
        };
        let [left, low, width, height] = part;
        unsafe {
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::BLEND);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(target.many));
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(target.one));
            let both = glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT;
            gl.blit_framebuffer(
                0,
                0,
                width,
                height,
                0,
                0,
                width,
                height,
                both,
                glow::NEAREST,
            );
            let [colours, depths] = target.textures;
            let units = [(2, colours), (3, depths), (4, target.light)];
            let bind = |on: bool| {
                for (unit, texture) in units {
                    gl.active_texture(glow::TEXTURE0 + unit);
                    gl.bind_texture(glow::TEXTURE_2D, on.then_some(texture));
                }
                gl.active_texture(glow::TEXTURE0);
            };
            gl.bind_vertex_array(Some(self.nothing));
            if filter.corners > 0.0 {
                bind(true);
                // It is drawn to, so it can't be read from.
                gl.active_texture(glow::TEXTURE4);
                gl.bind_texture(glow::TEXTURE_2D, None);
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(target.corners));
                gl.viewport(0, 0, (width + 1) / 2, (height + 1) / 2);
                self.corners.start(gl, seen, 1.0, [0, 0, width, height]);
            }
            bind(true);
            gl.active_texture(glow::TEXTURE5);
            if seen.bloom {
                gl.viewport(0, 0, (width + 3) / 4, (height + 3) / 4);
                for (i, step) in self.bloom.iter().enumerate() {
                    let (frame, texture) = target.blur[i % 2];
                    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(frame));
                    step.start(gl, seen, 0.0, [0, 0, width, height]);
                    gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                }
            } else {
                gl.bind_texture(glow::TEXTURE_2D, Some(colours));
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.viewport(left, low, width, height);
            let style = &self.styles[filter.style as usize];
            style.start(gl, seen, filter.corners.clamp(0.0, 1.0), part);
            gl.bind_texture(glow::TEXTURE_2D, None);
            bind(false);
            gl.bind_vertex_array(None);
        }
    }
}

impl Target {
    unsafe fn new(gl: &glow::Context, size: (i32, i32)) -> Result<Self, String> {
        let (width, height) = size;
        unsafe {
            // Both colour and depth have to be resolved for every pixel.
            let samples = gl.get_parameter_i32(glow::MAX_SAMPLES).clamp(0, 2);
            let frame = || gl.create_framebuffer();
            let (many, one, corners) = (frame()?, frame()?, frame()?);
            let buffers = [gl.create_renderbuffer()?, gl.create_renderbuffer()?];
            let texture =
                |format: u32, of: u32, ty: u32, div: i32| -> Result<glow::Texture, String> {
                    let texture = gl.create_texture()?;
                    gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                    let none = glow::PixelUnpackData::Slice(None);
                    let (kind, inside) = (glow::TEXTURE_2D, format as i32);
                    let side = |n| (n + div - 1) / div;
                    gl.tex_image_2d(kind, 0, inside, side(width), side(height), 0, of, ty, none);
                    let sample = if div > 1 { glow::LINEAR } else { glow::NEAREST };
                    for (name, value) in [
                        (glow::TEXTURE_MIN_FILTER, sample),
                        (glow::TEXTURE_MAG_FILTER, sample),
                        (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                        (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                    ] {
                        gl.tex_parameter_i32(kind, name, value as i32);
                    }
                    gl.bind_texture(kind, None);
                    Ok(texture)
                };
            let colours = texture(glow::RGBA8, glow::RGBA, glow::UNSIGNED_BYTE, 1)?;
            let depth = glow::DEPTH_COMPONENT;
            let depths = texture(glow::DEPTH_COMPONENT24, depth, glow::UNSIGNED_INT, 1)?;
            let light = texture(glow::R8, glow::RED, glow::UNSIGNED_BYTE, 2)?;
            let small = || texture(glow::RGBA8, glow::RGBA, glow::UNSIGNED_BYTE, 4);
            let blur = [(frame()?, small()?), (frame()?, small()?)];
            let target = Self {
                blur,
                size,
                many,
                buffers,
                one,
                textures: [colours, depths],
                corners,
                light,
            };
            let (to, colour) = (glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0);
            gl.bind_framebuffer(to, Some(many));
            for (buffer, format, place) in [
                (buffers[0], glow::RGBA8, colour),
                (buffers[1], glow::DEPTH_COMPONENT24, glow::DEPTH_ATTACHMENT),
            ] {
                let kind = glow::RENDERBUFFER;
                gl.bind_renderbuffer(kind, Some(buffer));
                gl.renderbuffer_storage_multisample(kind, samples, format, width, height);
                gl.framebuffer_renderbuffer(to, place, kind, Some(buffer));
            }
            gl.bind_renderbuffer(glow::RENDERBUFFER, None);
            let mut good = gl.check_framebuffer_status(to) == glow::FRAMEBUFFER_COMPLETE;
            for (frame, place, texture) in [
                (one, colour, colours),
                (one, glow::DEPTH_ATTACHMENT, depths),
                (corners, colour, light),
                (blur[0].0, colour, blur[0].1),
                (blur[1].0, colour, blur[1].1),
            ] {
                gl.bind_framebuffer(to, Some(frame));
                gl.framebuffer_texture_2d(to, place, glow::TEXTURE_2D, Some(texture), 0);
            }
            for frame in [one, corners, blur[0].0, blur[1].0] {
                gl.bind_framebuffer(to, Some(frame));
                good &= gl.check_framebuffer_status(to) == glow::FRAMEBUFFER_COMPLETE;
            }
            gl.bind_framebuffer(to, None);
            if !good {
                target.free(gl);
                return Err("no place to filter pictures in".to_owned());
            }
            Ok(target)
        }
    }

    unsafe fn free(self, gl: &glow::Context) {
        unsafe {
            for (frame, texture) in self.blur {
                gl.delete_texture(texture);
                gl.delete_framebuffer(frame);
            }
            for frame in [self.many, self.one, self.corners] {
                gl.delete_framebuffer(frame);
            }
            for buffer in self.buffers {
                gl.delete_renderbuffer(buffer);
            }
            let [colours, depths] = self.textures;
            for texture in [colours, depths, self.light] {
                gl.delete_texture(texture);
            }
        }
    }
}
