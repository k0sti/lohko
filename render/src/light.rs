//! What lights a picture: lights that shine on everything from one side, with shadows, the light
//! from all around, and lamps that light what is near them.
//!
//! Shadows are looked up in pictures from each light of how far it sees. There are three for a
//! light, each wider than the one before, so shadows are fine near the viewer and reach far.

use glam::{DMat4, DVec3, Mat4, Vec3, Vec4, Vec4Swizzles};
use glow::HasContext;

use crate::air::{Air, ROOFS};
use crate::draw::{Cutting, side_planes};

/// Lights that shine on everything, at once.
pub const LIGHTS: usize = 4;
/// Those of them that throw shadows.
pub const SHADED: usize = 2;
/// Lamps that light one picture, at once.
pub const LAMPS: usize = 16;
/// Pictures of a light.
pub(crate) const RINGS: usize = 3;
/// Pixels on a side of each.
const SIDE: i32 = 2048;

/// Shines on everything, like the sun.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// Where its rays go.
    pub to: Vec3,
    /// With its strength: 1 gives a surface right across it its own colour.
    pub colour: Vec3,
    pub shadows: bool,
}

/// Lights what is near it. It throws no shadows, so it also shines through walls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lamp {
    /// In metres, as the eye.
    pub at: DVec3,
    /// With its strength: 1 gives a surface close by its own colour.
    pub colour: Vec3,
    /// Metres after which nothing is left of it.
    pub reach: f32,
    /// Where it points and how wide it shines, in degrees from side to side. Without it, all
    /// around.
    pub cone: Option<(Vec3, f32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sky {
    /// What is behind all else, and what fog looks like.
    pub colour: Vec3,
    /// The light from all around, on what looks up and on what looks down.
    pub above: Vec3,
    pub below: Vec3,
    /// Metres after which fog hides about two thirds. 0 is none.
    pub fog: f32,
    /// At most [`LIGHTS`] count, and of those with shadows the first [`SHADED`] throw them.
    pub lights: Vec<Light>,
    /// In each picture the nearest [`LAMPS`] count, of those whose light can be seen in it.
    pub lamps: Vec<Lamp>,
    /// With it, what is behind all else is a sky with a sun, and fog looks like that.
    pub air: Option<Air>,
}

impl Default for Sky {
    /// A clear day, without shadows.
    fn default() -> Self {
        Self {
            colour: Vec3::new(0.70, 0.79, 0.88),
            above: Vec3::splat(0.54),
            below: Vec3::splat(0.30),
            fog: 0.0,
            lights: vec![Light {
                to: -Vec3::new(0.5, 0.8, 0.3),
                colour: Vec3::splat(0.55),
                shadows: false,
            }],
            lamps: Vec::new(),
            air: None,
        }
    }
}

/// How much of a cone gets darker towards its edge.
const EDGE: f32 = 0.2;

/// Lamps, as shaders want them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Lamps {
    pub count: i32,
    /// Where each is, and 1 over its reach, squared.
    pub at: [[f32; 4]; LAMPS],
    /// Where it points, and the cosine from which on it is dark.
    pub to: [[f32; 4]; LAMPS],
    /// Its colour, and the cosine from which on it is as bright as it gets.
    pub colours: [[f32; 4]; LAMPS],
}

