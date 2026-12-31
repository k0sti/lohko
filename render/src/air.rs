//! A sky with air in it: its colours follow the sun through the day, and it has the sun, a moon,
//! stars, northern lights, rain and [`clouds`](crate::clouds).

use std::f64::consts::TAU;

use glam::{DVec3, Mat4, Vec3, Vec4Swizzles};
use glow::HasContext;

use crate::{
    clouds::{self, Clouds},
    light::{Lit, Ring},
    shader,
};

/// Metres after which clear air hides about two thirds.
pub const CLEAR: f32 = 90_000.0;

/// What the sky shows, if it is more than one colour.
#[derive(Clone, Debug, PartialEq)]
pub struct Air {
    /// Where the sun is, also when it is below the horizon.
    pub sun: Vec3,
    pub moon: Option<Vec3>,
    /// 0 for a clear day to 1 for the darkest weather.
    pub gloom: f32,
    pub clouds: Option<Clouds>,
    pub rain: Option<Rain>,
    pub aurora: Option<Aurora>,
}

/// Northern lights: bands of light that wave, green below and violet above. One sees them at night.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aurora {
    /// 0 to 1.
    pub power: f32,
    pub seconds: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rain {
    /// 0 to 1.
    pub amount: f32,
    /// Metres a second, with how it falls.
    pub speed: Vec3,
    pub seconds: f64,
    /// How far it has come, in metres: with a wind that changes that isn't its speed times the
    /// seconds.
    pub fallen: DVec3,
    /// Flakes instead of drops.
    pub snow: bool,
}

/// The colours of the sky at one height of the sun.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colours {
    pub zenith: Vec3,
    pub horizon: Vec3,
    /// Around the horizon on the side of the sun, and how strong it is.
    pub glow: Vec3,
    pub glows: f32,
    /// What comes from the sun itself, and from all around.
    pub sun: Vec3,
    pub around: Vec3,
}

/// The sun's height in degrees, then its zenith, horizon and glow, how strong that is, the sunlight
/// and the light from all around.
type Hour = (f32, [[f32; 3]; 3], f32, [[f32; 3]; 2]);
const HOURS: [Hour; 7] = [
    (
        -16.0,
        [[0.018, 0.030, 0.085], [0.055, 0.085, 0.17], [0.1, 0.1, 0.2]],
        0.0,
        [[0.0; 3], [0.39, 0.49, 0.60]],
    ),
    (
        -7.0,
        [[0.055, 0.085, 0.24], [0.25, 0.23, 0.39], [0.84, 0.36, 0.33]],
        0.55,
        [[0.0; 3], [0.52, 0.58, 0.77]],
    ),
    (
        -1.0,
        [[0.13, 0.20, 0.44], [0.66, 0.46, 0.49], [1.0, 0.46, 0.22]],
        0.95,
        [[0.0; 3], [0.69, 0.69, 0.88]],
    ),
    (
        4.0,
        [[0.18, 0.33, 0.62], [0.86, 0.68, 0.56], [1.0, 0.64, 0.28]],
        0.95,
        [[1.0, 0.52, 0.24], [0.82, 0.83, 0.99]],
    ),
    (
        14.0,
        [[0.18, 0.42, 0.77], [0.82, 0.83, 0.82], [1.0, 0.86, 0.60]],
        0.55,
        [[1.0, 0.84, 0.62], [0.90, 0.92, 1.0]],
    ),
    (
        32.0,
        [[0.16, 0.44, 0.83], [0.70, 0.85, 0.95], [1.0, 0.97, 0.88]],
        0.22,
        [[1.0, 0.97, 0.90], [0.97, 1.0, 1.05]],
    ),
    (
        90.0,
        [[0.13, 0.41, 0.83], [0.68, 0.84, 0.95], [1.0, 1.0, 0.95]],
        0.1,
        [[1.0, 0.99, 0.95], [0.98, 1.0, 1.04]],
    ),
];

