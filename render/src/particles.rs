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
    Butterfly,
    Bee,
    Firefly,
    Dragonfly,
    Midge,
    Spark,
    Dust,
    Burst,
    Exhaust,
    Ember,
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
    /// For a single burst, 0 to 1 from its start to its end.
    pub age: f32,
}

/// A single footprint. The two half axes lie in the plane of the ground.
#[derive(Clone, Copy, Debug)]
pub struct Sole {
    pub at: DVec3,
    pub across: Vec3,
    pub along: Vec3,
    pub colour: Vec3,
    pub alpha: f32,
}

const VERTEX: &str = "
layout(location=0) in vec2 corner;
layout(location=1) in vec4 source;
layout(location=2) in vec4 shape;
layout(location=3) in vec4 paint;
layout(location=4) in vec4 drift;
uniform mat4 view;
uniform vec2 lens;
uniform vec3 scale;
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
    kind = int(source.w);
    if (kind == -1) {
        uv = corner;
        tint = vec4(paint.rgb * light, paint.a);
        vec3 at = source.xyz + corner.x*shape.xyz + corner.y*drift.xyz;
        gl_Position = view * vec4(at, 1.0);
        if (scale.z > 0.0) {
            gl_Position.z = (log2(1.0 + max(gl_Position.w,0.0))*scale.z - 1.0)*gl_Position.w;
        }
        return;
    }
    int i = gl_VertexID / 6;
    if (float(i) >= shape.x) {
        gl_Position = vec4(2.0,2.0,2.0,1.0);
        return;
    }
    uint seed = mix_bits(uint(shape.w) + uint(i));
    vec4 r = vec4(uvec4(seed,seed>>8,seed>>16,seed>>24) & 255u) / 255.0;
    float phase = r.y * 6.283185;
    float reach = shape.y;
    float width = shape.z;
    vec3 at = source.xyz;
    vec3 colour = paint.rgb * light;
    float alpha, size, angle;

    if (kind == 10) {
        // Fast opening, then gravity. The source itself also sinks with the burst.
        float age = drift.w;
        float open = 1.0 - pow(max(0.0,1.0-age*2.7),3.0);
        float fall = age * age;
        at.xz += width * (1.2 + 3.2*r.x) * open * vec2(sin(phase), cos(phase));
        at.y += width * ((2.5*r.z-1.6)*open - (4.1 + 1.7*r.x)*fall);
        at += drift.xyz * fall;
        float glitter = smoothstep(0.72,1.0,sin(age*(75.0+45.0*r.x)+phase));
        size = width * (0.13 + 0.13*r.w + 0.11*glitter) * (1.0-0.42*age);
        angle = 0.14*sin(phase);
        colour = mix(paint.rgb, vec3(1.0,0.72,0.22), step(0.74,r.w));
        colour += vec3(0.7)*glitter;
        alpha = (1.0 + glitter)*smoothstep(0.0,0.09,age)*(1.0-smoothstep(0.42,0.84+0.16*r.w,age));
    } else if (kind == 0 || kind >= 6) {
        float speed = kind == 9 ? 0.94 : kind == 7 ? 0.78 : kind == 6 ? 0.56 : 0.21;
        float spacing = kind == 0 ? 1.0/shape.x : 0.618034;
        float age = fract(time * speed + float(i)*spacing + fract(shape.w * 0.000173));
        if (kind == 8) age = drift.w;
        at.y += reach * age * (0.82 + 0.36*r.z);
        at += drift.xyz * (kind == 7 || kind == 9 ? age : age*age);
        float sway = kind == 8 ? 0.3 : 1.8;
        vec2 way = vec2(sin(phase + age * sway),cos(phase + age * sway));
        at.xz += width * (0.15 + age) * way;
        size = width * (0.37 + age * 1.02) * (0.82 + 0.4 * r.z);
        angle = phase + age;
        alpha = 0.68 * smoothstep(0.0,0.12,age) * (1.0 - smoothstep(0.34,0.94,age));
        colour *= 0.88 + 0.23 * r.w;
        if (kind == 0) {
            // Even spacing in time. Keep the stream together until it has risen
            // clear of the mouth, then let the wind separate the wisps.
            float rise = age * (0.50 + 0.50*age);
            at = source.xyz + drift.xyz * age*age;
            at.y += reach * rise;
            at.xz += width * (0.035 + rise*0.46) * way;
            size = width * (0.43 + 0.74*age) * (0.91 + 0.18*r.z);
            angle = 0.42*sin(phase + age*4.0);
            alpha = 0.74 * smoothstep(0.0,0.06,age) * max(0.0,1.0-age*1.1);
        } else if (kind == 6) {
            at.xz += way * (0.18 + 0.24*age);
            at.y -= reach * age * age * 0.38;
            size = width * (1.1 - age * 0.65);
            colour = mix(vec3(1.0,0.94,0.28), paint.rgb, age);
            alpha = 1.7 * (1.0-age);
        } else if (kind == 8) {
            at += width * vec3(way.x,r.x*2.0-1.0,way.y) * (1.0 + age);
            float flash = 1.0 - smoothstep(0.0,0.105,age);
            colour += vec3(1.0,0.81,0.56)*flash + vec3(0.24,0.11,0.06)*(1.0-age);
            alpha = alpha*1.55 + 0.86*flash;
        }
        // Keep a puff passing the eye from covering the whole screen.
        alpha *= smoothstep(0.8,2.4,length(at)/size);
        size = min(size, 0.18 * length(at));
    } else {
        float t = time * (0.8 + r.z * 0.4) + phase;
        float turn = t + phase;
        float fly = 1.0;
        angle = 0.25 * sin(turn);
        size = width * (0.8 + 0.4 * r.w);
        alpha = 1.0;
        if (kind == 1) {
            // A loop starts and ends on the same flower.
            fly = smoothstep(-0.74,0.12,sin(0.68*t));
            at.y += fly * (0.74 + 0.28*sin(t*2.7) + 0.14*cos(t*5.1));
            turn = t * 1.25;
            angle = 0.48*sin(turn) + 0.18*cos(t*3.1);
            vec3 wing = r.x < 0.24 ? vec3(1.0,0.49,0.09) :
                        r.x < 0.53 ? vec3(1.0,0.96,0.59) :
                        r.x < 0.76 ? vec3(0.38,0.82,1.0) : vec3(1.0,0.52,0.71);
            colour *= wing;
        } else if (kind == 2) {
            turn = 3.6*t;
            fly = 0.45 + 0.35*sin(2.2*t) + 0.18*cos(t*7.0);
            at.y += 0.17 + 0.14*sin(4.0*t) + 0.055*cos(12.0*t);
        } else if (kind == 3) {
            turn = 0.48*t;
            at.y += 0.5 + 0.8*r.x + 0.34*sin(t*1.35);
            float pulse = smoothstep(-0.65,0.88,sin(2.05*t+phase));
            alpha = 0.08 + 0.92*pulse;
            size *= 0.66 + 0.34*pulse;
            colour = paint.rgb;
        } else if (kind == 4) {
            turn = t + 0.58*sin(1.7*t);
            at.y += 0.44 + 0.22*sin(1.8*t);
        } else {
            turn = 3.0*t;
            at.y += 0.8 + 0.44*sin(turn*1.4);
        }
        at.xz += reach * fly * vec2(sin(turn+phase),cos(turn*1.51));
        // Measure from the flying insect, not the flower or hive. Size is half span.
        float distanceToEye = length(at);
        if (kind == 1 || kind == 2) {
            float radius = kind == 1 ? 0.06 : 0.015;
            size = min(size, radius) * (1.0 + 0.65*smoothstep(5.0,18.0,distanceToEye));
        }
        alpha *= smoothstep(1.2,1.65,distanceToEye);
    }
    if (alpha < 0.02) {
        gl_Position = vec4(2.0,2.0,2.0,1.0);
        return;
    }
    float far = length(at);
    float haze = exp(-far * fog.w);
    tint = vec4(mix(fog.rgb, colour, haze), alpha * paint.w);
    float c = cos(angle), s = sin(angle);
    uv = corner;
    gl_Position = view * vec4(at, 1.0);
    vec2 spread = corner;
    if (kind == 10) spread.y *= 1.0 + 1.2*drift.w;
    if (kind == 0) {
        spread.y *= 1.38;
        if (r.x < 0.5) uv.x = -uv.x;
    }
    if (kind == 1 || kind == 4) {
        float beat = abs(sin(phase + time * (kind == 1 ? 17.0 : 53.0)));
        spread.x *= 0.24 + 0.76 * beat;
        spread.y *= 0.64 + 0.15 * (1.0-beat);
    }
    gl_Position.xy += lens * (mat2(c,s,-s,c) * spread) * size;
    vec2 metres = gl_Position.w + vec2(0.0, size);
    depth = scale.z > 0.0 ? log2(1.0 + max(vec2(0.0),metres)) * (0.5 * scale.z)
                          : 0.5 + 0.5 * (scale.x + scale.y / metres);
    gl_Position.z = 0.0;
}";