impl Lamps {
    /// `planes` are the sides of what is seen, facing inward and counted from `base`, as places are
    /// in shaders. The nearest to the eye come first.
    pub fn new(sky: &Sky, eye: DVec3, base: DVec3, planes: &[Vec4]) -> Self {
        let mut all = Self::default();
        if sky.lamps.is_empty() {
            return all;
        }
        let place = |lamp: &Lamp| (lamp.at - base).as_vec3();
        let seen = |lamp: &&Lamp| {
            let at = place(lamp).extend(1.0);
            let inside = |p: &Vec4| p.dot(at) + lamp.reach * p.xyz().length() > 0.0;
            lamp.reach > 0.0 && planes.iter().all(inside)
        };
        let mut lamps: Vec<&Lamp> = sky.lamps.iter().filter(seen).collect();
        let far = |lamp: &Lamp| lamp.at.distance(eye) - f64::from(lamp.reach);
        lamps.sort_by(|a, b| far(a).total_cmp(&far(b)));
        lamps.truncate(LAMPS);
        all.count = lamps.len() as i32;
        for (i, lamp) in lamps.into_iter().enumerate() {
            all.at[i] = place(lamp).extend(lamp.reach.powi(-2)).to_array();
            // All around is a cone that nothing is outside of.
            let (to, dark, bright) = match lamp.cone {
                Some((to, wide)) => {
                    let half = wide.to_radians() / 2.0;
                    let to = to.try_normalize().unwrap_or(Vec3::NEG_Y);
                    (to, half.cos(), (half * (1.0 - EDGE)).cos())
                }
                None => (Vec3::ZERO, -2.0, -1.0),
            };
            all.to[i] = to.extend(dark).to_array();
            all.colours[i] = lamp.colour.extend(bright).to_array();
        }
        all
    }
}

/// From where one looks at what throws shadows.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ring {
    pub matrix: Mat4,
    /// How wide a pixel is, in metres.
    pub pixel: f32,
}

/// The light of one picture, as shaders want it.
#[derive(Clone)]
pub(crate) struct Lit {
    /// Do pictures tell in their alpha how much light falls on things?
    pub tells: bool,
    pub wind: [f32; 4],
    pub effects: crate::effects::Effects,
    pub detail: f32,
    pub wet: f32,
    pub land: bool,
    /// Is it for a filter that draws all in its own way?
    pub styled: bool,
    pub colour: Vec3,
    pub above: Vec3,
    pub below: Vec3,
    pub fog: f32,
    /// Those with shadows first.
    pub from: [[f32; 3]; LIGHTS],
    pub colours: [[f32; 3]; LIGHTS],
    pub lights: i32,
    /// [`RINGS`] for each light with shadows.
    pub rings: Vec<Ring>,
    /// What keeps the rain off, seen from where it comes from.
    pub roof: Option<Ring>,
    pub lamps: Lamps,
    pub air: Option<Air>,
    /// The eye, counted as places in shaders.
    pub viewer: Vec3,
    /// Where places in shaders count from, within a square that waves repeat in, and the time.
    pub waves: [f32; 4],
    /// How the first light sees the picture of the clouds before it, if there is one.
    pub veil: Option<Mat4>,
    /// What isn't drawn, but in the pictures of the lights.
    pub cut: Option<Cutting>,
}

/// Metres after which waves on water are the same again.
pub(crate) const WAVES: f64 = 64.0;

impl Lit {
    /// Without lamps yet. `seen` tells how to look at the shadows of a light, or gives nothing if
    /// there are none.
    pub fn new(sky: &Sky, seen: impl Fn(Vec3) -> Option<[Ring; RINGS]>) -> Self {
        let mut lights: Vec<&Light> = shaded(sky).collect();
        let shades = lights.len();
        let others = |l: &&Light| !lights.iter().any(|s| std::ptr::eq(*s, *l));
        let others: Vec<&Light> = sky.lights.iter().filter(others).collect();
        lights.extend(others);
        lights.truncate(LIGHTS);
        let mut all = Self {
            colour: sky.colour,
            above: sky.above,
            below: sky.below,
            fog: sky.fog,
            from: Default::default(),
            colours: Default::default(),
            lights: lights.len() as i32,
            rings: Vec::new(),
            roof: None,
            tells: false,
            wind: [0.; 4],
            effects: Default::default(),
            detail: 1.0,
            wet: 0.0,
            land: false,
            styled: false,
            lamps: Lamps::default(),
            air: sky.air.clone(),
            viewer: Vec3::ZERO,
            waves: [0.0; 4],
            veil: None,
            cut: None,
        };
        for (i, light) in lights.iter().enumerate() {
            let to = light.to.try_normalize().unwrap_or(Vec3::NEG_Y);
            all.from[i] = (-to).to_array();
            all.colours[i] = light.colour.to_array();
            if i < shades {
                all.rings.extend(seen(to).into_iter().flatten());
            }
        }
        all
    }
}