impl Colours {
    /// `up` is the sine of the sun's height.
    pub fn at(up: f32, gloom: f32) -> Self {
        let height = up.clamp(-1.0, 1.0).asin().to_degrees();
        let next = HOURS.iter().position(|h| h.0 > height);
        let next = next.unwrap_or(HOURS.len() - 1).max(1);
        let (a, b) = (&HOURS[next - 1], &HOURS[next]);
        let part = ((height - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
        let part = part * part * (3.0 - 2.0 * part);
        let mix = |a: [f32; 3], b: [f32; 3]| Vec3::from(a).lerp(b.into(), part);
        let [zenith, horizon, glow] = [0, 1, 2].map(|i| mix(a.1[i], b.1[i]));
        let [sun, around] = [0, 1].map(|i| mix(a.3[i], b.3[i]));
        // Bad weather takes the colours out, and most of the sun.
        let grey = |c: Vec3, much: f32| {
            let mean = c.dot(Vec3::new(0.3, 0.6, 0.1)) * 0.78;
            c.lerp(mean * Vec3::new(0.92, 0.99, 1.10), much * gloom)
        };
        Self {
            zenith: grey(zenith, 0.9),
            horizon: grey(horizon, 0.85),
            glow: grey(glow, 0.7),
            glows: (a.2 + (b.2 - a.2) * part) * (1.0 - 0.7 * gloom),
            sun: sun * (1.0 - 0.85 * gloom),
            around: grey(around, 0.8),
        }
    }

    /// How much of the stars and of the moon's light is there.
    pub fn night(up: f32) -> f32 {
        ((-0.02 - up) / 0.20).clamp(0.0, 1.0)
    }
}

/// For all shaders: the colour of the sky behind a place, which is what haze looks like there.
pub(crate) const GLSL: &str = "
uniform float airy; // 0 for a sky of one colour
uniform vec3 viewer;
uniform vec3 zenith;
uniform vec3 horizon;
uniform vec4 glow; // and how strong it is
uniform vec3 sunward;
uniform bool grade;
// Before the colour is stored in eight bits, with or without a filter.
vec3 finish_colour(vec3 c) {
    if (!grade) return c;
    float day = smoothstep(-0.09, 0.30, sunward.y);
    float dark = 1.0 - smoothstep(0.08, 0.50, max(c.r, max(c.g, c.b)));
    c += day * (0.045 * (c - 0.32) + c * vec3(0.016, 0.004, -0.014));
    c += dark * (1.0 - day) * (vec3(0.014, 0.022, 0.042) + 0.17 * c);
    vec3 bright = max(c - 0.82, vec3(0.0));
    return min(c, vec3(0.82)) + bright / (1.0 + bright / 0.18);
}
vec3 gradient(vec3 way) {
    float up = max(way.y, 0.0);
    vec3 colour = mix(horizon, zenith, 1.0 - exp(-3.6 * up));
    vec2 to = normalize(way.xz + vec2(1e-5, 0.0)), sun = normalize(sunward.xz + vec2(1e-5, 0.0));
    float side = 0.5 + 0.5 * dot(to, sun);
    colour = mix(colour, glow.rgb, glow.a * side * side * exp(-7.0 * up) * (0.35 + 0.65 * side));
    return colour * mix(1.0, 0.82, clamp(-3.0 * way.y, 0.0, 1.0));
}
";

impl Air {
    /// With the light of a flash.
    pub fn colours(&self) -> Colours {
        let mut all = Colours::at(self.sun.y, self.gloom);
        let flash = self.clouds.as_ref().and_then(|c| c.flash);
        let light = Vec3::new(0.80, 0.86, 1.0) * flash.map_or(0.0, |f| f.power);
        all.zenith += light * 0.10;
        all.horizon += light * 0.16;
        all.around += light * 0.45;
        all
    }

    /// How bright its northern lights are now. They are there from dusk on, before most stars.
    pub fn aurora(&self) -> f32 {
        let dark = (Colours::night(self.sun.y) * 2.5).min(1.0) * (1.0 - self.gloom);
        self.aurora.map_or(0.0, |a| a.power * dark)
    }
}

/// The places of the uniforms above.
pub(crate) struct Places([Option<glow::UniformLocation>; 7]);

impl Places {
    pub unsafe fn new(gl: &glow::Context, program: glow::Program) -> Self {
        let names = [
            "airy", "viewer", "zenith", "horizon", "glow", "sunward", "grade",
        ];
        Self(names.map(|name| unsafe { gl.get_uniform_location(program, name) }))
    }

    /// `viewer` is the eye, counted as the places in the shader.
    pub unsafe fn set(&self, gl: &glow::Context, air: Option<&Air>, viewer: Vec3, grade: bool) {
        let [airy, eye, zenith, horizon, glow, sun, grading] =
            self.0.each_ref().map(Option::as_ref);
        let three = |place, v: Vec3| unsafe { gl.uniform_3_f32(place, v.x, v.y, v.z) };
        unsafe {
            gl.uniform_1_i32(grading, i32::from(grade && air.is_some()));
            gl.uniform_1_f32(airy, if air.is_some() { 1.0 } else { 0.0 });
            // Water needs it without a sky, too.
            three(eye, viewer);
            let Some(air) = air else { return };
            let colours = air.colours();
            three(zenith, colours.zenith);
            three(horizon, colours.horizon);
            let g = colours.glow;
            gl.uniform_4_f32(glow, g.x, g.y, g.z, colours.glows);
            three(sun, air.sun);
        }
    }
}

const BACK_VERTEX: &str = "
uniform mat3 rays; // from the middle of the screen, to its right and to its upper side
out vec3 way;
void main() {
    vec2 at = vec2(gl_VertexID & 1, gl_VertexID >> 1) * 4.0 - 1.0;
    way = rays * vec3(1.0, at);
    gl_Position = vec4(at, 1.0, 1.0);
}";

/// The whole sky, but for clouds.
pub(crate) const HEAVEN: &str = "
uniform vec4 moon; // and how bright it is
uniform vec3 shine; // of the sun
uniform float stars;
uniform float pixel; // how wide one is at one metre
uniform vec2 aurora; // how bright it is, and how far it has waved
float dice(vec3 p) {
    p = fract(p * vec3(0.1031, 0.1030, 0.0973));
    p += dot(p, p.yxz + 33.33);
    return fract((p.x + p.y) * p.z);
}
vec3 heaven(vec3 to) {
    vec3 colour = gradient(to);
    float over = smoothstep(-0.02, 0.03, to.y);
    if (stars > 0.0) {
        vec3 p = to * 95.0, cell = floor(p);
        float chance = dice(cell);
        if (chance > 0.90) {
            vec3 at = cell + 0.3 + 0.4 * vec3(dice(cell + 7.0), dice(cell + 17.0), dice(cell + 27.0));
            // To the nearest place of the ray, or those off the ball would be cut.
            float far = length(cross(at, to)), size = 0.05 + 0.09 * fract(chance * 97.0);
            float soft = max(95.0 * pixel, 0.02);
            float light = (1.0 - smoothstep(size, size + soft, far)) * (0.35 + 0.65 * fract(chance * 531.0));
            vec3 hue = mix(vec3(0.75, 0.85, 1.0), vec3(1.0, 0.9, 0.75), fract(chance * 41.0));
            colour += hue * light * stars * smoothstep(0.0, 0.35, to.y);
        }
    }
    if (aurora.x > 0.0 && to.y > 0.0) {
        // On a ceiling far up, that comes down a little at the horizon.
        vec2 at = to.xz / (to.y + 0.35);
        float fold = at.y * 1.6 + 0.9 * sin(at.x * 1.3 + aurora.y) + 0.35 * sin(at.x * 3.7 - aurora.y * 1.7);
        float band = pow(0.5 + 0.5 * cos(fold * 2.2), 7.0);
        float rays = 0.65 + 0.35 * sin(at.x * 26.0 + 4.0 * sin(at.y * 3.0 + aurora.y));
        vec3 hue = mix(vec3(0.1, 0.85, 0.48), vec3(0.55, 0.25, 0.85), smoothstep(0.25, 0.8, to.y));
        colour += hue * band * rays * smoothstep(0.02, 0.3, to.y) * 0.9 * aurora.x;
    }
    float near = max(dot(to, sunward), 0.0);
    float halo = 0.16 * pow(near, 10.0) + 0.24 * pow(near, 90.0) + 0.35 * pow(near, 900.0);
    colour += shine * halo * smoothstep(-0.12, 0.02, sunward.y);
    // About three times as wide as our own, which looks right on a small screen.
    float edge = 0.0245 * pixel;
    float disc = smoothstep(0.99970 - edge, 0.99970 + edge, near) * over;
    vec3 face = mix(vec3(1.0, 0.62, 0.30), vec3(1.0, 0.985, 0.92), smoothstep(0.0, 0.3, sunward.y));
    colour = mix(colour, face, disc * smoothstep(0.0, 0.3, shine.r));
    if (moon.w > 0.0 && dot(to, moon.xyz) > 0.0) {
        float wide = 0.026;
        vec3 off = (to - moon.xyz * dot(to, moon.xyz)) / wide;
        float far = length(off), soft = pixel / wide;
        colour += vec3(0.30, 0.36, 0.52) * 0.30 * moon.w * exp(-1.1 * max(far - 1.0, 0.0));
        float whole = (1.0 - smoothstep(1.0 - soft, 1.0 + soft, far)) * over;
        vec3 ball = off - moon.xyz * sqrt(max(1.0 - far * far, 0.0));
        float lit = smoothstep(-0.06, 0.16, dot(ball, sunward));
        float seas = 1.0 - 0.16 * smoothstep(0.75, 0.45, length(ball - normalize(vec3(0.4, 0.5, 0.2) - moon.xyz)));
        seas -= 0.13 * smoothstep(0.5, 0.3, length(ball - normalize(vec3(-0.5, 0.1, 0.4) - moon.xyz)));
        seas -= 0.10 * smoothstep(0.3, 0.2, length(ball - normalize(vec3(0.1, -0.5, -0.3) - moon.xyz)));
        vec3 bright = mix(colour, vec3(0.97, 0.96, 0.90) * seas, 0.35 + 0.65 * moon.w);
        colour = mix(colour, mix(colour + 0.02, bright, lit), whole);
    }
    // Slow gradients would have steps.
    colour += (dice(vec3(gl_FragCoord.xy, 1.0)) - 0.5) / 255.0;
    return grade ? colour : clamp(colour, 0.0, 1.0);
}
";

/// The places of the uniforms above.
pub(crate) struct Heaven([Option<glow::UniformLocation>; 5]);

impl Heaven {
    pub unsafe fn new(gl: &glow::Context, program: glow::Program) -> Self {
        let names = ["moon", "shine", "stars", "pixel", "aurora"];
        Self(names.map(|name| unsafe { gl.get_uniform_location(program, name) }))
    }

    pub unsafe fn set(&self, gl: &glow::Context, air: &Air, sight: &Sight) {
        let [moon, shine, stars, pixel, aurora] = self.0.each_ref().map(Option::as_ref);
        let night = Colours::night(air.sun.y);
        let clear = 1.0 - air.gloom;
        let at = air.moon.unwrap_or(Vec3::Y).normalize_or_zero();
        let bright = air.moon.map_or(0.0, |_| (0.3 + 0.7 * night) * clear);
        let sun = Colours::at(air.sun.y.max(0.03), air.gloom).sun;
        // After ten turns all of its waves are as at the beginning.
        let waved = air.aurora.map_or(0.0, |a| a.seconds * 0.12) % (10.0 * TAU);
        let waved = waved as f32;
        unsafe {
            gl.uniform_4_f32(moon, at.x, at.y, at.z, bright);
            gl.uniform_3_f32(shine, sun.x, sun.y, sun.z);
            gl.uniform_1_f32(stars, night * clear);
            gl.uniform_1_f32(pixel, sight.pixel());
            gl.uniform_2_f32(aurora, air.aurora(), waved);
        }
    }
}

const BACK: &str = "
in vec3 way;
uniform float alpha;
out vec4 fragment;
uniform bool bloom;
void main() {
    vec3 to = normalize(way);
    float disc = dot(to, sunward) > 0.99970 && to.y > 0.0 && shine.r > 0.3 ? 1.0 : 0.0;
    fragment = vec4(finish_colour(heaven(to)), bloom ? disc : alpha);
}";

/// Drops fall in a box around the eye, and those that leave it come in on the other side.
const RAIN_VERTEX: &str = "
uniform mat4 view_projection;
uniform vec4 around; // the eye within the box, and the height of clouds above it
uniform vec4 speed; // and how far flakes sway
uniform float pixel; // how wide one is at one metre
uniform vec4 box; // its sides, and how long drops are, in seconds
uniform mat4 roof;
uniform int roofs; // the picture with what is above, or -1
uniform sampler2DArrayShadow shadows;
uniform float flakes; // 0 for drops, or the seconds by which flakes sway
out float v_light;
out vec2 v_at;
vec3 dice(float n) {
    vec3 p = fract(vec3(n) * vec3(0.1031, 0.1130, 0.0973));
    p += dot(p, p.yzx + 33.33);
    return fract((p.xxy + p.yzz) * p.zyx);
}
void main() {
    vec3 luck = dice(float(gl_InstanceID) + 1.0);
    vec3 at = mod(luck * box.xyz - around.xyz, box.xyz) - 0.5 * box.xyz;
    float far = max(length(at), 0.3);
    vec3 along = speed.xyz * box.w * (0.7 + 0.6 * luck.y);
    vec3 side = normalize(cross(at, along) + vec3(1e-5));
    float wide = max(0.006, pixel * far);
    v_light = 0.006 / wide * smoothstep(0.5, 0.36, length(at.xz) / box.x) * smoothstep(0.8, 2.5, far);
    v_light = max(v_light * 1.6, 0.0);
    int corner = gl_VertexID;
    vec2 of = vec2(corner & 1, corner >> 1) * 2.0 - 1.0;
    v_at = vec2(0.0);
    vec3 world = at + viewer + along * float(corner >> 1) + side * wide * (float(corner & 1) - 0.5);
    if (flakes > 0.0) {
        float real = 0.012 + 0.016 * luck.y * luck.y;
        wide = max(real, 1.2 * pixel * far);
        v_light = min(1.0, 2.0 * real / wide) * smoothstep(0.5, 0.36, length(at.xz) / box.x) * smoothstep(0.4, 1.2, far);
        v_at = of;
        vec3 sway = speed.w * vec3(sin(flakes * (0.8 + luck.x) + 40.0 * luck.z), 0.0, cos(flakes * (0.7 + luck.z) + 40.0 * luck.x));
        vec3 over = normalize(cross(side, at));
        world = at + sway + viewer + wide * (side * of.x + over * of.y);
    }
    // Keep all four corners below the clouds, even for the widest flake.
    if (at.y + 1.5 * wide > around.w) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        return;
    }
    gl_Position = view_projection * vec4(world, 1.0);
    if (log_depth > 0.0) gl_Position.z = (log2(1.0 + max(gl_Position.w, 0.0)) * log_depth - 1.0) * gl_Position.w;
    if (roofs >= 0) {
        vec3 on = (roof * vec4(at + viewer + along, 1.0)).xyz * 0.5 + 0.5;
        if (texture(shadows, vec4(on.xy, float(roofs), on.z)) < 0.5) gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
    }
}";
const RAIN: &str = "
in float v_light;
in vec2 v_at;
uniform vec3 light;
uniform float flakes;
out vec4 fragment;
void main() {
    float round = 1.0 - smoothstep(0.35, 1.0, length(v_at));
    fragment = vec4(light, flakes > 0.0 ? 0.9 * v_light * round : min(v_light, 0.55));
}";

/// Sides of the box with drops, and how many there are in a downpour. The second is for those far
/// away.
const DROPS: [([f32; 3], f32); 2] = [([16.0, 14.0, 16.0], 2600.0), ([56.0, 34.0, 56.0], 7000.0)];
/// Metres around the eye where drops know of roofs.
pub(crate) const ROOFS: f32 = 30.0;

/// Where the low clouds begin above the eye. Leave out a box wholly above them.
fn rain_height(clouds: Option<&Clouds>, eye: f64, height: f32) -> Option<f32> {
    let high = clouds.map_or(height, |c| (c.at.y + c.drift.y - eye) as f32);
    (high > -0.5 * height).then_some(high)
}

/// All that is drawn behind the world, and the rain in it.
pub(crate) struct Backdrop {
    back: (glow::Program, Places, Heaven),
    rain: (glow::Program, Places),
    nothing: glow::VertexArray,
    pub clouds: clouds::Drawer,
}

/// How a picture is seen.
pub(crate) struct Sight<'a> {
    /// From places counted from the same as `viewer`.
    pub matrix: Mat4,
    pub viewer: Vec3,
    /// Where those are counted from.
    pub base: DVec3,
    pub lit: &'a Lit,
    pub log_depth: f32,
    pub alpha: f32,
    pub size: (i32, i32),
    /// Its lowest corner in what it is drawn to.
    pub corner: [i32; 2],
    pub target: Option<glow::Framebuffer>,
}

