//! One instance per group. Only the shader knows about individual particles.

use glam::{DVec3, Vec3, Vec4Swizzles};
use glow::HasContext;

use crate::{
    draw::{Pass, depth, side_planes},
    light::Sky,
    shader,
};

const GROUPS: usize = 192;
const EACH: u8 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    Smoke,
}

#[derive(Clone, Copy, Debug)]
pub struct Group {
    pub at: DVec3,
    pub kind: Kind,
    pub seed: u32,
    pub count: u8,
    pub reach: f32,
    pub width: f32,
    pub colour: Vec3,
    pub drift: Vec3,
}

const VERTEX: &str = "
layout(location=0) in vec2 corner;
layout(location=1) in vec4 source;
layout(location=2) in vec4 shape;
layout(location=3) in vec4 paint;
layout(location=4) in vec3 drift;
uniform mat4 view;
uniform vec2 lens;
uniform float time;
uniform vec3 light;
uniform vec4 fog;
out vec2 uv;
flat out vec4 tint;
flat out vec2 depth;
flat out int kind;

uint mix_bits(uint v) {
    v ^= v >> 16;
    v *= 0x7feb352du;
    v ^= v >> 15;
    v *= 0x846ca68bu;
    return v ^ (v >> 16);
}

void main() {
    int i = gl_VertexID / 6;
    if (float(i) >= shape.x) {
        gl_Position = vec4(2.0,2.0,2.0,1.0);
        return;
    }
    kind = int(source.w);
    uint seed = mix_bits(uint(shape.w) + uint(i));
    vec4 r = vec4(uvec4(seed,seed>>8,seed>>16,seed>>24) & 255u) / 255.0;
    float phase = r.y * 6.283185;
    float reach = shape.y;
    float width = shape.z;
    vec3 at = source.xyz;
    vec3 colour = paint.rgb * light;
    float alpha, size, angle;

    float age = fract(time * 0.21 + (float(i) + r.x * 0.55) / shape.x);
    at.y += reach * age;
    at += drift * age * age;
    at.xz += width * (0.15 + age) * vec2(sin(phase + age * 4.0),cos(phase + age * 3.0));
    size = width * (0.37 + age * 1.35) * (0.82 + 0.4 * r.z);
    angle = phase + age;
    alpha = 0.56 * smoothstep(0.0,0.12,age) * (1.0 - smoothstep(0.28,1.0,age));
    colour *= 0.88 + 0.23 * r.w;

    float far = length(at);
    float haze = exp(-far * fog.w);
    tint = vec4(mix(fog.rgb, colour, haze), alpha * paint.w);
    float c = cos(angle), s = sin(angle);
    uv = corner;
    gl_Position = view * vec4(at, 1.0);
    gl_Position.xy += lens * (mat2(c,s,-s,c) * corner) * size;
    depth = vec2(gl_Position.w, 1.0 / max(0.03, size));
    gl_Position.z = 0.0;
}";

const FRAGMENT: &str = "
uniform sampler2D land;
uniform vec2 origin;
uniform vec3 scale;
in vec2 uv;
flat in vec4 tint;
flat in vec2 depth;
flat in int kind;
out vec4 fragment;
void main() {
    float a = max(0.0, 1.0 - dot(uv, uv));
    a *= a;
    float z = texelFetch(land, ivec2(gl_FragCoord.xy - origin), 0).r;
    float metres = scale.z > 0.0 ? exp2(z * scale.z) - 1.0 : scale.y / (2.0*z - 1.0 - scale.x);
    float soft = clamp((metres - depth.x) * depth.y, 0.0, 1.0);
    fragment = vec4(tint.rgb, tint.a * a * soft);
}";

type Instance = [[f32; 4]; 4];

fn nearest(groups: &[Group], pass: &Pass, ease: f32) -> Vec<Instance> {
    let Some(chunks) = &pass.chunks else {
        return Vec::new();
    };
    let planes = side_planes(pass.view_projection).map(|p| p / p.xyz().length());
    let mut found = Vec::new();
    for g in groups {
        let at = (g.at - chunks.eye).as_vec3();
        let far = at.length();
        let radius = g.reach + g.width * 3.0 + g.drift.length();
        if g.count == 0 || far > 160.0 || planes.iter().any(|p| p.dot(at.extend(1.0)) < -radius) {
            continue;
        }
        let count = g.count.min(EACH);
        let count = if ease < 0.7 { count.div_ceil(2) } else { count };
        let fade = ((160.0 - far) / 35.0).clamp(0.0, 1.0);
        let data = [
            at.extend(g.kind as u8 as f32).to_array(),
            [count as f32, g.reach, g.width, (g.seed & 0xffffff) as f32],
            g.colour.extend(fade).to_array(),
            g.drift.extend(0.0).to_array(),
        ];
        found.push((far, data));
    }
    found.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    found
        .into_iter()
        .take(GROUPS)
        .rev()
        .map(|(_, data)| data)
        .collect()
}