const FRAGMENT: &str = "
in vec2 uv;
flat in vec4 tint;
flat in vec2 depth;
flat in int kind;
out vec4 fragment;
void main() {
    if (kind == -1) {
        // The ball of the foot and the heel, with a narrow break at the instep.
        vec2 toe = (uv - vec2(0.0,0.36)) / vec2(0.94,0.63);
        vec2 heel = (uv + vec2(0.0,0.65)) / vec2(0.79,0.35);
        float d = min(dot(toe,toe),dot(heel,heel));
        float a = 1.0-smoothstep(0.58,1.0,d);
        fragment = vec4(tint.rgb,tint.a*a);
        gl_FragDepth = gl_FragCoord.z;
        return;
    }
    float a = max(0.0, 1.0 - dot(uv, uv));
    a *= a;
    vec3 colour = tint.rgb;
    vec2 q = abs(uv);
    if (kind == 0 || kind == 8 || kind == 9) {
        // Curl the centreline and fray the edges, fading out before the quad ends.
        vec2 curl = sin(uv.yx*7.0 + uv*2.0);
        vec2 p = uv + (0.21 - 0.12*q)*curl;
        a = max(0.0, 1.0 - dot(p,p)*1.1);
        a *= a * (1.0 - smoothstep(0.64,1.0,max(q.x,q.y)));
    } else if (kind == 10) {
        float hot = 1.0-smoothstep(0.02,0.16,dot(uv,uv));
        float star = max(0.0,1.0-18.0*min(q.x,q.y))*a;
        a = min(1.0,0.42*a + hot + star);
        colour += vec3(0.42,0.36,0.23)*hot;
    } else if (kind == 1) {
        vec2 top = (vec2(q.x,uv.y) - vec2(0.44,0.30 + 0.32*q.x)) / vec2(0.53,0.49);
        vec2 low = (vec2(q.x,uv.y) - vec2(0.31,-0.32 - 0.22*q.x)) / vec2(0.37,0.49);
        float d = min(dot(top,top),dot(low,low));
        a = 1.0 - smoothstep(0.74,1.0,d);
        float body = 1.0-smoothstep(0.06,0.12,q.x+0.12*q.y*q.y);
        a = max(a,body);
        colour *= 1.0 - 0.83 * max(smoothstep(0.53,0.79,d),body);
        colour += vec3(0.63) * (1.0-smoothstep(0.045,0.095,length(vec2(q.x,uv.y)-vec2(0.69,0.59))));
    } else if (kind == 2) {
        vec2 wing = (vec2(q.x,uv.y) - vec2(0.34,0.49)) * vec2(2.9,2.4);
        float body = 1.0-smoothstep(0.55,0.88,dot(uv,uv*vec2(1.0,3.8)));
        a = max(body,0.68*(1.0-smoothstep(0.4,1.0,dot(wing,wing))));
        colour *= mix(vec3(1.0),vec3(1.0,0.63,0.04) * (0.19+0.81*step(0.0,cos(uv.x*10.0))),body);
    } else if (kind == 3) {
        float d = dot(uv,uv);
        a = 0.33*a*a + 0.85*(1.0-smoothstep(0.003,0.045,d));
        colour += vec3(0.42,0.32,0.55) * (1.0-smoothstep(0.0,0.04,d));
    } else if (kind == 4) {
        float body = 1.0-smoothstep(0.055,0.14,q.x);
        a = max(body,0.62*(1.0-smoothstep(0.09,0.23,abs(q.y-0.31*q.x)))) * (1.0-smoothstep(0.79,1.0,max(q.x,q.y)));
        colour *= mix(vec3(1.0),vec3(0.06,0.68,0.77),body);
    }
    // One depth sample per pixel through the puff. Where land cuts into it
    // fewer samples pass, without resolving the whole multisampled picture.
    float grain = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
    gl_FragDepth = mix(depth.x,depth.y,grain);
    fragment = vec4(colour, tint.a * a);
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
        let insect = matches!(
            g.kind,
            Kind::Butterfly | Kind::Bee | Kind::Firefly | Kind::Dragonfly | Kind::Midge
        );
        let limit = if insect { 30.0 } else { 160.0 };
        if insect && ease < 0.4 {
            continue;
        }
        let radius = g.reach + g.width * 3.0 + g.drift.length();
        if g.count == 0 || far > limit || planes.iter().any(|p| p.dot(at.extend(1.0)) < -radius) {
            continue;
        }
        let count = g.count.min(EACH);
        let count = if ease < 0.7 { count.div_ceil(2) } else { count };
        let fade = ((limit - far) / (limit * 0.25)).clamp(0.0, 1.0);
        let data = [
            at.extend(g.kind as u8 as f32).to_array(),
            [count as f32, g.reach, g.width, (g.seed & 0xffffff) as f32],
            g.colour.extend(fade).to_array(),
            g.drift.extend(g.age).to_array(),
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
    uniforms: [Option<glow::UniformLocation>; 6],
    array: glow::VertexArray,
    buffer: glow::Buffer,
}

impl Particles {
    pub(crate) unsafe fn new(gl: &glow::Context, header: &str) -> Result<Self, String> {
        unsafe {
            let program = shader(gl, header, VERTEX, FRAGMENT)?;
            let uniforms = ["view", "lens", "time", "light", "fog", "scale"]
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
            })
        }
    }
}