/// The lights that throw shadows.
fn shaded(sky: &Sky) -> impl Iterator<Item = &Light> {
    sky.lights.iter().filter(|l| l.shadows).take(SHADED)
}

/// A ball around something: its middle and how far it reaches.
pub(crate) type Ball = (Vec3, f32);

/// How deep in a view all of these are: the nearest and the farthest. None if all are outside.
pub(crate) fn depths(view: Mat4, balls: impl Iterator<Item = Ball>) -> Option<[f32; 2]> {
    let [near, far] = View::new(view)?.ends.map(|v| v as f32);
    let w: Vec4 = view.row(3);
    let scale = w.truncate().length();
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for (middle, reach) in balls {
        let deep = w.dot(middle.extend(1.0)) / scale;
        (lo, hi) = (lo.min(deep - reach), hi.max(deep + reach));
    }
    let (lo, hi) = (lo.max(near), hi.min(far));
    // In steps, so that shadows don't swim while something moves at the edge.
    let step = |v: f32, up: fn(f32) -> f32| (up(v.log2() * 2.0) / 2.0).exp2();
    (lo < hi).then(|| [step(lo, f32::floor).max(near), step(hi, f32::ceil).min(far)])
}

/// A picture's own view, as its corners. In f64, as its far side may be very far.
struct View {
    /// Four at the near side and four at the far one.
    corners: [[DVec3; 4]; 2],
    ends: [f64; 2],
}

impl View {
    /// None for a view without perspective.
    fn new(view: Mat4) -> Option<Self> {
        let view = view.as_dmat4();
        let back = view.inverse();
        let corners = [-1.0, 1.0].map(|z| {
            [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)]
                .map(|(x, y)| back.project_point3(DVec3::new(x, y, z)))
        });
        let w = view.row(3);
        let scale = w.truncate().length();
        let ends = corners.map(|c| w.dot(c[0].extend(1.0)) / scale);
        let fits = scale > 0.0 && ends[0] > 0.0 && ends[1] > ends[0] && ends[1].is_finite();
        fits.then_some(Self { corners, ends })
    }

    /// A ball around what is seen between two depths.
    fn ball(&self, [from, to]: [f64; 2]) -> (DVec3, f64) {
        let at = |deep: f64| {
            let part = (deep - self.ends[0]) / (self.ends[1] - self.ends[0]);
            let [near, far] = &self.corners;
            [0, 1, 2, 3].map(|i| near[i].lerp(far[i], part))
        };
        let all = [at(from), at(to)];
        let middle = all.iter().flatten().sum::<DVec3>() / 8.0;
        let reach = all.iter().flatten().map(|c| c.distance(middle));
        (middle, reach.fold(0.0, f64::max))
    }
}

/// How a light that shines this way sees what is between two depths of a view.
pub(crate) fn rings(view: Mat4, [near, far]: [f32; 2], to: Vec3) -> Option<[Ring; RINGS]> {
    let seen = View::new(view)?;
    let (near, far) = (f64::from(near), f64::from(far));
    let side = if to.y.abs() > 0.99 {
        DVec3::X
    } else {
        DVec3::Y
    };
    let turn = DMat4::look_to_rh(DVec3::ZERO, to.as_dvec3(), side);
    let split = |i: usize| {
        let part = i as f64 / RINGS as f64;
        let even = near + (far - near) * part;
        // Between even steps and steps that grow with the distance.
        0.4 * even + 0.6 * near * (far / near).powf(part)
    };
    Some(std::array::from_fn(|i| {
        let (middle, reach) = seen.ball([split(i), split(i + 1)]);
        // Always as large while the view only turns and moves.
        let step = (reach.log2().floor() - 5.0).exp2();
        let reach = (reach / step).ceil() * step * (1.0 + 8.0 / f64::from(SIDE));
        let pixel = reach * 2.0 / f64::from(SIDE);
        // By whole pixels, or edges would crawl as one moves.
        let at = turn.transform_point3(middle);
        let at = DVec3::new((at.x / pixel).round(), (at.y / pixel).round(), at.z / pixel) * pixel;
        // What is nearer to the light than this counts as if it were here.
        let seen = DMat4::orthographic_rh_gl(-reach, reach, -reach, reach, -2.0 * reach, reach);
        Ring {
            matrix: (seen * DMat4::from_translation(-at) * turn).as_mat4(),
            pixel: pixel as f32,
        }
    }))
}