pub struct Particles {
    program: glow::Program,
    uniforms: [Option<glow::UniformLocation>; 7],
    array: glow::VertexArray,
    buffer: glow::Buffer,
    copy: glow::Framebuffer,
    depths: glow::Texture,
    size: [i32; 2],
}

impl Particles {
    pub(crate) unsafe fn new(gl: &glow::Context, header: &str) -> Result<Self, String> {
        unsafe {
            let program = shader(gl, header, VERTEX, FRAGMENT)?;
            let uniforms = ["view", "lens", "time", "light", "fog", "origin", "scale"]
                .map(|name| gl.get_uniform_location(program, name));
            let array = gl.create_vertex_array()?;
            gl.bind_vertex_array(Some(array));
            // WebGL needs one attribute that advances with each vertex.
            let quad = [
                [-1.0f32, -1.0],
                [1.0, -1.0],
                [1.0, 1.0],
                [-1.0, -1.0],
                [1.0, 1.0],
                [-1.0, 1.0],
            ];
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(gl.create_buffer()?));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                bytemuck::cast_slice(&quad.repeat(EACH.into())),
                glow::STATIC_DRAW,
            );
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 0, 0);
            let buffer = gl.create_buffer()?;
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
            for i in 1..=4 {
                gl.enable_vertex_attrib_array(i);
                gl.vertex_attrib_pointer_f32(i, 4, glow::FLOAT, false, 64, (i as i32 - 1) * 16);
                gl.vertex_attrib_divisor(i, 1);
            }
            gl.bind_vertex_array(None);
            Ok(Self {
                program,
                uniforms,
                array,
                buffer,
                copy: gl.create_framebuffer()?,
                depths: gl.create_texture()?,
                size: [0, 0],
            })
        }
    }

    // A view with a filter already has this copy.
    unsafe fn copy(&mut self, gl: &glow::Context, [x, y, w, h]: [i32; 4]) -> glow::Texture {
        unsafe {
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.copy));
            if self.size != [w, h] {
                self.size = [w, h];
                let t = glow::TEXTURE_2D;
                gl.bind_texture(t, Some(self.depths));
                // Browsers back the canvas with packed depth and stencil, even
                // when only depth was requested. A blit needs the same format.
                let (format, attachment, channels, ty) = if gl.version().is_embedded {
                    (
                        glow::DEPTH24_STENCIL8,
                        glow::DEPTH_STENCIL_ATTACHMENT,
                        glow::DEPTH_STENCIL,
                        glow::UNSIGNED_INT_24_8,
                    )
                } else {
                    (
                        glow::DEPTH_COMPONENT24,
                        glow::DEPTH_ATTACHMENT,
                        glow::DEPTH_COMPONENT,
                        glow::UNSIGNED_INT,
                    )
                };
                gl.tex_image_2d(
                    t,
                    0,
                    format as i32,
                    w,
                    h,
                    0,
                    channels,
                    ty,
                    glow::PixelUnpackData::Slice(None),
                );
                gl.tex_parameter_i32(t, glow::TEXTURE_MIN_FILTER, glow::NEAREST as i32);
                gl.tex_parameter_i32(t, glow::TEXTURE_MAG_FILTER, glow::NEAREST as i32);
                gl.framebuffer_texture_2d(
                    glow::DRAW_FRAMEBUFFER,
                    attachment,
                    t,
                    Some(self.depths),
                    0,
                );
                gl.draw_buffers(&[glow::NONE]);
            }
            gl.blit_framebuffer(
                x,
                y,
                x + w,
                y + h,
                0,
                0,
                w,
                h,
                glow::DEPTH_BUFFER_BIT,
                glow::NEAREST,
            );
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, None);
            self.depths
        }
    }
}