impl Sight<'_> {
    /// How wide a pixel is at one metre.
    pub fn pixel(&self) -> f32 {
        let up = self.matrix.row(1).xyz().length().max(1e-6);
        2.0 / (up * self.size.1.max(1) as f32)
    }
}

impl Backdrop {
    pub unsafe fn new(gl: &glow::Context, header: &str) -> Result<Self, String> {
        unsafe {
            let back = shader(
                gl,
                &format!("{header}{GLSL}"),
                BACK_VERTEX,
                &format!("{HEAVEN}{BACK}"),
            )?;
            let header_rain = format!("{header}uniform float log_depth;\n{GLSL}");
            let rain = shader(gl, &header_rain, RAIN_VERTEX, RAIN)?;
            Ok(Self {
                back: (back, Places::new(gl, back), Heaven::new(gl, back)),
                rain: (rain, Places::new(gl, rain)),
                nothing: gl.create_vertex_array()?,
                clouds: clouds::Drawer::new(gl, header)?,
            })
        }
    }

    /// Fills the picture, before all else.
    pub unsafe fn draw(&self, gl: &glow::Context, air: &Air, sight: &Sight) {
        let row = |i| sight.matrix.row(i);
        let [x, y, w] = [0, 1, 3].map(row);
        // Of one metre ahead: how far the sides of the picture are.
        let [right, up] = [x, y].map(|v| v.xyz() / v.xyz().length_squared().max(1e-12));
        let rays = [w.xyz().normalize_or_zero(), right, up];
        let (program, places, heaven) = &self.back;
        unsafe {
            gl.use_program(Some(*program));
            places.set(gl, Some(air), sight.viewer, sight.lit.effects.grade);
            heaven.set(gl, air, sight);
            let uniform = |name| gl.get_uniform_location(*program, name);
            let rays = rays.map(|r| r.to_array());
            gl.uniform_matrix_3_f32_slice(uniform("rays").as_ref(), false, rays.as_flattened());
            gl.uniform_1_f32(uniform("alpha").as_ref(), sight.alpha);
            gl.uniform_1_i32(
                uniform("bloom").as_ref(),
                i32::from(sight.lit.effects.bloom),
            );
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.disable(glow::BLEND);
            gl.bind_vertex_array(Some(self.nothing));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.enable(glow::DEPTH_TEST);
            gl.enable(glow::CULL_FACE);
        }
    }