/// The sides of what a light sees with `matrix`. What is nearer to the light than all of its
/// picture still throws a shadow in there.
pub(crate) fn casting_planes(matrix: Mat4) -> [Vec4; 5] {
    let [a, b, c, d, _] = side_planes(matrix);
    [a, b, c, d, matrix.row(3) - matrix.row(2)]
}

/// How the rain sees what is around the eye.
pub(crate) fn roof(eye: Vec3, speed: Vec3) -> Ring {
    let to = speed.try_normalize().unwrap_or(Vec3::NEG_Y);
    let turn = Mat4::look_to_rh(Vec3::ZERO, to, Vec3::X);
    let pixel = 2.0 * ROOFS / SIDE as f32;
    let at = turn.transform_point3(eye);
    let at = Vec3::new((at.x / pixel).round(), (at.y / pixel).round(), at.z / pixel) * pixel;
    let seen = Mat4::orthographic_rh_gl(-ROOFS, ROOFS, -ROOFS, ROOFS, -3.0 * ROOFS, 2.0 * ROOFS);
    Ring {
        matrix: seen * Mat4::from_translation(-at) * turn,
        pixel,
    }
}

/// The pictures themselves.
pub(crate) struct Shadows {
    texture: glow::Texture,
    framebuffer: glow::Framebuffer,
    layers: i32,
}

impl Shadows {
    /// How many pictures a sky needs.
    pub fn layers(sky: &Sky) -> i32 {
        let rain = sky.air.as_ref().is_some_and(|a| a.rain.is_some());
        (shaded(sky).count() * RINGS) as i32 + i32::from(rain)
    }

    pub unsafe fn new(gl: &glow::Context, layers: i32) -> Result<Self, String> {
        unsafe {
            let texture = gl.create_texture()?;
            let framebuffer = gl.create_framebuffer()?;
            let kind = glow::TEXTURE_2D_ARRAY;
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(kind, Some(texture));
            let format = glow::DEPTH_COMPONENT16;
            if gl.version().is_embedded {
                // glow 0.16 mixes up the numbers of `tex_image_3d` in a browser.
                gl.tex_storage_3d(kind, 1, format, SIDE, SIDE, layers);
            } else {
                let (of, ty) = (glow::DEPTH_COMPONENT, glow::UNSIGNED_SHORT);
                let none = glow::PixelUnpackData::Slice(None);
                gl.tex_image_3d(kind, 0, format as i32, SIDE, SIDE, layers, 0, of, ty, none);
            }
            for (name, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_COMPARE_MODE, glow::COMPARE_REF_TO_TEXTURE),
                (glow::TEXTURE_COMPARE_FUNC, glow::LEQUAL),
            ] {
                gl.tex_parameter_i32(kind, name, value as i32);
            }
            gl.bind_texture(kind, None);
            gl.active_texture(glow::TEXTURE0);
            let all = Self {
                texture,
                framebuffer,
                layers,
            };
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
            gl.draw_buffers(&[glow::NONE]);
            gl.read_buffer(glow::NONE);
            all.onto(gl, 0);
            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            if status != glow::FRAMEBUFFER_COMPLETE {
                all.free(gl);
                return Err(format!("no shadows: {status:#x}"));
            }
            Ok(all)
        }
    }

    unsafe fn onto(&self, gl: &glow::Context, layer: i32) {
        let texture = Some(self.texture);
        let (to, part) = (glow::FRAMEBUFFER, glow::DEPTH_ATTACHMENT);
        unsafe { gl.framebuffer_texture_layer(to, part, texture, 0, layer) };
    }

    /// Draws all pictures, leaves them where shaders look for them and goes `back` to a target.
    pub unsafe fn draw<'a>(
        &self,
        gl: &glow::Context,
        rings: impl Iterator<Item = &'a Ring>,
        back: Option<glow::Framebuffer>,
        casts: impl Fn(&Ring),
    ) {
        unsafe {
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D_ARRAY, None);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.framebuffer));
            gl.viewport(0, 0, SIDE, SIDE);
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::BLEND);
            gl.enable(glow::DEPTH_TEST);
            gl.depth_mask(true);
            gl.depth_func(glow::LEQUAL);
            // Pushed away from the light, or surfaces would shade themselves.
            gl.enable(glow::POLYGON_OFFSET_FILL);
            gl.polygon_offset(1.5, 2.0);
            for (layer, ring) in (0..self.layers).zip(rings) {
                self.onto(gl, layer);
                gl.clear(glow::DEPTH_BUFFER_BIT);
                casts(ring);
            }
            gl.disable(glow::POLYGON_OFFSET_FILL);
            gl.bind_framebuffer(glow::FRAMEBUFFER, back);
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D_ARRAY, Some(self.texture));
            gl.active_texture(glow::TEXTURE0);
        }
    }

    pub unsafe fn free(self, gl: &glow::Context) {
        unsafe {
            gl.delete_framebuffer(self.framebuffer);
            gl.delete_texture(self.texture);
        }
    }
}