/// Made anew for each eye. Places count from the same corner as the chunks.
#[derive(Default)]
pub struct Groups {
    pub all: Vec<Group>,
    pub soles: Vec<Sole>,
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
    ) {
        if groups.seconds == 0.0
            || (groups.all.is_empty() && groups.soles.is_empty())
            || part[2] <= 0
            || part[3] <= 0
        {
            return;
        }
        let instances = nearest(&groups.all, pass, groups.ease);
        let Some(chunks) = &pass.chunks else { return };
        let soles: Vec<Instance> = groups
            .soles
            .iter()
            .map(|sole| {
                [
                    (sole.at - chunks.eye).as_vec3().extend(-1.0).to_array(),
                    sole.across.extend(0.0).to_array(),
                    sole.colour.extend(sole.alpha).to_array(),
                    sole.along.extend(0.0).to_array(),
                ]
            })
            .collect();
        if instances.is_empty() && soles.is_empty() {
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
            let u = |i: usize| self.uniforms[i].as_ref();
            gl.use_program(Some(self.program));
            gl.uniform_matrix_4_f32_slice(u(0), false, &matrix.to_cols_array());
            gl.uniform_2_f32(u(1), x.xyz().length(), y.xyz().length());
            gl.uniform_1_f32(u(2), groups.seconds);
            gl.uniform_3_f32_slice(u(3), &light.to_array());
            gl.uniform_4_f32_slice(u(4), &sky.colour.extend(haze).to_array());
            gl.uniform_3_f32(u(5), shift, scale, log);
            gl.bind_vertex_array(Some(self.array));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.buffer));
            gl.enable(glow::DEPTH_TEST);
            gl.depth_mask(false);
            gl.enable(glow::BLEND);
            gl.blend_func_separate(
                glow::SRC_ALPHA,
                glow::ONE_MINUS_SRC_ALPHA,
                glow::ZERO,
                glow::ONE,
            );
            let most = instances.iter().map(|v| v[1][0] as i32).max().unwrap_or(0);
            // The soles need just one quad each, beneath any smoke or dust.
            for (batch, count) in [(&soles, 1), (&instances, most)] {
                if !batch.is_empty() {
                    gl.buffer_data_u8_slice(
                        glow::ARRAY_BUFFER,
                        bytemuck::cast_slice(batch),
                        glow::STREAM_DRAW,
                    );
                    gl.draw_arrays_instanced(glow::TRIANGLES, 0, 6 * count, batch.len() as i32);
                }
            }
            gl.disable(glow::BLEND);
            gl.bind_vertex_array(None);
            gl.depth_mask(true);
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
                age: 0.0,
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