    /// Over all else. `roof` looks down along the rain, and says which picture it made.
    pub unsafe fn rain(
        &self,
        gl: &glow::Context,
        (air, rain): (&Air, &Rain),
        sight: &Sight,
        roof: Option<(&Ring, i32)>,
    ) {
        let (program, places) = &self.rain;
        let eye = sight.base + sight.viewer.as_dvec3();
        let light = (sight.lit.above * 1.25 + Vec3::splat(0.08)).min(Vec3::splat(0.92));
        unsafe {
            gl.use_program(Some(*program));
            places.set(gl, Some(air), sight.viewer, sight.lit.effects.grade);
            let uniform = |name| gl.get_uniform_location(*program, name);
            let matrix = sight.matrix.to_cols_array();
            gl.uniform_matrix_4_f32_slice(uniform("view_projection").as_ref(), false, &matrix);
            gl.uniform_1_f32(uniform("log_depth").as_ref(), sight.log_depth);
            gl.uniform_3_f32(uniform("light").as_ref(), light.x, light.y, light.z);
            gl.uniform_1_f32(uniform("pixel").as_ref(), sight.pixel());
            gl.uniform_4_f32(
                uniform("speed").as_ref(),
                rain.speed.x,
                rain.speed.y,
                rain.speed.z,
                0.12 * rain.speed.with_y(0.0).length().min(1.0),
            );
            // Within a time in which nobody sees them begin anew.
            let sways = 1.0 + rain.seconds.rem_euclid(3600.0) as f32;
            let flakes = if rain.snow { sways } else { 0.0 };
            gl.uniform_1_f32(uniform("flakes").as_ref(), flakes);
            gl.uniform_1_i32(uniform("shadows").as_ref(), 1);
            gl.uniform_1_i32(uniform("roofs").as_ref(), roof.map_or(-1, |r| r.1));
            if let Some((ring, _)) = roof {
                let matrix = ring.matrix.to_cols_array();
                gl.uniform_matrix_4_f32_slice(uniform("roof").as_ref(), false, &matrix);
            }
            gl.enable(glow::BLEND);
            gl.blend_func_separate(
                glow::SRC_ALPHA,
                glow::ONE_MINUS_SRC_ALPHA,
                glow::ZERO,
                glow::ONE,
            );
            gl.depth_mask(false);
            gl.disable(glow::CULL_FACE);
            gl.bind_vertex_array(Some(self.nothing));
            for (sides, most) in DROPS {
                let [x, y, z] = sides;
                let Some(high) = rain_height(air.clouds.as_ref(), eye.y, y) else {
                    continue;
                };
                gl.uniform_4_f32(uniform("box").as_ref(), x, y, z, 0.045 + x * 0.0006);
                // In f64, as both can be large.
                let sides = Vec3::from(sides).as_dvec3();
                let eye = eye.rem_euclid(sides);
                let fallen = rain.fallen.rem_euclid(sides);
                let around = (eye - fallen).rem_euclid(sides).as_vec3();
                gl.uniform_4_f32(
                    uniform("around").as_ref(),
                    around.x,
                    around.y,
                    around.z,
                    high,
                );
                let count = (most * rain.amount.clamp(0.0, 1.0)) as i32;
                gl.draw_arrays_instanced(glow::TRIANGLE_STRIP, 0, 4, count);
            }
            gl.depth_mask(true);
            gl.enable(glow::CULL_FACE);
            gl.disable(glow::BLEND);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rain_begins_at_the_clouds_even_far_from_the_origin() {
        let clouds = Clouds {
            at: DVec3::Y * 2_000_000.0,
            drift: DVec3::Y * 0.25,
            wind: DVec3::ZERO,
            seconds: 0.0,
            cover: 1.0,
            flash: None,
        };
        let heights = |eye| DROPS.map(|(sides, _)| rain_height(Some(&clouds), eye, sides[1]));
        assert_eq!(heights(2_000_000.24), [Some(0.01); 2]);
        assert_eq!(heights(2_000_010.25), [None, Some(-10.0)]);
        assert_eq!(heights(2_000_017.25), [None; 2]);
    }

    #[test]
    fn the_light_goes_with_the_sun() {
        let at = |degrees: f32| Colours::at(degrees.to_radians().sin(), 0.0);
        let (noon, evening, night) = (at(60.0), at(4.0), at(-30.0));
        assert!(noon.zenith.z > noon.zenith.x * 3.0, "blue");
        assert!(
            evening.sun.x > evening.sun.z * 3.0 && evening.glows > 0.9,
            "red"
        );
        assert_eq!(night.sun, Vec3::ZERO);
        assert!(night.zenith.max_element() < 0.1);
        assert!(night.around.max_element() < noon.around.max_element() * 0.6);
        assert_eq!((Colours::night(0.5), Colours::night(-0.5)), (0.0, 1.0));
        // Never in a leap.
        for i in -600..600 {
            let [a, b] = [i, i + 1].map(|i| at(i as f32 * 0.15));
            assert!(a.horizon.distance(b.horizon) < 0.03 && a.sun.distance(b.sun) < 0.06);
        }
    }

    #[test]
    fn bad_weather_is_grey() {
        let [clear, bad] = [0.0, 1.0].map(|gloom| Colours::at(0.7, gloom));
        let spread = |c: Vec3| c.max_element() - c.min_element();
        assert!(spread(bad.zenith) < spread(clear.zenith) / 3.0);
        assert!(bad.sun.x < clear.sun.x / 4.0);
    }
}