/// A ball around points.
pub(crate) fn ball(points: impl Iterator<Item = [f32; 3]> + Clone) -> Ball {
    let points = points.map(Vec3::from);
    let none = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    let (lo, hi) = points.clone().fold(none, |(l, h), p| (l.min(p), h.max(p)));
    if lo.x > hi.x {
        return (Vec3::ZERO, 0.0);
    }
    let middle = (lo + hi) / 2.0;
    (middle, points.fold(0.0, |r, p| r.max(p.distance(middle))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(eye: Vec3, at: Vec3) -> Mat4 {
        Mat4::perspective_rh_gl(0.8, 1.6, 0.05, 5000.0) * Mat4::look_at_rh(eye, at, Vec3::Y)
    }

    #[test]
    fn all_that_is_seen_is_in_a_ring() {
        let view = view(Vec3::new(3.0, 8.0, 12.0), Vec3::ZERO);
        let depths = depths(
            view,
            [(Vec3::ZERO, 10.0), (Vec3::X * 40.0, 1.0)].into_iter(),
        );
        let [near, far] = depths.unwrap();
        assert!(near < 5.0 && far > 25.0 && far < 60.0, "{near} {far}");
        let to = Vec3::new(-0.5, -0.8, -0.3).normalize();
        let rings = rings(view, [near, far], to).unwrap();
        assert!(rings[0].pixel < rings[1].pixel && rings[1].pixel < rings[2].pixel);
        let back = view.as_dmat4().inverse();
        for i in 0..1000 {
            let part = |by: f64| (f64::from(i) * by).fract() * 2.0 - 1.0;
            let deep = f64::from(near) + f64::from(far - near) * (part(0.777) / 2.0 + 0.5);
            // A place on the screen at that depth.
            let ends =
                [-1.0, 1.0].map(|z| back.project_point3(DVec3::new(part(0.618), part(0.414), z)));
            let at = ends[0]
                .lerp(ends[1], (deep - 0.05) / (5000.0 - 0.05))
                .as_vec3();
            let inside = |r: &Ring| r.matrix.project_point3(at).abs().max_element() <= 1.0;
            assert!(rings.iter().any(inside), "{at} at {deep}");
        }
    }

    #[test]
    fn rings_stay_as_large_and_move_by_whole_pixels() {
        let to = Vec3::new(0.2, -1.0, 0.4).normalize();
        let of = |x: f32| {
            let eye = Vec3::new(x, 2.0, 5.0 + x);
            rings(view(eye, eye + Vec3::new(x, -0.3, -1.0)), [1.0, 50.0], to).unwrap()
        };
        let first = of(0.0);
        for i in 1..50 {
            for (a, b) in first.iter().zip(of(i as f32 * 0.037)) {
                assert_eq!(a.pixel, b.pixel);
                let moved = (a.matrix.w_axis - b.matrix.w_axis).truncate() * SIDE as f32 / 2.0;
                for v in [moved.x, moved.y] {
                    assert!((v - v.round()).abs() < 0.02, "{v}");
                }
            }
        }
    }

    #[test]
    fn what_is_behind_has_no_depth() {
        let view = view(Vec3::ZERO, Vec3::NEG_Z);
        assert_eq!(depths(view, [(Vec3::Z * 10.0, 2.0)].into_iter()), None);
        assert_eq!(depths(view, std::iter::empty()), None);
        assert_eq!(
            depths(Mat4::IDENTITY, [(Vec3::ZERO, 1.0)].into_iter()),
            None
        );
    }

    #[test]
    fn only_so_many_lights_count() {
        let light = |x: f32, shadows| Light {
            to: Vec3::new(x, -1.0, 0.0),
            colour: Vec3::splat(x),
            shadows,
        };
        let lights = vec![
            light(1.0, false),
            light(2.0, true),
            light(3.0, true),
            light(4.0, true),
            light(5.0, false),
        ];
        let sky = Sky {
            lights,
            ..Sky::default()
        };
        let lit = Lit::new(&sky, |to| {
            rings(view(Vec3::ZERO, Vec3::NEG_Z), [1.0, 9.0], to)
        });
        assert_eq!((lit.lights, lit.rings.len()), (4, 6));
        assert_eq!(lit.colours.map(|c| c[0]), [2.0, 3.0, 1.0, 4.0]);
        assert_eq!(Shadows::layers(&sky), 6);
        assert_eq!(Shadows::layers(&Sky::default()), 0);
    }

    fn lamp(at: [f64; 3], reach: f32) -> Lamp {
        Lamp {
            at: at.into(),
            colour: Vec3::ONE,
            reach,
            cone: None,
        }
    }

    fn with(lamps: Vec<Lamp>) -> Sky {
        Sky {
            lamps,
            ..Sky::default()
        }
    }

    #[test]
    fn the_nearest_lamps_count() {
        let sky = with(
            (1..=40)
                .rev()
                .map(|i| lamp([0.0, 0.0, -f64::from(i)], 1.0))
                .collect(),
        );
        let lamps = Lamps::new(&sky, DVec3::ZERO, DVec3::ZERO, &[]);
        assert_eq!(lamps.count, LAMPS as i32);
        let far: Vec<f32> = lamps.at.iter().map(|at| -at[2]).collect();
        let wanted: Vec<f32> = (1..=LAMPS).map(|i| i as f32).collect();
        assert_eq!(far, wanted);
        // Close to the eye they are exact, however far away from the middle of the world.
        let away = DVec3::X * 4e6;
        let sky = with(vec![lamp([4e6 + 0.25, 0.0, 0.0], 2.0)]);
        let lamps = Lamps::new(&sky, away, away, &[]);
        assert_eq!(lamps.at[0], [0.25, 0.0, 0.0, 0.25]);
    }

    #[test]
    fn lamps_whose_light_is_not_seen_are_left_out() {
        // Only what is before z = 0 is seen, and planes need not have a length of 1.
        let plane = [Vec4::new(0.0, 0.0, -3.0, 0.0)];
        let count = |z: f64| {
            let sky = with(vec![lamp([0.0, 0.0, z], 2.0)]);
            Lamps::new(&sky, DVec3::ZERO, DVec3::ZERO, &plane).count
        };
        // One behind it still lights what is before it.
        assert_eq!([-5.0, 1.9, 2.1].map(count), [1, 1, 0]);
    }

    #[test]
    fn a_cone_gets_dark_towards_its_edge() {
        let cone = Lamp {
            cone: Some((Vec3::NEG_Y * 3.0, 90.0)),
            ..lamp([0.0; 3], 5.0)
        };
        let lamps = Lamps::new(&with(vec![cone]), DVec3::ZERO, DVec3::ZERO, &[]);
        let ([x, y, z, dark], bright) = (lamps.to[0], lamps.colours[0][3]);
        assert_eq!([x, y, z], [0.0, -1.0, 0.0]);
        assert!((dark - 0.5f32.sqrt()).abs() < 1e-6);
        assert!(bright > dark && bright < 1.0);
    }
}