/// Made anew for each eye. Places count from the same corner as the chunks.
#[derive(Default)]
pub struct Groups {
    pub all: Vec<Group>,
    pub seconds: f32,
    pub ease: f32,
}

impl Particles {
    pub(crate) unsafe fn draw(
        &mut self,
        gl: &glow::Context,
        pass: &Pass,
        part: [i32; 4],
        sky: &Sky,
        groups: &Groups,
        resolved: Option<glow::Texture>,
    ) {
        if groups.seconds == 0.0 || groups.all.is_empty() || part[2] <= 0 || part[3] <= 0 {
            return;
        }
        let instances = nearest(&groups.all, pass, groups.ease);
        if instances.is_empty() {
            return;
        }
        let space = pass.chunks.as_ref().map(|c| (c.size, c.haze));
        let (haze, log) = depth(space, sky.fog, sky.air.is_some());
        let matrix = pass.view_projection;
        let [x, y, z, w] = [0, 1, 2, 3].map(|i| matrix.row(i));
        let shift = z.xyz().dot(w.xyz());
        let scale = z.w - shift * w.w;
        let ambient = sky.above.lerp(sky.below, 0.3);
        let light = sky
            .lights
            .iter()
            .fold(ambient, |sum, l| sum + 0.8 * l.colour)
            .min(Vec3::splat(1.2));
        unsafe {
            gl.active_texture(glow::TEXTURE0);
            let depths = resolved.unwrap_or_else(|| self.copy(gl, part));
            gl.bind_texture(glow::TEXTURE_2D, Some(depths));
            let u = |i: usize| self.uniforms[i].as_ref();
            gl.use_program(Some(self.program));
            gl.uniform_matrix_4_f32_slice(u(0), false, &matrix.to_cols_array());
            gl.uniform_2_f32(u(1), x.xyz().length(), y.xyz().length());
            gl.uniform_1_f32(u(2), groups.seconds);
            gl.uniform_3_f32_slice(u(3), &light.to_array());
            gl.uniform_4_f32_slice(u(4), &sky.colour.extend(haze).to_array());
            gl.uniform_2_f32(u(5), part[0] as f32, part[1] as f32);
            gl.uniform_3_f32(u(6), shift, scale, if log > 0.0 { 2.0 / log } else { 0.0 });
            gl.bind_vertex_array(Some(self.array));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.buffer));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                bytemuck::cast_slice(&instances),
                glow::STREAM_DRAW,
            );
            gl.disable(glow::DEPTH_TEST);
            gl.enable(glow::BLEND);
            gl.blend_func_separate(
                glow::SRC_ALPHA,
                glow::ONE_MINUS_SRC_ALPHA,
                glow::ZERO,
                glow::ONE,
            );
            let most = instances.iter().map(|v| v[1][0] as i32).max().unwrap_or(0);
            gl.draw_arrays_instanced(glow::TRIANGLES, 0, 6 * most, instances.len() as i32);
            gl.disable(glow::BLEND);
            gl.bind_vertex_array(None);
            gl.bind_texture(glow::TEXTURE_2D, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::Chunks;
    use glam::Mat4;

    #[test]
    fn closest_groups_stay_and_the_farthest_draw_first() {
        let eye = DVec3::splat(2_000_000.0);
        let pass = Pass {
            view_projection: Mat4::perspective_rh_gl(1.0, 1.0, 0.1, 500.0),
            chunks: Some(Chunks {
                eye,
                keys: &[],
                borders: &[],
                size: 1.0,
                haze: false,
                tint_lod: false,
                edges: false,
                smooth: 1.0,
                plants: false,
                walls: false,
                cut: None,
            }),
        };
        let groups: Vec<_> = (1..=GROUPS + 5)
            .rev()
            .map(|n| Group {
                at: eye - DVec3::Z * n as f64 / 4.0,
                kind: Kind::Smoke,
                seed: n as u32,
                count: 8,
                reach: 4.0,
                width: 1.0,
                colour: Vec3::ONE,
                drift: Vec3::ZERO,
            })
            .collect();
        let all = nearest(&groups, &pass, 0.7);
        assert_eq!(all.len(), GROUPS);
        assert_eq!(all[0][1], [8.0, 4.0, 1.0, GROUPS as f32]);
        assert_eq!(
            nearest(&groups, &pass, 0.69).last().unwrap()[1],
            [4.0, 4.0, 1.0, 1.0]
        );
    }
}
