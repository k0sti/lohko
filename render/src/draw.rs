//! The renderer, on the GL subset shared by OpenGL 3.3 and WebGL2.

use std::{cell::Cell, collections::HashMap};

use glam::{DVec3, Mat4, Vec3, Vec4};
use glow::HasContext;

use crate::{
    air::{self, Backdrop, GLSL, Places, Sight},
    effects::Effects,
    figures::{Bending, Figures, Posed},
    filter::{Filter, Filters, Seen, Style},
    light::{self, Ball, LAMPS, LIGHTS, Lamps, Lit, RINGS, SHADED, Shadows, Sky},
    mesh::{Mesh, Plant, Vertex, lod_color},
    models::{Library, Loose, Plants, Things},
    patch::{self, CHUNK_CELLS, Patch, STEPS},
    shader,
    stream::{Key, Sink, lod_size},
};

/// Metres after which haze hides about two thirds.
const HAZE: f32 = 1_500_000.0;
/// Far limit of logarithmic depth, in metres.
const FAR: f32 = 1e7;
/// Roots up to this many metres get ordinary depth, which is exact within large
/// triangles too.
pub const EXACT: f64 = 1024.0;

const VERTEX: &str = "
#ifdef PATCHES
layout(location = 0) in uvec4 words;
layout(location = 2) in vec4 directions;
layout(location = 1) in float foliage; // 16 and the bits of the corners that sway
bool leaf = false;
bool free_tip = false;
uniform float smoothness; // of corners, 0 to 1
uniform ivec3 shift; // of the cells, for aprons
uniform bool apron; // the overlap has no corner directions or moving leaves
uniform bool clear; // see-through patches
uint bits(uint word, int at, int count) { return (word >> at) & ((1u << count) - 1u); }
// 1 along this axis. Parts of vectors and arrays are never picked by a number that is only known
// while drawing, as some phones seem to get that wrong.
ivec3 along(int axis) { return ivec3(axis == 0, axis == 1, axis == 2); }
// As `corner` in patch.rs.
ivec3 corner(ivec3 cell, int side, int k, ivec2 wide) {
    ivec3 axis = along(side >> 1);
    bool positive = (side & 1) == 1;
    k = positive ? k : 3 - k;
    cell += axis * (positive ? 1 : 0);
    cell += axis.zxy * ((k == 1 || k == 2) ? wide.x : 0); // the next axis
    cell += axis.yzx * (k >= 2 ? wide.y : 0); // and the one after that
    return cell;
}
vec3 steps(uint by) { return vec3(ivec3(bits(by, 0, 7), bits(by, 7, 7), bits(by, 14, 7)) - STEPS); }
vec3 moved(ivec3 corner, uint by) { return vec3(corner * STEPS) + steps(by) * smoothness; }
vec3 pick(int k, vec3 a, vec3 b, vec3 c, vec3 d) { return k < 2 ? (k == 0 ? a : b) : (k == 2 ? c : d); }
// As in `Patch::triangles`; positions span 0 to 1 in the chunk.
void unpack(out vec3 position, out vec3 normal, out vec4 color, out vec2 edge_uv) {
    ivec3 cell = ivec3(bits(words.x, 0, 5), bits(words.x, 5, 5), bits(words.x, 10, 5)) + shift;
    int side = int(bits(words.x, 15, 3));
    bool flag = words.w >> 31 == 1u;
    uvec3 rgb = uvec3(bits(words.y, 21, 8), bits(words.z, 21, 8), bits(words.w, 21, 8));
    color = vec4(vec3(rgb) / 255.0, 1.0);
    if (clear) {
        uint all = rgb.x | (rgb.y << 8) | (rgb.z << 16);
        color = vec4(bits(all, 0, 6), bits(all, 6, 6), bits(all, 12, 6), bits(all, 18, 6)) / 63.0;
    }
    uint a = bits(words.y, 0, 21);
    uint b = bits(words.z, 0, 21);
    uint c = bits(words.w, 0, 21);
    // 0, 1, 2 and 0, 2, 3.
    int k = gl_VertexID < 3 ? gl_VertexID : (gl_VertexID == 3 ? 0 : gl_VertexID - 2);
    edge_uv = vec2(0.5);
    uint d = (words.x >> 19) | ((words.y >> 29) << 13) | ((words.z >> 29) << 16)
        | (bits(words.w, 29, 2) << 19);
    if (bits(words.x, 18, 1) == 1u) {
        int edge = int(bits(c, 0, 2));
        int down = int(bits(c, 2, 3));
        if (down == 6) {
            ivec3 at = ivec3(bits(a, 0, 10), bits(a, 10, 10), bits(b, 0, 10));
            ivec2 wide = ivec2(bits(b, 10, 10), bits(c, 5, 10)) + 1;
            position = vec3(corner(at, side, k, wide)) / float(1 << int(bits(words.x, 0, 4)));
            edge_uv = vec2(k == 1 || k == 2, k >= 2) * vec2(wide);
            normal = vec3(along(side >> 1)) * ((side & 1) == 1 ? 1.0 : -1.0);
            return;
        }
        ivec2 wide = ivec2(bits(c, 11, 5), bits(c, 16, 5)) + 1;
        if (down == 7) {
            position = moved(corner(cell, side, k, wide), a);
            edge_uv = vec2(k == 1 || k == 2, k >= 2) * vec2(wide);
            normal = vec3(along(side >> 1)) * ((side & 1) == 1 ? 1.0 : -1.0);
            position /= CELLS * float(STEPS);
            return;
        }
        bool second = (k == 1 || k == 2) != flag;
        position = moved(corner(cell, side, (edge + (second ? 1 : 0)) & 3, wide), second ? b : a);
        if (k >= 2) {
            float height = float(int(bits(c, 5, 6)) * STEPS);
            position += vec3(along(down >> 1)) * ((down & 1) == 1 ? height : -height);
        }
        // Lit like the side it hangs from, so that no seam stands out.
        normal = normalize(steps(d) + vec3(0.0, 1e-3, 0.0));
    } else {
        const ivec2 ONE = ivec2(1);
        vec3 p0 = moved(corner(cell, side, 0, ONE), a), p1 = moved(corner(cell, side, 1, ONE), b);
        vec3 p2 = moved(corner(cell, side, 2, ONE), c), p3 = moved(corner(cell, side, 3, ONE), d);
        int first = flag ? 1 : 0;
        int at = (first + k) & 3;
        leaf = foliage >= 16.0 && !clear && !apron;
        free_tip = leaf && (int(foliage) & (1 << at)) != 0;
        position = pick(at, p0, p1, p2, p3);
        edge_uv = vec2(at == 1 || at == 2, at >= 2);
        // Undo the fold in chunk::direction. A missing attribute reads as (0,0,0,1).
        float code = at < 2 ? (at == 0 ? directions.x : directions.y) : (at == 2 ? directions.z : directions.w);
        if (!clear && !apron && code > 1.0) {
            vec2 p = (vec2(mod(code, 16.0), floor(code / 16.0)) - 8.0) / 7.0;
            float y = 1.0 - abs(p.x) - abs(p.y);
            if (y < 0.0) p = (1.0 - abs(p.yx)) * sign(p);
            normal = normalize(vec3(p.x, y, p.y));
        } else {
            int turn = gl_VertexID < 3 ? 1 : 2;
            vec3 start = flag ? p1 : p0;
            vec3 n = cross(pick((first + turn) & 3, p0, p1, p2, p3) - start,
                pick((first + turn + 1) & 3, p0, p1, p2, p3) - start);
            normal = n / max(length(n), 1e-3);
        }
    }
    position /= CELLS * float(STEPS);
}
#else
layout(location = 0) in vec3 position;
layout(location = 1) in vec4 normal;
layout(location = 2) in vec4 color;
#endif
#ifdef PLANTS
layout(location = 3) in vec3 foot;
layout(location = 4) in vec4 shape; // width, height, cosine and sine
layout(location = 5) in vec4 leaves;
vec3 turned(vec3 v) { return vec3(shape.z * v.x - shape.w * v.z, v.y, shape.w * v.x + shape.z * v.z); }
#endif
#ifdef THINGS
layout(location = 3) in vec3 middle;
layout(location = 4) in vec4 turn; // a quaternion
layout(location = 5) in vec4 size; // and how dark what glows is, and whose it is
// How a side of a cube goes on in those beside it: see `Bend`.
layout(location = 6) in uvec4 bend_a;
layout(location = 7) in uvec4 bend_b;
layout(location = 8) in uvec4 bend_c;
#ifndef CLEAR
layout(location = 9) in float grid_level;
out vec3 v_grid;
flat out float v_cells;
#endif
out float v_section;
out vec3 v_display;
float part(uint word, int from) { return float(int(word << (24 - from)) >> 24) / 127.0; }
vec3 three(uint word) { return vec3(part(word, 0), part(word, 8), part(word, 16)); }
vec3 last(uint a, uint b, uint c) { return vec3(part(a, 24), part(b, 24), part(c, 24)); }
// Where the surface looks, or its own way if that isn't said.
vec3 looks(uint code, vec3 own) {
    if (code == 0u) return own;
    vec2 at = (vec2(float(code & 255u), float(code >> 8)) - 128.0) / 127.0;
    vec3 way = vec3(at, 1.0 - abs(at.x) - abs(at.y));
    float over = max(-way.z, 0.0);
    way.x += way.x >= 0.0 ? -over : over;
    way.y += way.y >= 0.0 ? -over : over;
    return normalize(way);
}
// `over` is how far the two flat triangles that throw the shadow of the side are from it.
void bend(inout vec3 p, inout vec3 n, inout vec3 colour, inout vec3 over) {
    uint kind = bend_c.w;
    if ((kind & 1u) == 0u) return;
    float wide = float(1u << (kind >> 4));
    vec3 at = p / wide + vec3(0.5, 0.0, 0.5);
    vec3 c0 = three(bend_a.x), c1 = three(bend_a.y), c2 = three(bend_a.z), c3 = three(bend_a.w);
    vec3 c4 = three(bend_b.x), c5 = three(bend_b.y);
    vec3 c6 = last(bend_a.x, bend_a.y, bend_a.z), c7 = last(bend_a.w, bend_b.x, bend_b.y);
    vec3 r0 = mix(c0, c4, at.z), r1 = mix(c1, c5, at.z), r2 = mix(c2, c6, at.z), r3 = mix(c3, c7, at.z);
    vec3 low = mix(r0, r1, at.x), high = mix(r2, r3, at.x);
    p += wide * mix(low, high, at.y);
    // The place on the side.
    int side = int((kind >> 1) & 7u);
    vec2 on = side < 2 ? at.yz : side < 4 ? at.zx : at.xy;
    vec3 warp = side < 2 ? mix(c6 - c4 - c2 + c0, c7 - c5 - c3 + c1, at.x)
        : side < 4 ? mix(c5 - c4 - c1 + c0, c7 - c6 - c3 + c2, at.y)
        : mix(c3 - c2 - c1 + c0, c7 - c6 - c5 + c4, at.z);
    over = wide * warp * (min(on.x, on.y) - on.x * on.y);
    colour += mix(mix(three(bend_c.x), three(bend_c.y), on.x),
        mix(three(bend_c.z), last(bend_c.x, bend_c.y, bend_c.z), on.x), on.y);
    colour = clamp(colour, 0.0, 1.0);
    if (dot(n, n) < 0.01) return;
    // What the axes become around here, and from them the way that a surface looks.
    vec3 x = mix(r1 - r0, r3 - r2, at.y) + vec3(1.0, 0.0, 0.0);
    vec3 y = high - low + vec3(0.0, 1.0, 0.0);
    vec3 z = mix(mix(c4 - c0, c5 - c1, at.x), mix(c6 - c2, c7 - c3, at.x), at.y) + vec3(0.0, 0.0, 1.0);
    n = n.x * cross(y, z) + n.y * cross(z, x) + n.z * cross(x, y);
    n /= max(length(n), 1e-3);
    // Sides beside each other are lit as one surface, but for what stands out of it.
    vec3 all = mix(mix(looks(bend_b.z & 65535u, n), looks(bend_b.z >> 16, n), on.x),
        mix(looks(bend_b.w & 65535u, n), looks(bend_b.w >> 16, n), on.x), on.y);
    n = mix(n, all, smoothstep(0.1, 0.5, dot(n, all)));
    n /= max(length(n), 1e-3);
}
const vec3 DARK = vec3(0.227, 0.251, 0.314);
vec3 turned(vec3 v) {
    vec3 t = 2.0 * cross(turn.xyz, v);
    return v + turn.w * t + cross(turn.xyz, t);
}
#endif
#ifdef BONES
layout(location = 3) in uvec4 bone;
layout(location = 4) in vec4 hold; // how much each of them does
uniform vec4 bones[BONES * 3]; // the rows of their matrices
uniform float dark; // how dark what glows is
const vec3 DARK = vec3(0.227, 0.251, 0.314);
#endif
#if defined(PLANTS) || defined(PATCHES)
uniform vec4 wind; // direction and strength, time, pixels at one metre
vec2 sway(vec3 at, float reach, bool tree) {
    float pixels = wind.w * reach * length(wind.xy) / max(distance(at, viewer), 0.01);
    if (pixels <= 0.5) return vec2(0.0);
    // Whole waves in 1024 metres, so a change of origin doesn't change their phase.
    vec2 p = at.xz * (6.2831853 / 1024.0);
    float gust = sin(dot(p, vec2(37., 23.)) - wind.z * 1.4)
               + sin(dot(p, vec2(-19., 41.)) - wind.z * 0.8);
    float phase = tree ? dot(p, vec2(108., -73.)) : dot(p, vec2(971., 1573.));
    float wave = sin(wind.z * (tree ? 1.1 : 3.9) + phase);
    return wind.xy * reach * smoothstep(0.5, 1.4, pixels)
        * (0.66 + 0.17 * gust) * (0.32 + 0.68 * wave);
}
#endif
uniform mat4 view_projection;
uniform vec4 placement; // origin and scale
uniform vec4 tint; // colour and strength
uniform vec4 fog; // colour and density
uniform float log_depth; // 0 for ordinary depth
uniform vec3 above; // the light from all around, on what looks up
uniform vec3 below;
uniform vec3 light_from[LIGHTS];
uniform vec3 light_colour[LIGHTS];
uniform int lights;
uniform int shaded; // the first ones, with shadows
#ifdef SHADOWS
out vec3 v_shine; // all light that no shadow takes away
out float v_lift; // how far over it its shadow begins, in metres
out vec2 v_sun; // how much of each light with shadows falls on it
out float v_haze;
#if defined(PLANTS) || (defined(PATCHES) && !defined(CLEAR))
out float v_through;
uniform float through;
#endif
#else
out vec3 v_base; // its own colour, as far as haze doesn't hide it
#endif
#if defined(PATCHES) || defined(THINGS)
flat out float v_rough;
#endif
uniform float mist;
uniform vec4 surface; // strength, wetness, terrain finish, world lighting
flat out vec3 v_finish; // roughness, metal and snow
out float v_emit;
out float v_light; // all that falls on it, but for shadows and lamps
#ifdef STUDIO
out vec3 v_local;
#endif
out vec3 v_place;
out vec3 v_normal;
out vec4 v_color;
out vec2 v_edge; // whole on the edges of cells
flat out float v_own; // is it a figure, or does someone wear or hold it?
#ifdef CLEAR
flat out float v_mark; // how clear it is, less than 0 for water
#endif
#ifdef SEAS
flat out float v_deep; // how deep the water is in metres, or less than 0 if one sees nothing in it
flat out float v_foot; // how white it is at the foot of a fall
#endif
// Patches and meshes share edges.
invariant gl_Position;
const vec3 GREY = vec3(0.299, 0.587, 0.114);
void main() {
#ifdef PATCHES
    vec3 position, normal;
    vec4 color;
    unpack(position, normal, color, v_edge);
#else
    v_edge = vec2(0.5);
#endif
    v_finish = vec3(0.9, 0.0, 0.0);
#if defined(THINGS) || defined(BONES)
    int code = int(color.a * 255.0 + 0.5);
    float lamp = code == 0 ? 1.0 : 0.0;
    bool porous = code >= 129 && code < 255;
    if (code > 0 && code < 255) {
        int f = (code - 1) & 127;
        v_finish.xy = vec2(float(f % 21) / 20.0, float(f / 21) / 4.0);
    }
#elif defined(PATCHES)
    bool porous = false;
    if (clear) {
        v_finish.x = 0.05;
    } else if (surface.z > 0.0) {
        ivec3 rgb = ivec3(color.rgb * 255.0 + 0.5) & 3;
        int code = rgb.r + 4 * rgb.g + 16 * rgb.b;
        porous = code >= 42 && code < 62;
        v_finish = code == 62 ? vec3(0.95, 0.0, -1.0)
            : code == 63 ? vec3(0.7, 0.0, 1.0)
            : vec3(float(code % 21) / 20.0, code / 21 == 1 ? 1.0 : 0.0, 0.0);
    }
#endif
    v_own = 0.0;
    float lit = 0.0; // how much of its light is its own
#ifdef PLANTS
    vec3 world = foot + turned(position * shape.xyx);
    float height = max(world.y - foot.y, 0.0);
    world.xz += sway(foot, min(0.18 * height, 0.19) * leaves.a, false);
    vec3 n = turned(normal.xyz);
    vec3 base = color.rgb * mix(vec3(1.0), leaves.rgb, color.a);
#elif defined(THINGS)
#ifdef CLEAR
    v_mark = normal.w;
#else
    v_grid = position;
    v_cells = grid_level > 0.0 ? exp2(grid_level - 1.0) : 0.0;
#endif
#ifdef STUDIO
    v_local = position * size.xyz;
#endif
    vec3 bent = position, own = normal.xyz, tone = color.rgb, over = vec3(0.0);
    v_display = vec3(0.0);
    if (bend_c.w == 4u && lamp > 0.0) {
        vec4 rect = uintBitsToFloat(bend_a);
        v_display = vec3((position.xy - rect.xy) * rect.zw, 1.0);
    }
    v_section = bend_c.w == 2u ? dot(uintBitsToFloat(bend_a), vec4(position, 1.0)) : 0.0;
    bend(bent, own, tone, over);
    vec3 world = placement.xyz + middle + turned(bent * size.xyz);
    vec3 n = turned(own * (min(size.x, min(size.y, size.z)) / size.xyz));
    // 4 more for a block, 2 more if it is someone's.
    float block = step(3.5, size.w);
    float power = size.w - 4.0 * block;
    v_own = step(1.5, power);
    float out_now = power - 2.0 * v_own;
    vec3 base = mix(tone, DARK, lamp * out_now);
    lit = lamp * (1.0 - out_now);
#elif defined(BONES)
    vec4 rows[3];
    for (int k = 0; k < 3; k++) {
        rows[k] = bones[int(bone.x) * 3 + k] * hold.x + bones[int(bone.y) * 3 + k] * hold.y
            + bones[int(bone.z) * 3 + k] * hold.z + bones[int(bone.w) * 3 + k] * hold.w;
    }
    vec4 at = vec4(position, 1.0);
    vec3 world = placement.xyz + vec3(dot(rows[0], at), dot(rows[1], at), dot(rows[2], at));
    vec3 n = vec3(dot(rows[0].xyz, normal.xyz), dot(rows[1].xyz, normal.xyz), dot(rows[2].xyz, normal.xyz));
    n /= max(length(n), 1e-6);
    v_own = 1.0;
    vec3 base = mix(color.rgb, DARK, lamp * dark);
    lit = lamp * (1.0 - dark);
#else
    vec3 world = placement.xyz + position * placement.w;
#ifdef PATCHES
    if (free_tip) world.xz += sway(world, 0.052, true);
#endif
    vec3 n = normal.xyz;
    vec3 base = color.rgb;
#endif
#if defined(PATCHES) && defined(CLEAR)
    v_mark = -1.0;
#endif
#ifdef SEAS
    // Water that one sees through has no blue: how deep and how warm it is are there instead.
    v_deep = -1.0;
    v_foot = 0.0;
    if (color.b == 0.0) {
        v_deep = color.r * 255.0 / 8.0;
        v_deep *= v_deep;
        // Two numbers of 0 to 15.
        float both = floor(color.g * 255.0 + 0.5), warm = floor(both / 16.0);
        v_foot = (both - 16.0 * warm) / 15.0;
        vec3 shallow = vec3(0.247, 0.55 + 0.1 * warm / 15.0, 0.769);
        base = mix(shallow, vec3(0.12, 0.30, 0.50), smoothstep(2.0, 50.0, v_deep));
    }
#endif
#ifdef PATCHES
    v_color.a = color.a;
#else
    v_color.a = 1.0;
#endif
    gl_Position = view_projection * vec4(world, 1.0);
    // Logarithmic depth keeps the same relative precision at any distance. Set
    // per vertex, it needs triangles that are small for their distance.
    // Behind the eye it goes on straight, or what reaches there would seem far away.
    if (log_depth > 0.0) {
        gl_Position.z = (log2(1.0 + max(gl_Position.w, 0.0)) * log_depth - 1.0) * gl_Position.w;
    }
#ifdef CASTS
    // What is before the picture of the light still throws its shadow into it.
    gl_Position.z = max(gl_Position.z, -gl_Position.w);
    return;
#endif
#if (defined(THINGS) || defined(BONES)) && !defined(CLEAR)
    if (!porous && v_finish.x == 0.7 && v_finish.y == 0.0 && base.b > 0.7 && base.r > 0.7)
        v_finish.z = 1.0;
#endif
#if (defined(PATCHES) || defined(THINGS) || defined(BONES)) && !defined(CLEAR)
    if (porous) {
        float wet = surface.x * surface.y * smoothstep(0.15, 0.8, n.y);
        base *= 1.0 - 0.20 * wet;
        v_finish.x = mix(v_finish.x, 0.17, wet);
    }
#endif
    bool glows = dot(n, n) < 0.01;
    if (surface.w > 0.0 && !glows) n = normalize(n);
    vec3 shine = glows ? vec3(1.0) : mix(below, above, 0.5 + 0.5 * n.y);
    vec2 sun = vec2(0.0);
    for (int i = 0; i < lights; i++) {
        float falls = glows ? 0.0 : max(dot(n, light_from[i]), 0.0);
        if (i < shaded) sun[i] = falls;
        else shine += light_colour[i] * falls;
    }
#ifdef PATCHES
    // Warm translucent lamp glass (six bits per channel, see patch::clear).
    if (clear && all(equal(ivec4(color * 63.0 + 0.5), ivec4(63, 51, 30, 27)))) lit = 1.0;
#endif
#ifdef PATCHES
    v_rough = clear || leaf ? 0.0 : 1.0;
#elif defined(THINGS)
    v_rough = lamp > 0.0 || glows ? 0.0 : block;
#endif
    // What glows is as bright by night as by day.
    shine = max(shine, vec3(lit));
    v_emit = lit;
    v_light = dot(shine, GREY);
    float haze = 1.0 - exp(-gl_Position.w * fog.w);
    // Shallow banks of mist. The foot of a blade fades with the ground under it.
#if defined(SEAS) || defined(PATCHES) || defined(PLANTS)
#ifdef SEAS
    float low = 1.0;
#elif defined(PLANTS)
    float low = 1.0 - smoothstep(0.2, 1.8, height);
#else
    float low = max(-v_finish.z, 0.0);
#endif
    if (mist * low > 0.0) {
        vec2 p = world.xz * (6.2831853 / 1024.0);
        float bank = 0.38 + 0.11 * sin(dot(p, vec2(23., 14.))) + 0.09 * sin(dot(p, vec2(-11., 31.)));
        float far = smoothstep(3.0, 32.0, gl_Position.w);
        haze += (1.0 - haze) * mist * low * bank * far;
    }
#endif
    base = mix(base, tint.rgb, tint.w);
    v_place = world;
    v_normal = n;
#ifdef SHADOWS
    v_color.rgb = base;
    v_shine = shine;
#ifdef THINGS
    v_lift = 2.0 * max(dot(turned(over * size.xyz), n), 0.0);
#else
    v_lift = 0.0;
#endif
    v_sun = sun;
    v_haze = haze;
#if defined(PLANTS) || (defined(PATCHES) && !defined(CLEAR))
#ifdef PLANTS
    float green = color.a * leaves.a;
#else
    float green = leaf ? 1.0 : 0.0;
#endif
    v_through = 0.0;
    if (through > 0.0 && green > 0.0) {
        float back = max(dot(normalize(world - viewer), sunward), 0.0);
        // Light from just behind the crown can pass through several leaves.
        float disc = smoothstep(0.984, 1.0, back);
        v_through = through * green * (0.65 * back * back * back + 2.8 * disc * disc);
    }
#endif
#else
    v_base = base * (1.0 - haze);
    vec3 behind = airy > 0.5 ? gradient(normalize(world - viewer)) : fog.rgb;
    v_color.rgb = mix(base * shine, behind, haze);
#endif
}";

const FRAGMENT: &str = concat!("
#ifdef THINGS
in float v_section;
in vec3 v_display;
uniform sampler2D programme;
#endif
#ifdef CASTS
void main() {
#ifdef THINGS
    if (v_section > 0.0) discard;
#endif
}
#else
in vec4 v_color;
in vec2 v_edge;
flat in float v_own;
in vec3 v_place;
in vec3 v_normal;
#if defined(THINGS) || defined(BONES)
uniform float rim;
#endif
uniform float edges; // 0 hides them
#if defined(THINGS) && !defined(CLEAR)
", include_str!("grid.frag"), "
#endif
uniform vec4 cut_from; // the eye, and how high the feet are of whom it sees
uniform vec4 cut_to; // their middle, and how wide the way to them is open, or 0
uniform vec3 cut_roof; // from which height on nothing is drawn, and how far around them, or 0
uniform bool caps; // are the insides of what is cut shown?
uniform float tells; // 1 if alpha is half of the light that falls on it
uniform int lamps;
uniform vec4 lamp_at[LAMPS]; // and 1 over the reach, squared
uniform vec4 lamp_to[LAMPS]; // and the cosine where a cone ends
uniform vec4 lamp_colour[LAMPS]; // and the cosine from which on it is as bright as it gets
#if (defined(PATCHES) || defined(THINGS)) && !defined(CLEAR)
flat in float v_rough;
uniform float grain;
// Value noise and its slope in metres fixed to the land. Four corners at each height.
vec4 grains(vec3 at) {
    uvec3 p = uvec3(ivec3(at)) & 16383u;
    uvec3 q = (p + 1u) & 16383u;
    uvec4 h = uvec4(p.x, q.x, p.x, q.x) * 1597334677u
            + uvec4(p.z, p.z, q.z, q.z) * 3812015801u + p.y * 2798796415u;
    h = (h ^ (h >> 16)) * 2246822519u;
    return vec4(h >> 16) / 65535.0 - 0.5;
}
vec3 texture_light(inout vec3 colour, vec3 finish, float quality) {
    // At a slant the farther side of a pixel covers more ground.
    vec3 p = v_place * 16.0;
    float wide = max(length(dFdx(p)), length(dFdy(p)));
    float fade = grain * (1.0 - smoothstep(0.25, 0.5, wide))
               * (1.0 - smoothstep(14.0, 25.0, distance(viewer, v_place)));
    if (grain <= 0.0 || v_rough < 0.5 || fade <= 0.0) return vec3(0.0);
    // Polish and rain fill the fine relief. The texture stays tied to the land.
    if (quality > 0.0) fade *= mix(0.045, 1.0, finish.x * finish.x) * (1.0 - 0.8 * finish.y);
    vec3 f = fract(p), u = f * f * (3.0 - 2.0 * f);
    vec4 lo = grains(floor(p)), hi = grains(floor(p) + vec3(0, 1, 0));
    vec4 a = mix(lo, hi, u.y);
    vec2 b = mix(a.xz, a.yw, u.x);
    vec2 dy = mix(hi.xz - lo.xz, hi.yw - lo.yw, u.x);
    vec3 slope = vec3(mix(a.y - a.x, a.w - a.z, u.z), mix(dy.x, dy.y, u.z), b.y - b.x);
    slope *= 6.0 * f * (1.0 - f);
    colour *= 1.0 + 0.144 * fade * mix(b.x, b.y, u.z);
    vec3 n = v_normal / max(length(v_normal), 0.001);
    return 0.15 * fade * (slope - n * dot(slope, n));
}
#endif
uniform vec4 surface;
flat in vec3 v_finish;
in float v_emit;
uniform bool bloom;
in float v_light;
out vec4 fragment;
// Is this between the eye and whom it sees, or over their head?
bool is_cut() {
#ifdef THINGS
    if (v_section > 0.0) return true;
#endif
    if (cut_to.w <= 0.0 && cut_roof.y <= 0.0) return false;
    // Whom one sees is whole, with what they wear and hold.
    if (v_own > 0.5 && distance(v_place.xz, cut_to.xz) < 0.8) return false;
    // The edge goes over into the rest by more and more pixels.
    float grain = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
    if (v_place.y > cut_roof.x) {
        float off = distance(v_place.xz, cut_to.xz);
        if (off < cut_roof.y * (1.0 - 0.03 * grain)) return true;
    }
    // What one stands on stays.
    if (cut_to.w <= 0.0 || v_place.y < cut_from.w + 0.25) return false;
    vec3 way = cut_to.xyz - cut_from.xyz, at = v_place - cut_from.xyz;
    float far = length(way);
    way /= far;
    float along = dot(at, way);
    // Up to their back, but nothing that they look at. From above it is up to their middle.
    if (dot(v_place - cut_to.xyz, normalize(way * vec3(1.0, 0.3, 1.0))) > -0.1) return false;
    // So does ground that rises, and what is as low as a table.
    if (v_place.y < cut_to.y && v_normal.y > 0.7 * length(v_normal)) return false;
    // A ceiling over both hides nobody.
    if (v_place.y > max(cut_from.y, cut_to.y) + 0.05 && v_normal.y < -0.7 * length(v_normal)) return false;
    // Wider at the eye, as it can be in the middle of a tree.
    float wide = cut_to.w * mix(1.7, 0.9, clamp(along / far, 0.0, 1.0));
    return length(at - way * along) < wide * (1.0 - 0.12 * grain);
}
// Can one look in here through what is cut? Elsewhere insides are seen only through cracks, far away.
bool is_opened() {
    if (distance(v_place.xz, cut_to.xz) < cut_roof.y * 1.05) return true;
    if (cut_to.w <= 0.0) return false;
    vec3 way = cut_to.xyz - cut_from.xyz, at = v_place - cut_from.xyz;
    float along = clamp(dot(at, way) / dot(way, way), 0.0, 1.0);
    // What is cut is seldom much larger than a tree.
    return length(at - way * along) < cut_to.w * 1.7 + 5.0;
}
uniform vec3 light_from[LIGHTS];
uniform vec3 light_colour[LIGHTS];
uniform int lights;
// Cook-Torrance with GGX, Schlick Fresnel and Smith visibility.
vec3 eye_dir, face, f0;
float nv, rough, metal;
vec3 specular = vec3(0.0);
bool glossy;
// Filter subpixel changes of direction into the width of the GGX lobe.
// Evaluate derivatives before the fragment-dependent glossy test.
float filtered_roughness(vec3 n, float r) {
    vec3 dx = dFdx(n), dy = dFdy(n);
    float variance = min(0.08, 0.25 * (dot(dx, dx) + dot(dy, dy)));
    return sqrt(min(1.0, sqrt(r*r*r*r + variance)));
}
void material(vec3 base, vec3 normal) {
    rough = v_finish.x;
    if (surface.w > 0.0) {
        normal /= max(length(normal), 0.001);
        rough = filtered_roughness(normal, rough);
        base *= base;
    }
    metal = v_finish.y;
    glossy = surface.x > 0.0 && (v_finish.x < 0.88 || metal > 0.0)
        && v_emit < 0.01 && dot(normal, normal) > 0.01;
    if (!glossy) return;
    eye_dir = normalize(viewer - v_place);
    face = normalize(normal);
    nv = max(dot(face, eye_dir), 0.001);
    f0 = mix(vec3(0.04), base, metal);
}
vec3 fresnel(float cosine) {
    return f0 + (1.0 - f0) * pow(clamp(1.0 - cosine, 0.0, 1.0), 5.0);
}
void highlight(vec3 to, vec3 light) {
    float nl = dot(face, to);
    if (nl <= 0.0) return;
    vec3 half_way = normalize(eye_dir + to);
    float nh = clamp(dot(face, half_way), 0.0, 1.0);
    float a = max(0.025, rough * rough);
    float d = 1.0 + nh * nh * (a * a - 1.0);
    float distribution = a * a / (3.14159 * d * d);
    float k = a * 0.5;
    float visibility = 0.25 / (mix(nl, 1.0, k) * mix(nv, 1.0, k));
    specular += light * fresnel(dot(eye_dir, half_way)) * min(6.0, distribution * visibility * nl);
}
// The game's sky and bounce light are display values. Combine reflected
// and diffuse energy in linear space before the existing grade and haze.
uniform vec3 below;
vec3 world_fresnel() {
    return f0 + (max(vec3(1.0 - rough), f0) - f0) * pow(max(1.0 - nv, 0.0), 5.0);
}
// The rougher it is, the larger a piece of sky it mirrors.
vec3 reflection() {
    vec3 ray = reflect(-eye_dir, face);
    vec3 sky = airy > 0.5 ? mix(gradient(ray), mix(horizon, zenith, 0.55), rough * rough)
        : vec3(0.62 + 0.26 * ray.y);
    if (surface.w > 0.0) {
        float width = rough * rough;
        float up = smoothstep(-0.04 - width, 0.04 + width, ray.y);
        vec3 ambient = mix(below * below, sky * sky, up);
        return ambient * world_fresnel() * (1.0 - 0.5 * width) + specular * 0.35;
    }
    sky *= mix(0.32, 1.0, smoothstep(-0.15 - rough, 0.05 + rough, ray.y));
    // Colours here are display values. Lift small reflections into that range.
    vec3 shine = sky * fresnel(nv) * (1.0 - rough * rough) + specular;
    return shine + (1.0 - rough) * 0.30 * sqrt(max(shine, vec3(0.0)));
}
// What comes here from the lamps.
vec3 near_light(vec3 bump) {
    vec3 sum = vec3(0.0);
    float wide = length(v_normal);
    // What glows has no direction.
    if (wide < 0.1) return sum;
    vec3 normal = v_normal / wide + bump;
    for (int i = 0; i < lamps; i++) {
        vec3 way = lamp_at[i].xyz - v_place;
        float left = 1.0 - dot(way, way) * lamp_at[i].w;
        if (left <= 0.0) continue;
        way /= max(length(way), 1e-4);
        float cone = smoothstep(lamp_to[i].w, lamp_colour[i].w, -dot(way, lamp_to[i].xyz));
        vec3 light = lamp_colour[i].rgb * (left * left * cone);
        if (glossy) highlight(way, light);
        float amount = max(dot(normal, way), 0.0);
#if defined(THINGS) || defined(BONES)
        // Some of the light under a wide lamp comes back up from the ground.
        if (lamp_to[i].w < 0.25) amount += 0.22 * v_own * (1.0 - amount);
#endif
        sum += light * amount;
    }
    return sum;
}
#ifdef SHADOWS
in vec3 v_shine;
in float v_lift;
in vec2 v_sun;
in float v_haze;
#if defined(PLANTS) || (defined(PATCHES) && !defined(CLEAR))
in float v_through;
#endif
uniform vec4 fog;
uniform int shaded;
uniform mat4 rings[SHADED * RINGS];
uniform float pixels[SHADED * RINGS]; // how wide they are, in metres
uniform sampler2DArrayShadow shadows;
// How much of a light comes here: 0 is in shadow.
float comes(int light) {
    for (int i = light * RINGS; i < light * RINGS + RINGS; i++) {
        // A little off the surface, or it would shade itself.
        vec3 at = (rings[i] * vec4(v_place + v_normal * (pixels[i] * 1.5 + v_lift), 1.0)).xyz;
        if (max(max(abs(at.x), abs(at.y)), abs(at.z)) > 0.995) continue;
        at = at * 0.5 + 0.5;
#if defined(STUDIO) && defined(CLEAR)
        // A broad penumbra on frosted glass. Rotate a spiral between pixels
        // to keep sparse samples from forming parallel edges.
        float angle = 6.2831853 * fract(52.9829 * fract(dot(gl_FragCoord.xy, vec2(0.06711, 0.00584))));
        vec2 delta = vec2(cos(angle), sin(angle)) / float(textureSize(shadows, 0).x);
        float sum = 0.0;
        for (int k = 0; k < 16; k++) {
            vec2 by = delta * sqrt(float(k) + 0.5) * (0.32 + 5.0 * v_finish.x);
            sum += texture(shadows, vec4(at.xy + by, float(i), at.z));
            delta = mat2(-0.73737, 0.67549, -0.67549, -0.73737) * delta;
        }
        return sum / 16.0;
#else
        float wide = 0.75 / float(textureSize(shadows, 0).x);
        float sum = 0.0;
        for (int k = 0; k < 4; k++) {
            vec2 by = vec2((k & 1) * 2 - 1, (k & 2) - 1) * wide;
            sum += texture(shadows, vec4(at.xy + by, float(i), at.z));
        }
        return sum / 4.0;
#endif
    }
    return 1.0;
}
uniform mat4 veil; // how the first light sees the clouds before it
uniform sampler2D veils;
uniform float veiled; // how much they take of it
float under_clouds() {
    if (veiled <= 0.0) return 1.0;
    vec2 at = (veil * vec4(v_place, 1.0)).xy;
    float edge = 1.0 - smoothstep(0.8, 1.0, max(abs(at.x), abs(at.y)));
    return 1.0 - veiled * edge * (1.0 - exp(-max(texture(veils, at * 0.5 + 0.5).r, 0.0)));
}
#else
in vec3 v_base;
#endif
#ifdef STUDIO
", include_str!("studio.frag"), "
#endif
#ifdef CLEAR
flat in float v_mark;
#ifdef SEAS
flat in float v_deep;
flat in float v_foot;
// How much of each colour a metre of water takes away.
const vec3 TAKES = vec3(0.50, 0.22, 0.17);
#endif
uniform vec4 waves; // where places count from, and the seconds
uniform bool adds; // what it shines back, or else what it leaves of what is behind
// How the surface of water leans at a place. All of it is the same again after 64 metres.
vec2 slope(vec2 at, float far) {
    const vec4 WAVE[11] = vec4[11](
        vec4(3.0, 2.0, 0.9, 1.0), vec4(-2.0, 5.0, 1.3, 1.0), vec4(7.0, -4.0, 1.7, 0.9), vec4(-9.0, -6.0, 2.1, 0.8),
        vec4(13.0, 11.0, 2.7, 0.75), vec4(-19.0, 14.0, 3.3, 0.65), vec4(8.0, -31.0, 3.9, 0.6), vec4(37.0, 21.0, 4.7, 0.5),
        vec4(-59.0, 47.0, 5.9, 0.45), vec4(83.0, 74.0, 7.3, 0.4), vec4(-24.0, -139.0, 8.3, 0.35));
    vec2 p = at * 0.09817477, sum = vec2(0.0);
    // From here on there are none.
    if (far > 1.7) return sum;
    // They bend each other, or they would look like cloth.
    p += 0.035 * sin(p.yx * 9.0 + waves.w * 0.5) + 0.012 * sin(p.yx * 23.0 - waves.w * 0.8);
    for (int i = 0; i < 11; i++) {
        vec4 w = WAVE[i];
        // Those that are smaller than a pixel are even.
        float seen = 1.0 - smoothstep(0.15, 0.6, far * length(w.xy) * 0.0982);
        sum += w.xy / length(w.xy) * w.w * cos(dot(p, w.xy) + waves.w * w.z) * seen;
    }
    return sum;
}
#ifdef SEAS
// White water where it runs down steeply, 0 to 1. It goes by the height, so that it is whole from patch
// to patch, and moves down.
float foam(vec2 at, float up, float steep, float foot) {
    vec2 p = at * 0.7853982;
    float across = sin(p.x * 3.0 + 1.3 * sin(p.y * 2.0)) + sin(p.y * 4.0 + 1.7 * sin(p.x * 1.0));
    float runs = sin(up * 6.2831853 + waves.w * 6.0 + 1.5 * across) + sin(up * 12.566371 + waves.w * 9.0 - 2.0 * across);
    float white = smoothstep(0.15, 0.8, steep) * (0.45 + 0.55 * smoothstep(-0.6, 1.2, runs));
    // Where it falls, it is in threads that hang down: places from above hardly change along them.
    vec2 q = at * 0.09817477;
    float thread = sin(q.x * 37.0 + 1.5 * sin(q.y * 11.0)) + sin(q.y * 41.0 + 1.5 * sin(q.x * 13.0))
        + 0.7 * sin(q.x * 83.0 - q.y * 71.0) + 0.5 * sin(q.x * 131.0 + q.y * 149.0);
    float drops = sin(up * 1.5707963 + waves.w * 7.0 + 1.7 * thread) + 0.6 * sin(up * 3.9269908 + waves.w * 13.0 - 2.3 * thread);
    float falls = 0.5 + 0.5 * smoothstep(-1.6, 1.8, thread + 0.6 * drops);
    white = mix(white, falls, smoothstep(0.7, 1.6, steep));
    // It boils where it lands.
    float boils = sin(q.x * 59.0 + 2.0 * sin(q.y * 31.0 + waves.w * 2.1)) + sin(q.y * 67.0 + 2.0 * sin(q.x * 29.0 - waves.w * 2.7));
    return max(white, smoothstep(0.0, 0.7, foot + 0.18 * boils * step(0.01, foot)) * 0.92);
}
#endif
void main() {
    if (is_cut()) discard;
    float clear = (abs(v_mark) * 127.0 - 1.0) / 126.0;
    vec3 way = normalize(v_place - viewer), n = normalize(v_normal);
    bool water = v_mark < 0.0;
    float crest = 0.0; // light that waves gather below them, or spread
#ifdef SEAS
    float white = foam(v_place.xz + waves.xz, v_place.y + waves.y, length(n.xz) / max(abs(n.y), 0.05), v_foot);
#endif
    if (water && abs(n.y) > 0.5) {
        vec2 at = v_place.xz + waves.xz;
        float far = max(length(fwidth(v_place.xz)), 1e-5);
        vec2 lean = slope(at, far) * 0.075;
        crest = clamp(dot(lean, vec2(0.8, 0.6)) * 1.6, -0.35, 0.5);
        n = normalize(vec3(-lean.x, 1.0, -lean.y)) * sign(n.y);
    }
    bool under = way.y > 0.0; // of the surface, for the sea
    if (dot(n, way) > 0.0) n = reflect(n, way);
    float faces = clamp(-dot(n, way), 0.0, 1.0);
    // What looks along a surface sees what it mirrors, and not what is behind it.
    float mirrors = 0.03 + (water ? 0.75 : 0.6) * pow(1.0 - faces, 5.0);
    vec3 base = v_color.rgb;
    vec3 hue = base / max(max(base.r, max(base.g, base.b)), 0.05);
#ifdef SEAS
    // The way through it is longer from the side. From below there is only air behind it.
    vec3 left = v_deep < 0.0 ? vec3(0.0) : under ? vec3(0.6, 0.8, 0.85) : exp(-TAKES * v_deep / max(faces, 0.12));
    left *= 1.0 - white;
    if (!adds) {
        fragment = vec4(left * (1.0 - mirrors) * (1.0 + crest) * (1.0 - v_haze), 1.0);
        return;
    }
#else
    if (!adds) {
        // The way through it is longer from the side.
        vec3 left = clear * pow(mix(vec3(1.0), hue, 0.9), vec3(1.0 / (0.35 + 0.65 * faces)));
        left *= 1.0 + crest;
        fragment = vec4(mix(left * (1.0 - mirrors), vec3(1.0), v_haze), 1.0);
        return;
    }
#endif
    material(base, n);
    float open = under_clouds();
    vec3 light = v_shine, spark = vec3(0.0);
    vec3 back = reflect(way, n);
    for (int i = 0; i < shaded; i++) {
        float here = comes(i) * (i == 0 ? open : 1.0);
        light += light_colour[i] * v_sun[i] * here;
        if (glossy) highlight(light_from[i], light_colour[i] * here);
        if (!glossy || surface.x < 1.0)
            spark += light_colour[i] * here * pow(max(dot(back, light_from[i]), 0.0), water ? 240.0 : 700.0);
    }
    light += near_light(vec3(0.0));
    if (glossy) {
        for (int i = shaded; i < lights; i++) highlight(light_from[i], light_colour[i]);
    }
    back.y = abs(back.y);
    vec3 sky = airy > 0.5 ? gradient(back) : fog.rgb;
    vec3 shine = sky * mirrors + spark * 2.2;
    if (glossy) {
        vec3 reflected = reflection();
        if (surface.w > 0.0) reflected = sqrt(max(reflected, vec3(0.0)));
        shine = mix(shine, reflected, surface.x);
    }
#ifdef STUDIO
    // Thin dielectric coating. The light boxes replace the sun glint on glass.
    if (!water && surface.x > 0.0) {
        vec3 radiance = studio(reflect(way, n), v_finish.x * v_finish.x);
        shine = display_colour(radiance * mirrors * 0.18);
    }
#endif
#ifdef SEAS
    vec3 colour = base * light * (1.0 - left) * (1.0 - mirrors) * (1.0 + crest) + shine;
    colour = mix(colour, vec3(0.86, 0.92, 0.95) * light, white);
    vec3 behind = airy > 0.5 && v_haze > 0.001 ? gradient(way) : fog.rgb;
    float alpha = mix(1.0, 0.5 * dot(light, vec3(0.299, 0.587, 0.114)), tells);
    if (tells * airy > 0.5) alpha = min(alpha, 0.88);
    fragment = vec4(finish_colour(mix(colour, behind, v_haze)), bloom ? 0.0 : alpha);
#else
    vec3 colour = base * light * (1.0 - clear) * (1.0 + crest) + shine;
    fragment = vec4(colour * (1.0 - v_haze), bloom ? v_emit : 1.0);
#endif
}
#elif !defined(STUDIO)
void main() {
    if (is_cut()) discard;
    if (caps && !gl_FrontFacing) {
        if (!is_opened()) discard;
        // The inside of what is cut has no light of its own.
        vec3 dim = v_color.rgb * 0.55;
#ifdef SHADOWS
        dim *= v_shine;
#endif
        fragment = vec4(finish_colour(dim), bloom ? 0.0 : 1.0);
        return;
    }
    // Lines a pixel or so wide, until cells get too small for them.
    vec2 pixel = max(fwidth(v_edge), vec2(1e-6));
    vec2 away = (0.5 - abs(fract(v_edge) - 0.5)) / pixel;
    float line = 1.0 - smoothstep(0.5, 1.5, min(away.x, away.y));
    float seen = 1.0 - smoothstep(0.15, 0.4, max(pixel.x, pixel.y));
    vec3 color = v_color.rgb;
    vec3 more = vec3(0.0), through_leaf = vec3(0.0);
#if defined(PATCHES) || defined(THINGS)
    vec3 bump = texture_light(color, v_finish, surface.w);
#else
    vec3 bump = vec3(0.0);
#endif
    material(color, v_normal + bump);
#ifdef SHADOWS
    for (int i = 0; i < shaded; i++) {
        vec3 falls = vec3(v_sun[i]);
#if defined(PATCHES) || defined(THINGS)
        falls = max(falls + dot(bump, light_from[i]) * min(1.0, 8.0 * v_sun[i]), vec3(0.0));
#endif
#if defined(PLANTS) || defined(PATCHES)
        if (i == 0 && v_through > 0.0) {
            float open = comes(i);
            vec3 sun = light_colour[i] * under_clouds();
            more += sun * falls * open;
            through_leaf = sun * vec3(0.56, 0.43, 0.10) * v_through * mix(0.34, 1.0, open);
            continue;
        }
#endif
        if (falls.r > 0.0) {
            vec3 light = light_colour[i] * comes(i) * (i == 0 ? under_clouds() : 1.0);
            more += light * falls;
            if (glossy) highlight(light_from[i], light);
        }
    }
    if (lamps > 0) more += near_light(bump);
    vec3 behind = airy > 0.5 && v_haze > 0.001 ? gradient(normalize(v_place - viewer)) : fog.rgb;
#ifdef THINGS
    if (v_display.z > 0.5)
        color = textureLod(programme, v_display.xy, 0.0).rgb;
#endif
    // A glowing face keeps its own colour even in full light.
    vec3 direct = v_shine + more;
    if (surface.w > 0.0) {
        // Preserve the artist's ambient exposure. Shade cast shadows,
        // lamps and transmitted light as independent sources.
        vec3 power = v_shine * v_shine + more * (more + 1.25 * v_shine);
        vec3 lit = color * color * power + through_leaf * through_leaf;
        color = mix(sqrt(max(lit, vec3(0.0))), color, v_emit);
    } else {
        color = color * mix(direct, vec3(1.0), v_emit) + through_leaf;
    }
#if defined(THINGS) || defined(BONES)
    if (rim > 0.0 && v_own > 0.5 && airy > 0.5 && dot(v_normal, v_normal) > 0.01) {
        vec3 way = normalize(v_place - viewer);
        float edge = 1.0 - clamp(abs(dot(normalize(v_normal), way)), 0.0, 1.0);
        float strength = mix(0.90, 0.045, smoothstep(0.0, 0.65, sunward.y));
        vec3 sky = gradient(way);
        color += rim * strength * edge * edge * (0.4 + 0.6 * edge) * sky / max(0.115, max(sky.r, sky.b));
    }
#endif
    int first = shaded;
#else
    if (lamps > 0) more = near_light(bump);
    color += v_base * more;
    int first = 0;
#endif
    if (glossy) {
        for (int i = first; i < lights; i++) highlight(light_from[i], light_colour[i]);
        vec3 shine = reflection();
        if (v_finish.z > 0.5) {
            float fleck = fract(52.9829 * fract(dot(floor(v_place * 64.0), vec3(0.0671, 0.037, 0.0058))));
            shine += smoothstep(0.94, 1.0, fleck) * 0.18 * more * (1.0 - smoothstep(4.0, 15.0, distance(viewer, v_place)));
        }
        if (surface.w > 0.0) {
            vec3 diffuse = color * color * (1.0 - metal) * (1.0 - world_fresnel());
            color = sqrt(max(diffuse + shine, vec3(0.0)));
        } else {
            color += surface.x * (shine - metal * color);
        }
    }
#ifdef SHADOWS
    color = mix(color, behind, v_haze);
#endif
    if (v_emit > 0.0 && grade) color *= mix(vec3(1.0), vec3(1.15, 0.83, 0.59), v_emit * smoothstep(0.05, 0.3, color.r - color.b));
    float light = v_light + dot(more, vec3(0.299, 0.587, 0.114));
    // What is seen through keeps its own alpha. Between corners, 1 may be a little less.
    float alpha = v_color.a < 0.995 ? v_color.a : mix(1.0, 0.5 * light, tells);
    // Above this are clouds.
    if (tells * airy > 0.5) alpha = min(alpha, 0.88);
    // Plain pictures can use alpha for light that comes from the material itself.
    if (bloom && v_color.a >= 0.995) alpha = v_emit;
#ifdef THINGS
    fragment = vec4(grid_colour(finish_colour(color)), alpha);
#else
    fragment = vec4(finish_colour(color) * (1.0 - 0.6 * line * seen * edges), alpha);
#endif
}
#endif
#endif");

/// One over how far haze lets one see, and what makes depth logarithmic, or 0 for none.
pub(crate) fn depth(space: Option<(f64, bool)>, fog: f32, air: bool) -> (f32, f32) {
    let haze = match space {
        Some(_) if air => 1.0 / if fog > 0.0 { fog } else { air::CLEAR },
        Some((_, true)) => 1.0 / HAZE,
        _ if fog > 0.0 => 1.0 / fog,
        _ => 0.0,
    };
    let log_depth = match space {
        Some((size, _)) if size > EXACT => logarithmic(),
        _ => 0.0,
    };
    (haze, log_depth)
}

/// What makes depth logarithmic.
fn logarithmic() -> f32 {
    2.0 / (1.0 + FAR).log2()
}

pub(crate) struct Program {
    program: glow::Program,
    view_projection: Option<glow::UniformLocation>,
    pub(crate) placement: Option<glow::UniformLocation>,
    tint: Option<glow::UniformLocation>,
    fog: Option<glow::UniformLocation>,
    log_depth: Option<glow::UniformLocation>,
    /// What isn't drawn so that someone is seen, and if the insides of it are.
    cut: [Option<glow::UniformLocation>; 4],
    pub(crate) edges: Option<glow::UniformLocation>,
    bloom: Option<glow::UniformLocation>,
    tells: Option<glow::UniformLocation>,
    /// Only of patches, as the next two.
    smoothness: Option<glow::UniformLocation>,
    shift: Option<glow::UniformLocation>,
    apron: Option<glow::UniformLocation>,
    clear: Option<glow::UniformLocation>,
    /// Of the light, from above and below, of where lights are, their colours and numbers.
    light: [Option<glow::UniformLocation>; 6],
    /// Of the shadows: matrices, how wide pixels are, and the pictures.
    shadows: [Option<glow::UniformLocation>; 3],
    /// Of the lamps: how many, where they are, where they point, and their colours.
    lamps: [Option<glow::UniformLocation>; 4],
    /// Of the clouds before the first light: how it sees them, the picture, and how much they take.
    veil: [Option<glow::UniformLocation>; 3],
    mist: Option<glow::UniformLocation>,
    surface: Option<glow::UniformLocation>,
    grain: Option<glow::UniformLocation>,
    programme: Option<glow::UniformLocation>,
    rim: Option<glow::UniformLocation>,
    through: Option<glow::UniformLocation>,
    wind: Option<glow::UniformLocation>,
    waves: Option<glow::UniformLocation>,
    /// Of what bends: the bones, and how dark it is.
    pub(crate) bones: [Option<glow::UniformLocation>; 2],
    pub(crate) adds: Option<glow::UniformLocation>,
    air: Places,
}

impl Program {
    pub(crate) unsafe fn new(gl: &glow::Context, header: &str) -> Result<Self, String> {
        unsafe {
            let numbers = format!(
                "#define LIGHTS {LIGHTS}\n#define SHADED {SHADED}\n#define RINGS {RINGS}\n#define LAMPS {LAMPS}\n"
            );
            let program = shader(gl, &format!("{header}{numbers}{GLSL}"), VERTEX, FRAGMENT)?;
            let uniform = |name| gl.get_uniform_location(program, name);
            Ok(Self {
                view_projection: uniform("view_projection"),
                placement: uniform("placement"),
                tint: uniform("tint"),
                fog: uniform("fog"),
                log_depth: uniform("log_depth"),
                cut: ["cut_from", "cut_to", "cut_roof", "caps"].map(uniform),
                edges: uniform("edges"),
                bloom: uniform("bloom"),
                tells: uniform("tells"),
                smoothness: uniform("smoothness"),
                shift: uniform("shift"),
                apron: uniform("apron"),
                clear: uniform("clear"),
                light: [
                    "above",
                    "below",
                    "light_from",
                    "light_colour",
                    "lights",
                    "shaded",
                ]
                .map(uniform),
                shadows: ["rings", "pixels", "shadows"].map(uniform),
                lamps: ["lamps", "lamp_at", "lamp_to", "lamp_colour"].map(uniform),
                veil: ["veil", "veils", "veiled"].map(uniform),
                wind: uniform("wind"),
                through: uniform("through"),
                programme: uniform("programme"),
                rim: uniform("rim"),
                mist: uniform("mist"),
                surface: uniform("surface"),
                grain: uniform("grain"),
                waves: uniform("waves"),
                bones: ["bones", "dark"].map(uniform),
                adds: uniform("adds"),
                air: Places::new(gl, program),
                program,
            })
        }
    }

    /// After `start`: what is cut open shows its insides, for closed shapes only.
    pub(crate) unsafe fn cap(&self, gl: &glow::Context, lit: &Lit) {
        if lit.cut.is_some() {
            unsafe {
                gl.uniform_1_i32(self.cut[3].as_ref(), 1);
                gl.disable(glow::CULL_FACE);
            }
        }
    }

    /// `space` is the size of the root of the chunks, if any, and whether there is haze.
    pub(crate) unsafe fn start(
        &self,
        gl: &glow::Context,
        matrix: Mat4,
        space: Option<(f64, bool)>,
        lit: &Lit,
    ) {
        let (haze, log_depth) = depth(space, lit.fog, lit.air.is_some());
        unsafe {
            gl.use_program(Some(self.program));
            gl.uniform_matrix_4_f32_slice(self.view_projection.as_ref(), false, matrix.as_ref());
            gl.uniform_4_f32(self.tint.as_ref(), 0.0, 0.0, 0.0, 0.0);
            gl.uniform_1_f32(self.log_depth.as_ref(), log_depth);
            gl.uniform_1_i32(self.bloom.as_ref(), i32::from(lit.effects.bloom));
            gl.uniform_1_f32(self.tells.as_ref(), if lit.tells { 1.0 } else { 0.0 });
            let [from, to, roof, caps] = self.cut.each_ref().map(Option::as_ref);
            let cut = lit.cut.unwrap_or_default();
            gl.uniform_4_f32_slice(from, &cut.from.to_array());
            gl.uniform_4_f32_slice(to, &cut.to.to_array());
            gl.uniform_3_f32_slice(roof, &cut.roof.to_array());
            gl.uniform_1_i32(caps, 0);
            self.air
                .set(gl, lit.air.as_ref(), lit.viewer, lit.effects.grade);
            let [r, g, b] = lit.colour.to_array();
            gl.uniform_4_f32(self.fog.as_ref(), r, g, b, haze);
            let [above, below, from, colours, lights, shaded] =
                self.light.each_ref().map(Option::as_ref);
            gl.uniform_3_f32_slice(above, &lit.above.to_array());
            gl.uniform_3_f32_slice(below, &lit.below.to_array());
            gl.uniform_3_f32_slice(from, lit.from.as_flattened());
            gl.uniform_3_f32_slice(colours, lit.colours.as_flattened());
            gl.uniform_1_i32(lights, lit.lights);
            let [count, at, to, colours] = self.lamps.each_ref().map(Option::as_ref);
            gl.uniform_1_i32(count, lit.lamps.count);
            if lit.lamps.count > 0 {
                gl.uniform_4_f32_slice(at, lit.lamps.at.as_flattened());
                gl.uniform_4_f32_slice(to, lit.lamps.to.as_flattened());
                gl.uniform_4_f32_slice(colours, lit.lamps.colours.as_flattened());
            }
            let [rings, pixels, shadows] = self.shadows.each_ref().map(Option::as_ref);
            // Without shadows, all lights are plain ones.
            let shades = if shadows.is_some() {
                lit.rings.len() / RINGS
            } else {
                0
            };
            gl.uniform_1_i32(shaded, shades as i32);
            let detail = |on| if on { lit.detail } else { 0.0 };
            gl.uniform_4_f32(
                self.surface.as_ref(),
                detail(lit.effects.surfaces),
                lit.wet,
                f32::from(lit.land),
                f32::from(
                    lit.land && lit.effects.surfaces && lit.effects.world_light && !lit.styled,
                ),
            );
            if let Some(place) = &self.mist {
                let dusk = lit.air.as_ref().map_or(0., |air| {
                    (1.0 - ((air.sun.y - 0.035).abs() * 5.5)).clamp(0., 1.)
                });
                gl.uniform_1_f32(Some(place), detail(lit.effects.mist) * dusk);
            }
            gl.uniform_1_f32(self.grain.as_ref(), detail(lit.effects.grain));
            gl.uniform_1_f32(self.rim.as_ref(), detail(lit.effects.rim));
            // After sunset the first shadow may belong to the moon.
            if let Some(place) = &self.through {
                let sun = lit
                    .air
                    .as_ref()
                    .is_some_and(|a| a.sun.y > 0. && a.sun.dot(Vec3::from(lit.from[0])) > 0.999);
                gl.uniform_1_f32(Some(place), detail(lit.effects.leaves && sun && shades > 0));
            }
            gl.uniform_1_i32(shadows, 1);
            gl.uniform_1_i32(self.programme.as_ref(), 6);
            gl.uniform_4_f32_slice(self.wind.as_ref(), &lit.wind);
            gl.uniform_4_f32_slice(self.waves.as_ref(), &lit.waves);
            let [veil, veils, veiled] = self.veil.each_ref().map(Option::as_ref);
            gl.uniform_1_i32(veils, 2);
            gl.uniform_1_f32(veiled, lit.veil.map_or(0.0, |_| VEILED));
            if let Some(matrix) = lit.veil {
                gl.uniform_matrix_4_f32_slice(veil, false, matrix.as_ref());
            }
            if shades > 0 {
                let all: Vec<f32> = lit
                    .rings
                    .iter()
                    .flat_map(|r| r.matrix.to_cols_array())
                    .collect();
                gl.uniform_matrix_4_f32_slice(rings, false, &all);
                let all: Vec<f32> = lit.rings.iter().map(|r| r.pixel).collect();
                gl.uniform_1_f32_slice(pixels, &all);
            }
        }
    }
}

/// How much a thick cloud takes of the light that it is before.
const VEILED: f32 = 0.72;

/// An infinite reflecting plane behind the models. Use a translucent sheet on
/// the plane to tint the reflection. All opaque models must be on the eye side.
#[derive(Clone, Copy, Debug)]
pub struct Mirror {
    pub point: DVec3,
    pub normal: Vec3,
}

impl Mirror {
    fn matrix(self, base: DVec3) -> Option<Mat4> {
        let n = self.normal.try_normalize()?;
        let shift = 2.0 * n.dot((self.point - base).as_vec3()) * n;
        Some(Mat4::from_cols(
            Vec3::X.reflect(n).extend(0.0),
            Vec3::Y.reflect(n).extend(0.0),
            Vec3::Z.reflect(n).extend(0.0),
            shift.extend(1.0),
        ))
    }
}

pub struct Renderer {
    /// Reflect opaque instances behind this plane, before drawing glass.
    pub mirror: Option<Mirror>,
    pub effects: Effects,
    pub ease: f32,
    /// Ground colours carry the finish of the land.
    pub land: bool,
    wet: f32,
    beams: crate::beams::Beams,
    pub wind: Option<Vec3>,
    leaf_casts: Program,
    pub groups: crate::particles::Groups,
    particles: crate::particles::Particles,
    /// Over the world, for the next eye.
    pub wires: Vec<crate::wires::Wire>,
    wire: crate::wires::Wires,
    gl: std::rc::Rc<glow::Context>,
    program: Program,
    patches: Program,
    /// The same, with the shadows of things.
    patches_shaded: Program,
    /// Draws those that are water that moves.
    seas: Program,
    /// Was there any since the time was set?
    seas_seen: Cell<bool>,
    plants: Plants,
    chunks: HashMap<Key, ChunkBuffers>,
    triangles: (glow::VertexArray, glow::Buffer),
    indices: glow::Buffer,
    lines: (glow::VertexArray, glow::Buffer),
    index_count: i32,
    line_count: i32,
    /// What moves, drawn among the chunks, around a place.
    things: Things,
    things_around: DVec3,
    figures: Figures,
    figures_around: DVec3,
    still_around: DVec3,
    /// Are those that stay drawn now?
    shows_still: bool,
    /// Triangles that move, as the things.
    triangles_loose: (glow::VertexArray, glow::Buffer),
    loose_count: i32,
    triangles_around: DVec3,
    /// Draws those as what throws shadows.
    casts: Program,
    loose_ball: Ball,
    sky: Sky,
    /// How many pictures of shadows are wanted, and those, unless the machine can't have them.
    layers: i32,
    shadows: Option<Shadows>,
    /// Made for the first sky with air. An error says why it can't be.
    backdrop: Option<Result<Backdrop, String>>,
    /// The time, for waves.
    seconds: f32,
    offscreen: Option<Offscreen>,
    feed: Option<Offscreen>,
    /// Is the alpha of what is drawn now the light on it?
    tells: bool,
    styled: bool,
    /// Made when a picture first needs them. An error says why they can't be.
    filters: Option<Result<Filters, String>>,
}

pub(crate) struct ChunkBuffers {
    /// With the number on the surface, in each apron, in the lids, of
    /// see-through ones and of water that moves, one after another.
    patches: Option<(glow::VertexArray, glow::Buffer, [i32; 10])>,
    leaves: i32,
    pub(crate) plants: Vec<Plant>,
    /// Largest scale of a plant. With the size of the models it tells how far plants
    /// may stick out of the chunk; models may come later or change.
    largest: f32,
    /// Size of the patches.
    bytes: usize,
}

impl ChunkBuffers {
    unsafe fn new(gl: &glow::Context, mesh: &Mesh) -> Result<Self, String> {
        let mut chunk = Self {
            patches: None,
            leaves: mesh.leaves.len() as i32,
            plants: mesh.plants.clone(),
            bytes: size_of_val(&mesh.patches[..]),
            largest: mesh.plants.iter().fold(0.0, |r: f32, p| {
                r.max(p.instance.width.max(p.instance.height))
            }),
        };
        unsafe {
            if !mesh.patches.is_empty() {
                let array = gl.create_vertex_array()?;
                let buffer = gl.create_buffer()?;
                gl.bind_vertex_array(Some(array));
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
                let patches = bytemuck::cast_slice(&mesh.patches);
                if mesh.leaves.is_empty() && mesh.normals.is_empty() {
                    gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, patches, glow::STATIC_DRAW);
                } else {
                    let count = mesh.patches.len();
                    let mut data = Vec::with_capacity(patches.len() + count * 5);
                    data.extend_from_slice(patches);
                    if !mesh.normals.is_empty() {
                        data.extend_from_slice(bytemuck::cast_slice(&mesh.normals));
                        data.resize(patches.len() + 4 * count, 0);
                        gl.vertex_attrib_pointer_f32(
                            2,
                            4,
                            glow::UNSIGNED_BYTE,
                            false,
                            4,
                            patches.len() as i32,
                        );
                        gl.enable_vertex_attrib_array(2);
                        gl.vertex_attrib_divisor(2, 1);
                    }
                    if !mesh.leaves.is_empty() {
                        let start = data.len();
                        data.extend(mesh.leaves.iter().map(|mask| 16 | mask));
                        data.resize(start + count, 0);
                        gl.vertex_attrib_pointer_f32(
                            1,
                            1,
                            glow::UNSIGNED_BYTE,
                            false,
                            1,
                            start as i32,
                        );
                        gl.enable_vertex_attrib_array(1);
                        gl.vertex_attrib_divisor(1, 1);
                    }
                    chunk.bytes = data.len();
                    gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &data, glow::STATIC_DRAW);
                }
                patches_from(gl, 0);
                gl.enable_vertex_attrib_array(0);
                gl.vertex_attrib_divisor(0, 1);
                chunk.patches = Some((
                    array,
                    buffer,
                    std::array::from_fn(|i| match i {
                        0 => mesh.surface().len() as i32,
                        8 => mesh.clear as i32,
                        9 => mesh.seas as i32,
                        _ => mesh.aprons[i - 1] as i32,
                    }),
                ));
            }
            gl.bind_vertex_array(None);
        }
        Ok(chunk)
    }
}

/// Let the bound array start at this patch of the bound buffer.
unsafe fn patches_from(gl: &glow::Context, first: i32) {
    let stride = size_of::<Patch>() as i32;
    unsafe { gl.vertex_attrib_pointer_i32(0, 4, glow::UNSIGNED_INT, stride, first * stride) };
}

/// Chunks to draw relative to a viewer.
pub struct Chunks<'a> {
    pub keys: &'a [Key],
    /// Side of the root, in metres.
    pub size: f64,
    /// Sides of each where the LOD changes, as bits.
    pub borders: &'a [u8],
    pub eye: DVec3,
    /// Fade into the sky far away.
    pub haze: bool,
    pub tint_lod: bool,
    /// Draw the edges of cells.
    pub edges: bool,
    /// How far corners move to the surface, 0 to 1.
    pub smooth: f32,
    pub plants: bool,
    /// Close the gaps between LODs.
    pub walls: bool,
    /// What isn't drawn, so that someone can be seen.
    pub cut: Option<Cut>,
}

/// What is left out of a picture, so that one sees someone among trees and in buildings. It is all
/// still there: it throws its shadow, and things fall on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    /// Where their feet are, and how high over them the middle is that one wants to see.
    pub feet: DVec3,
    pub middle: f64,
    /// Metres around the way from the eye to them that are open, or 0.
    pub clear: f32,
    /// Nothing is drawn from so many metres over their feet on, and how far around them.
    pub roof: Option<(f32, f32)>,
}

impl Cut {
    /// As the shaders want it, for places that count from `base`. Nothing if nothing is left out.
    fn seen(&self, eye: DVec3, base: DVec3) -> Option<Cutting> {
        let to = self.feet + DVec3::Y * self.middle;
        let feet = (self.feet.y - base.y) as f32;
        // Whoever looks out of their own eyes has nothing before them.
        let clear = if eye.distance(to) > 1.0 {
            self.clear
        } else {
            0.0
        };
        let roof = self.roof.filter(|(_, reach)| *reach > 0.0);
        (clear > 0.0 || roof.is_some()).then(|| Cutting {
            from: (eye - base).as_vec3().extend(feet),
            to: (to - base).as_vec3().extend(clear),
            roof: roof.map_or(Vec3::ZERO, |(high, reach)| {
                Vec3::new(feet + high, reach, 0.0)
            }),
        })
    }
}

/// See `cut_from`, `cut_to` and `cut_roof` in the shaders.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Cutting {
    from: Vec4,
    to: Vec4,
    roof: Vec3,
}

/// What a frame shows: the uploaded mesh, or chunks if given.
pub struct Pass<'a> {
    pub view_projection: Mat4,
    pub chunks: Option<Chunks<'a>>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Drawn {
    pub chunks: usize,
    pub triangles: usize,
    pub plants: usize,
}

struct Offscreen {
    size: (i32, i32),
    framebuffer: glow::Framebuffer,
    colour: glow::Texture,
    depth: glow::Renderbuffer,
}

impl Renderer {
    /// The context must be current, now and in every later call.
    pub fn new(gl: glow::Context) -> Result<Self, String> {
        Self::with_context(std::rc::Rc::new(gl))
    }

    /// An independent scene on the same GPU context, e.g. for an in-world display.
    pub fn another_scene(&self) -> Result<Self, String> {
        Self::with_context(self.gl.clone())
    }

    fn with_context(gl: std::rc::Rc<glow::Context>) -> Result<Self, String> {
        let header = header(&gl);
        // SAFETY: plain GL calls on a current context; buffers match the
        // attribute layout of `Vertex`.
        unsafe {
            let program = Program::new(&gl, &format!("{header}#define SHADOWS\n"))?;
            let casts = Program::new(&gl, &format!("{header}#define CASTS\n"))?;
            let header_patches = format!(
                "{header}#define PATCHES\n#define CELLS {CHUNK_CELLS}.0\n#define STEPS {STEPS}\n"
            );
            let patches = Program::new(&gl, &header_patches)?;
            let patches_shaded = Program::new(&gl, &format!("{header_patches}#define SHADOWS\n"))?;
            let seas = format!("{header_patches}#define SHADOWS\n#define CLEAR\n#define SEAS\n");
            let seas = Program::new(&gl, &seas)?;
            let plants = Plants::new(&gl, &format!("{header}#define PLANTS\n"))?;
            let triangles = vertex_array(&gl)?;
            let indices = gl.create_buffer()?;
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(indices));
            let lines = vertex_array(&gl)?;
            let things = Things::new(&gl, header)?;
            let figures = Figures::new(&gl, header)?;
            let triangles_loose = vertex_array(&gl)?;
            gl.bind_vertex_array(None);
            Ok(Self {
                mirror: None,
                effects: Effects::default(),
                ease: 1.0,
                land: false,
                wet: 0.0,
                beams: crate::beams::Beams::new(&gl, header)?,
                wind: None,
                leaf_casts: Program::new(&gl, &format!("{header_patches}#define CASTS\n"))?,
                groups: Default::default(),
                particles: crate::particles::Particles::new(&gl, header)?,
                wires: Vec::new(),
                wire: crate::wires::Wires::new(&gl, header)?,
                chunks: HashMap::new(),
                gl,
                program,
                patches,
                patches_shaded,
                seas,
                seas_seen: Cell::new(false),
                plants,
                triangles,
                indices,
                lines,
                index_count: 0,
                line_count: 0,
                things,
                things_around: DVec3::ZERO,
                figures,
                figures_around: DVec3::ZERO,
                still_around: DVec3::ZERO,
                shows_still: false,
                triangles_loose,
                loose_count: 0,
                triangles_around: DVec3::ZERO,
                casts,
                loose_ball: (Vec3::ZERO, 0.0),
                sky: Sky::default(),
                layers: 0,
                shadows: None,
                backdrop: None,
                offscreen: None,
                feed: None,
                tells: false,
                styled: false,
                seconds: 0.0,
                filters: None,
            })
        }
    }

    pub fn gl(&self) -> &glow::Context {
        &self.gl
    }

    pub fn description(&self) -> String {
        // SAFETY: simple query.
        unsafe {
            let get = |name| self.gl.get_parameter_string(name);
            format!("{} | {}", get(glow::RENDERER), get(glow::VERSION))
        }
    }

    /// The light from now on. Things and loose triangles throw shadows, on each other and on chunks.
    /// Plants only get the light, and like chunks throw none. Lamps light all, without shadows.
    pub fn set_sky(&mut self, sky: Sky) {
        let layers = Shadows::layers(&sky);
        if let Some(rain) = sky.air.as_ref().and_then(|a| a.rain).filter(|r| !r.snow) {
            self.wet = self.wet.max((rain.amount * 2.).min(1.));
        }
        self.sky = sky;
        if self.sky.air.is_some() {
            let gl = &self.gl;
            // SAFETY: the context is current.
            let made = || unsafe { Backdrop::new(gl, header(gl)) };
            if self.backdrop.get_or_insert_with(made).is_err() {
                self.sky.air = None;
            }
        }
        // Pictures in a picture have another sky in each frame, and those that are too many don't matter.
        if layers <= self.layers {
            return;
        }
        self.layers = layers;
        // SAFETY: the context is current, and the old ones are no longer used.
        unsafe {
            if let Some(old) = self.shadows.take() {
                old.free(&self.gl);
            }
            self.shadows = Shadows::new(&self.gl, layers).ok();
        }
    }

    /// What the time is, for water.
    pub fn set_seconds(&mut self, seconds: f32) {
        let elapsed = seconds - self.seconds;
        self.wet = if elapsed < 0.0 {
            0.0
        } else {
            (self.wet - elapsed / 45.).max(0.)
        };
        self.seconds = seconds;
        self.seas_seen.set(false);
    }

    /// Is there water that moves?
    pub fn has_waves(&self) -> bool {
        self.seas_seen.get() || self.things.has_waves()
    }

    /// Changes the clouds a little, or makes all of them as they should be now.
    pub fn grow_clouds(&mut self, all: bool) {
        let clouds = self.sky.air.as_ref().and_then(|a| a.clouds.as_ref());
        if let (Some(clouds), Some(Ok(backdrop))) = (clouds, &mut self.backdrop) {
            // SAFETY: the context is current.
            unsafe { backdrop.clouds.grow(&self.gl, clouds, all) }
        }
    }

    /// Why there is no sky with air here, if there can't be.
    pub fn no_air(&self) -> Option<&str> {
        self.backdrop.as_ref()?.as_ref().err().map(String::as_str)
    }

    /// Use these models for plants.
    pub fn set_models(&mut self, library: Library) {
        // SAFETY: the context is current.
        unsafe { self.plants.upload(&self.gl, library) }
    }

    /// Light models with a fixed studio reflection environment, linear lighting
    /// and a filmic shoulder. Compile the extra shaders only on first use.
    pub fn set_studio(&mut self, enabled: bool) -> Result<(), String> {
        // SAFETY: the renderer owns the programs and its context is current.
        unsafe { self.things.set_studio(&self.gl, header(&self.gl), enabled) }
    }

    /// Use these models for things, in metres from their middles.
    pub fn set_things(&mut self, library: Library) {
        // SAFETY: the context is current.
        unsafe { self.things.upload(&self.gl, library) }
    }

    /// Attach an optional octree grid to opaque things in unit root coordinates.
    /// Supply [crate::surface::SurfaceCache::grid_levels] for each vertex, or
    /// zero to exclude it. Pass first = 0 initially. After changing a tail,
    /// supply the full slice and the first changed vertex to upload just that tail.
    pub fn set_thing_grid(&mut self, levels: &[u8], first: usize) {
        // SAFETY: the renderer owns the current context and the model buffers.
        unsafe { self.things.set_grid(&self.gl, levels, first) }
    }

    /// Show or hide the grid without uploading geometry or changing materials.
    pub fn show_thing_grid(&mut self, show: bool) {
        self.things.grid_style = if show { 1. } else { 0. };
    }

    /// Show just the visible cell edges on dark faces. Use with
    /// [crate::models::Library::add_voxel_world] for hidden-line cube views.
    pub fn show_voxel_wires(&mut self) {
        self.things.grid_style = 2.;
    }

    /// Edit a contiguous span of the current thing library in place. Keep the
    /// original model bounds, indices and opaque/clear classification valid.
    pub fn update_thing_vertices(&mut self, first: usize, vertices: &[Vertex]) {
        // SAFETY: the context is current.
        unsafe { self.things.update_vertices(&self.gl, first, vertices) }
    }

    /// Replace the geometry from the given model and vertex onwards. The
    /// earlier models and vertices must be unchanged. Re-submit loose instances
    /// afterwards. Edited models cast shadows with their current geometry.
    pub fn replace_thing_tail(&mut self, library: &Library, first: usize, vertex: usize) {
        // SAFETY: the context is current.
        unsafe { self.things.replace_tail(&self.gl, library, first, vertex) }
    }

    /// More of these have come after those that were there.
    pub fn grow_things(&mut self, library: &Library) {
        // SAFETY: the context is current.
        unsafe { self.things.grow(&self.gl, library) }
    }

    /// Bytes of chunks on the GPU.
    pub fn chunk_bytes(&self) -> usize {
        self.chunks.values().map(|c| c.bytes).sum()
    }

    pub fn upload(&mut self, mesh: &Mesh) {
        let gl = &self.gl;
        // SAFETY: the slices outlive the calls, which copy them.
        unsafe {
            gl.bind_vertex_array(Some(self.triangles.0));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.triangles.1));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                bytemuck::cast_slice(&mesh.vertices),
                glow::DYNAMIC_DRAW,
            );
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.indices));
            gl.buffer_data_u8_slice(
                glow::ELEMENT_ARRAY_BUFFER,
                bytemuck::cast_slice(&mesh.indices),
                glow::DYNAMIC_DRAW,
            );
            gl.bind_vertex_array(None);
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.lines.1));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                bytemuck::cast_slice(&mesh.lines),
                glow::DYNAMIC_DRAW,
            );
        }
        self.index_count = mesh.indices.len() as i32;
        self.line_count = mesh.lines.len() as i32;
    }

    /// Draw these things with chunks from now on, in metres from a place that should be
    /// near them. With a view from that place, what is outside of it only throws shadows.
    pub fn set_loose(&mut self, things: &[Loose], around: DVec3, view: Option<Mat4>) {
        self.things_around = around;
        self.things.place(things);
        self.see_loose(things, view);
    }

    /// A mesh that bends, for [`Self::set_figures`]. Gives its number.
    pub fn add_figure(&mut self, mesh: &Bending) -> Result<usize, String> {
        // SAFETY: the context is current.
        unsafe { self.figures.add(&self.gl, mesh) }
    }

    /// Forgets all meshes that bend.
    pub fn clear_figures(&mut self) {
        // SAFETY: the context is current.
        unsafe { self.figures.clear(&self.gl) }
    }

    /// Draw these with chunks from now on, in metres from a place near them.
    pub fn set_figures(&mut self, all: Vec<Posed>, around: DVec3) {
        self.figures_around = around;
        self.figures.place(all);
    }

    /// Another view of the same things, from the same place. Only their models may be others.
    pub fn see_loose(&mut self, things: &[Loose], view: Option<Mat4>) {
        let planes = view.map(side_planes);
        let planes = planes.as_ref().map_or(&[][..], |p| &p[..]);
        // SAFETY: the context is current.
        unsafe { self.things.see(&self.gl, things, planes) }
    }

    /// Draw these too from now on, which cost little while they stay as they are, however many they
    /// are. They are gone after [`Self::set_things`]. `ends` says where each group of them ends, all
    /// of which are shown.
    pub fn set_still(&mut self, things: &[Loose], ends: &[usize], around: DVec3) {
        (self.still_around, self.shows_still) = (around, true);
        self.add_still(things, ends, 0);
    }

    /// The same with another batch beside the first `batches` of those that are there, the first of
    /// which [`Self::set_still`] gave. Groups are counted on from the last one that is left. This
    /// costs as much as is new.
    pub fn add_still(&mut self, things: &[Loose], ends: &[usize], batches: usize) {
        // SAFETY: the context is current.
        unsafe {
            self.things.leave(&self.gl, batches);
            self.things.stay(&self.gl, things, ends);
        }
    }

    /// Hides a group of them, or shows it again.
    pub fn show_group(&mut self, group: usize, shows: bool) {
        // SAFETY: the context is current.
        unsafe { self.things.show(&self.gl, group, shows) }
    }

    /// Leaves them out for a while, for a picture of something else.
    pub fn show_still(&mut self, shows: bool) {
        self.shows_still = shows;
    }

    /// The same for triangles, for what has no model or changes its form.
    pub fn set_loose_triangles(&mut self, triangles: &[Vertex], around: DVec3) {
        self.triangles_around = around;
        if triangles.is_empty() && self.loose_count == 0 {
            return;
        }
        self.loose_count = triangles.len() as i32;
        self.loose_ball = light::ball(triangles.iter().map(|v| v.position));
        let gl = &self.gl;
        // SAFETY: the slice outlives the call, which copies it.
        unsafe {
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.triangles_loose.1));
            let bytes = bytemuck::cast_slice(triangles);
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::DYNAMIC_DRAW);
        }
    }

    /// Draw to the bound framebuffer. Uncovered pixels get `alpha`. With shadows it is the window's
    /// own that is drawn to.
    pub fn draw(&self, pass: &Pass, (width, height): (i32, i32), alpha: f32) -> Drawn {
        self.draw_at(pass, [0, 0, width, height], alpha)
    }

    /// All of the picture in one colour, before parts of it are drawn.
    pub fn clear(&self, [r, g, b]: [f32; 3]) {
        // SAFETY: nothing else is needed for it.
        unsafe {
            self.gl.disable(glow::SCISSOR_TEST);
            self.gl.clear_color(r, g, b, 1.0);
            self.gl.clear(glow::COLOR_BUFFER_BIT);
        }
    }

    /// In a part of the picture: its left and lower side, width and height.
    pub fn draw_at(&self, pass: &Pass, part: [i32; 4], alpha: f32) -> Drawn {
        self.draw_to(None, pass, part, part, Some(alpha))
    }

    /// The same, with a filter over it. Where filters don't work, without.
    pub fn draw_filtered(&mut self, pass: &Pass, part: [i32; 4], filter: &Filter) -> Drawn {
        let [_, _, width, height] = part;
        let Some(chunks) = &pass.chunks else {
            return self.draw_at(pass, part, 1.0);
        };
        let mut filter = *filter;
        let fade = ((self.ease - 0.7) * 8.0).clamp(0.0, 1.0);
        if self.effects.corners && filter.corners == 0.0 && filter.style == Style::Plain {
            filter.corners = 0.64 * fade;
        }
        let bloom = self.effects.bloom && filter.style == Style::Plain;
        if (filter.is_none() && !bloom) || width <= 0 || height <= 0 {
            let drawn = self.draw_at(pass, part, 1.0);
            unsafe {
                self.particles
                    .draw(&self.gl, pass, part, &self.sky, &self.groups);
                self.wire.draw(&self.gl, pass, part, &self.sky, &self.wires)
            };
            return drawn;
        }
        let gl = &self.gl;
        // SAFETY: the context is current.
        let made = || unsafe { Filters::new(gl, header(gl)) };
        let filters = self.filters.get_or_insert_with(made);
        let target = match filters {
            Ok(filters) => unsafe { filters.target(gl, (width, height)) },
            Err(why) => Err(why.clone()),
        };
        let target = match target {
            Ok(target) => target,
            Err(why) => {
                // Said once, and not tried again in each frame.
                if !matches!(&self.filters, Some(Err(_))) {
                    self.filters = Some(Err(why));
                }
                return self.draw_at(pass, part, 1.0);
            }
        };
        let air = self.sky.air.is_some();
        let (haze, log_depth) = depth(Some((chunks.size, chunks.haze)), self.sky.fog, air);
        let seen = Seen {
            matrix: pass.view_projection,
            eye: chunks.eye,
            log_depth,
            haze,
            air: air && !bloom,
            glow: fade
                * self.sky.air.as_ref().map_or(0.55, |a| {
                    0.95 - 0.69 * ((a.sun.y - 0.05) * 3.0).clamp(0.0, 1.0)
                }),
            bloom,
        };
        let all = [0, 0, width, height];
        // SAFETY: the target is as large as the part.
        unsafe {
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(target));
            self.tells = true;
            self.styled = filter.style != Style::Plain;
            let drawn = self.draw_to(
                Some(target),
                pass,
                all,
                all,
                Some(if bloom { 0.0 } else { 1.0 }),
            );
            self.tells = false;
            self.particles
                .draw(&self.gl, pass, all, &self.sky, &self.groups);
            self.wire.draw(&self.gl, pass, all, &self.sky, &self.wires);
            if let Some(Ok(filters)) = &self.filters {
                filters.draw(&self.gl, &filter, &seen, part);
            }
            drawn
        }
    }

    /// Why filters don't work here, if they don't.
    pub fn no_filters(&self) -> Option<&str> {
        match &self.filters {
            Some(Err(why)) => Some(why),
            _ => None,
        }
    }

    /// Only what of the part is within `clip`, which is given in the same way.
    pub fn draw_within(&self, pass: &Pass, part: [i32; 4], clip: [i32; 4]) -> Drawn {
        self.draw_to(None, pass, part, clip, None)
    }

    fn draw_to(
        &self,
        target: Option<glow::Framebuffer>,
        pass: &Pass,
        part: [i32; 4],
        clip: [i32; 4],
        behind: Option<f32>,
    ) -> Drawn {
        let alpha = behind.unwrap_or(1.0);
        let gl = &self.gl;
        let [left, low, width, height] = part;
        // SAFETY: counts match the uploaded buffers.
        unsafe {
            let matrix = match &pass.chunks {
                Some(chunks) => {
                    let offset = chunk_base(chunks.eye) - chunks.eye;
                    pass.view_projection * Mat4::from_translation(offset.as_vec3())
                }
                None => pass.view_projection,
            };
            let pixels = height as f32 * 0.5 * matrix.row(1).truncate().length();
            let wind = self.effects.breeze(self.wind, self.seconds, pixels);
            let mut lit = self.shade(matrix, pass.chunks.as_ref(), target, wind);
            lit.wind = wind;
            // Without chunks, all places count from the middle of the world.
            let eye = pass.chunks.as_ref().map_or(DVec3::ZERO, |c| c.eye);
            let base = pass
                .chunks
                .as_ref()
                .map_or(DVec3::ZERO, |_| chunk_base(eye));
            lit.effects = self.effects;
            lit.land = self.land;
            lit.wet = self.wet;
            lit.detail = ((self.ease - 0.5) * 8.0).clamp(0.0, 1.0);
            lit.effects.bloom &= self.tells && !self.styled;
            lit.tells = self.tells && !lit.effects.bloom;
            lit.styled = self.styled;
            let [x, y, z] = base.map(|v| v.rem_euclid(light::WAVES)).to_array();
            lit.waves = [x as f32, y as f32, z as f32, self.seconds];
            lit.viewer = (eye - base).as_vec3();
            let cut = pass.chunks.as_ref().and_then(|c| c.cut);
            lit.cut = cut.and_then(|c| c.seen(eye, base));
            lit.lamps = Lamps::new(&self.sky, eye, base, &side_planes(matrix));
            let clouds = lit.air.as_ref().zip(self.backdrop.as_ref());
            if let Some((air, Ok(backdrop))) = clouds
                && !lit.rings.is_empty()
            {
                lit.veil = backdrop.clouds.veil(gl, air, &lit, base, target);
            }
            gl.viewport(left, low, width, height);
            gl.enable(glow::SCISSOR_TEST);
            gl.scissor(clip[0], clip[1], clip[2].max(0), clip[3].max(0));
            let [r, g, b] = lit.colour.to_array();
            gl.clear_color(r, g, b, alpha);
            // Without an alpha for it, what is there stays behind the picture.
            let colour = behind.map_or(0, |_| glow::COLOR_BUFFER_BIT);
            gl.clear(colour | glow::DEPTH_BUFFER_BIT);
            // The debug panel leaves it on.
            gl.disable(glow::BLEND);
            gl.enable(glow::DEPTH_TEST);
            gl.depth_func(glow::LEQUAL);
            gl.enable(glow::CULL_FACE);
            let space = pass.chunks.as_ref().map(|c| (c.size, c.haze));
            let (haze, log_depth) = depth(space, lit.fog, lit.air.is_some());
            let mut sight = Sight {
                matrix,
                viewer: lit.viewer,
                base,
                lit: &lit,
                log_depth: logarithmic(),
                alpha,
                size: (width, height),
                corner: [left, low],
                target,
            };
            let air = lit.air.as_ref().zip(self.backdrop.as_ref());
            let air = air.and_then(|(air, made)| Some((air, made.as_ref().ok()?)));
            let mut behind = 0;
            if let Some((air, backdrop)) = air {
                backdrop.draw(gl, air, &sight);
                behind = backdrop.clouds.draw(gl, air, &sight, haze, log_depth > 0.0);
                // Where the world has another kind of depth, clouds are behind all of it.
                if log_depth <= 0.0 {
                    gl.clear(glow::DEPTH_BUFFER_BIT);
                }
            }
            if let Some(feed) = &self.feed {
                gl.active_texture(glow::TEXTURE6);
                gl.bind_texture(glow::TEXTURE_2D, Some(feed.colour));
                gl.active_texture(glow::TEXTURE0);
            }
            self.program.start(gl, matrix, space, &lit);

            let mut drawn = Drawn::default();
            if let Some(chunks) = &pass.chunks {
                drawn = self.draw_chunks(matrix, chunks, &lit);
            } else {
                gl.uniform_4_f32(self.program.placement.as_ref(), 0.0, 0.0, 0.0, 1.0);
                gl.bind_vertex_array(Some(self.triangles.0));
                gl.draw_elements(glow::TRIANGLES, self.index_count, glow::UNSIGNED_INT, 0);
                drawn.triangles = self.index_count as usize / 3;
                if self.line_count > 0 {
                    gl.bind_vertex_array(Some(self.lines.0));
                    gl.draw_arrays(glow::LINES, 0, self.line_count);
                }
            }
            drawn.triangles += behind;
            if lit.effects.beams && lit.lamps.count > 0 {
                sight.log_depth = log_depth;
                self.beams
                    .draw(gl, &sight, ((self.ease - 0.7) * 8.).clamp(0., 1.));
            }
            if let Some((air, backdrop)) = air
                && let Some(rain) = &air.rain
            {
                sight.log_depth = log_depth;
                let roof = lit.roof.as_ref().map(|r| (r, lit.rings.len() as i32));
                backdrop.rain(gl, (air, rain), &sight, roof);
            }
            gl.bind_vertex_array(None);
            gl.disable(glow::SCISSOR_TEST);
            drawn
        }
    }

    /// Draws what throws shadows as the lights see it, and gives the light of a picture.
    unsafe fn shade(
        &self,
        matrix: Mat4,
        chunks: Option<&Chunks>,
        target: Option<glow::Framebuffer>,
        wind: [f32; 4],
    ) -> Lit {
        let gl = &self.gl;
        let shadows = self.shadows.as_ref().zip(chunks);
        let Some((shadows, chunks)) = shadows else {
            return Lit::new(&self.sky, |_| None);
        };
        let base = chunk_base(chunks.eye);
        let things = (self.things_around - base).as_vec3();
        let loose = (self.triangles_around - base).as_vec3();
        let balls = self.things.balls().map(|(at, r)| (at + things, r));
        let bent = (self.figures_around - base).as_vec3();
        let balls = balls.chain(self.figures.balls().map(|(at, r)| (at + bent, r)));
        let shows_still = self.shows_still && self.things.still().next().is_some();
        let still_around = (self.still_around - base).as_vec3();
        let still = self.things.still().filter(|_| shows_still);
        let ends = still.flat_map(|s| s.ends(matrix.row(3).truncate()));
        let balls = balls.chain(ends.map(|(at, r)| (at + still_around, r)));
        let (at, reach) = self.loose_ball;
        let triangles = (self.loose_count > 0).then_some((at + loose, reach));
        let growing =
            (self.effects.wind || self.effects.leaves) && chunks.plants && !chunks.keys.is_empty();
        let near = growing.then_some(((chunks.eye - base).as_vec3(), 16.));
        let depths = light::depths(matrix, balls.chain(triangles).chain(near));
        let mut lit = Lit::new(&self.sky, |to| light::rings(matrix, depths?, to));
        let rain = self.sky.air.as_ref().and_then(|a| a.rain);
        let eye = (chunks.eye - base).as_vec3();
        lit.wind = wind;
        lit.viewer = eye;
        lit.roof = rain.map(|r| light::roof(eye, r.speed));
        if lit.rings.is_empty() && lit.roof.is_none() {
            return lit;
        }
        // SAFETY: counts match the uploaded buffers.
        unsafe {
            shadows.draw(gl, lit.rings.iter().chain(&lit.roof), target, |ring| {
                let matrix = ring.matrix;
                // Only the nearest ring resolves individual blades and leaves.
                if growing
                    && lit
                        .rings
                        .iter()
                        .step_by(RINGS)
                        .any(|r| std::ptr::eq(r, ring))
                {
                    self.cast_plants(chunks, matrix, &lit);
                }
                self.things.draw_casts(gl, ring, things, &lit);
                self.figures.draw(gl, matrix, None, bent, &lit);
                if shows_still {
                    self.things.draw_still(gl, matrix, None, still_around, &lit);
                }
                if self.loose_count > 0 {
                    self.casts.start(gl, matrix, None, &lit);
                    let [x, y, z] = loose.to_array();
                    gl.uniform_4_f32(self.casts.placement.as_ref(), x, y, z, 1.0);
                    gl.bind_vertex_array(Some(self.triangles_loose.0));
                    gl.draw_arrays(glow::TRIANGLES, 0, self.loose_count);
                }
            });
        }
        lit
    }

    unsafe fn cast_plants(&self, chunks: &Chunks, matrix: Mat4, lit: &Lit) {
        let gl = &self.gl;
        let base = chunk_base(chunks.eye);
        let mut near = Vec::new();
        let program = &self.leaf_casts;
        unsafe {
            program.start(gl, matrix, None, lit);
            gl.uniform_1_f32(program.smoothness.as_ref(), chunks.smooth);
            gl.disable(glow::CULL_FACE);
            for key @ (lod, coord) in chunks.keys {
                let side = lod_size(chunks.size, *lod);
                if side > 32. {
                    continue;
                }
                let origin = DVec3::from_array(coord.map(|c| c as f64 * side)) - base;
                let origin = origin.as_vec3();
                if lit
                    .viewer
                    .clamp(origin, origin + side as f32)
                    .distance_squared(lit.viewer)
                    > 15. * 15.
                {
                    continue;
                }
                let Some(chunk) = self.chunks.get(key) else {
                    continue;
                };
                if chunk.leaves > 0
                    && let Some((array, _, _)) = chunk.patches
                {
                    gl.bind_vertex_array(Some(array));
                    gl.uniform_4_f32_slice(
                        program.placement.as_ref(),
                        &origin.extend(side as f32).to_array(),
                    );
                    gl.draw_arrays_instanced(glow::TRIANGLES, 0, 6, chunk.leaves);
                }
                if !chunk.plants.is_empty() {
                    near.push((chunk, origin));
                }
            }
            self.plants.draw(gl, matrix, None, &near, lit);
            gl.enable(glow::CULL_FACE);
        }
    }

    unsafe fn draw_chunks(&self, matrix: Mat4, chunks: &Chunks, lit: &Lit) -> Drawn {
        let gl = &self.gl;
        // Things throw shadows on the land. Looking them up costs, so only when there are some.
        let patches = if lit.rings.is_empty() {
            &self.patches
        } else {
            &self.patches_shaded
        };
        let planes = side_planes(matrix);
        let base = chunk_base(chunks.eye);
        let mut drawn = Drawn::default();
        let (mut visible, mut placed) = (Vec::new(), Vec::new());
        for (key, borders) in chunks.keys.iter().zip(chunks.borders) {
            let Some(buffers) = self.chunks.get(key) else {
                continue;
            };
            let (lod, coord) = *key;
            let size = lod_size(chunks.size, lod);
            // f32 is too coarse for this world, so relative to a point near the
            // eye. A round one, so that neighbours place shared corners alike.
            let origin = DVec3::from_array(coord.map(|c| c as f64 * size)) - base;
            let (origin, size) = (origin.as_vec3(), size as f32);
            let outside = |plane: &Vec4| {
                let normal = plane.truncate();
                let reach = buffers.largest * self.plants.tallest();
                let far =
                    origin - reach + (size + 2.0 * reach) * Vec3::from(normal.cmpgt(Vec3::ZERO));
                normal.dot(far) + plane.w < 0.0
            };
            if planes.iter().any(outside) {
                continue;
            }
            visible.push((buffers, origin));
            placed.push((buffers, origin.extend(size), lod, *borders));
        }
        // The nearest first, as what they hide then costs little.
        let eye = (chunks.eye - base).as_vec3();
        placed.sort_by_cached_key(|(_, at, ..)| {
            let middle = at.truncate() + at.w / 2.0;
            (middle.distance(eye) * 16.0) as u32
        });
        drawn.chunks = placed.len();
        let place = |program: &Program, placement: Vec4, lod: u8| unsafe {
            let [x, y, z, size] = placement.to_array();
            gl.uniform_4_f32(program.placement.as_ref(), x, y, z, size);
            if chunks.tint_lod {
                let [r, g, b] = lod_color(lod).map(|c| c as f32 / 255.0);
                gl.uniform_4_f32(program.tint.as_ref(), r, g, b, 0.6);
            }
        };
        // SAFETY: counts match the uploaded buffers.
        unsafe {
            patches.start(gl, matrix, Some((chunks.size, chunks.haze)), lit);
            patches.cap(gl, lit);
            let shown = |on: bool| if on { 1.0 } else { 0.0 };
            gl.uniform_1_f32(patches.edges.as_ref(), shown(chunks.edges));
            gl.uniform_1_f32(patches.smoothness.as_ref(), chunks.smooth);
            let shift = |by: [i32; 3]| {
                gl.uniform_3_i32(patches.shift.as_ref(), by[0], by[1], by[2]);
            };
            shift([0; 3]);
            for (buffers, placement, lod, _) in &placed {
                if let Some((array, _, counts)) = buffers.patches {
                    place(patches, *placement, *lod);
                    gl.bind_vertex_array(Some(array));
                    gl.draw_arrays_instanced(glow::TRIANGLES, 0, 6, counts[0]);
                    drawn.triangles += 2 * counts[0] as usize;
                }
            }
            // Aprons lie on or near the surface of the neighbour, which goes first.
            // Only the patch pointer advances. Ignore the other attributes for this pass.
            gl.uniform_1_i32(patches.apron.as_ref(), 1);
            gl.enable(glow::POLYGON_OFFSET_FILL);
            gl.polygon_offset(2.0, 8.0);
            for (buffers, placement, lod, borders) in &placed {
                let Some((array, buffer, counts)) = buffers.patches else {
                    continue;
                };
                if !chunks.walls || *borders == 0 {
                    continue;
                }
                place(patches, *placement, *lod);
                gl.bind_vertex_array(Some(array));
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
                let mut first = counts[0];
                for side in 0..7 {
                    let count = counts[side + 1];
                    // Lids close the top, but are in the chunk.
                    let (top, by) = match side {
                        6 => (3, [0; 3]),
                        _ => (side, patch::shift(side)),
                    };
                    if borders >> top & 1 == 1 && count > 0 {
                        shift(by);
                        patches_from(gl, first);
                        gl.draw_arrays_instanced(glow::TRIANGLES, 0, 6, count);
                        drawn.triangles += 2 * count as usize;
                    }
                    first += count;
                }
                patches_from(gl, 0);
            }
            gl.uniform_1_i32(patches.apron.as_ref(), 0);
            gl.disable(glow::POLYGON_OFFSET_FILL);
            gl.enable(glow::CULL_FACE);
        }
        if chunks.plants {
            let plants = unsafe {
                self.plants
                    .draw(gl, matrix, Some((chunks.size, chunks.haze)), &visible, lit)
            };
            drawn.triangles += plants.triangles;
            drawn.plants = plants.plants;
        }
        if !self.things.is_empty() {
            let around = (self.things_around - base).as_vec3();
            // SAFETY: the context is current.
            let space = (chunks.size, chunks.haze);
            drawn.triangles += unsafe { self.things.draw(gl, matrix, space, around, lit) };
        }
        if !self.figures.is_empty() {
            let around = (self.figures_around - base).as_vec3();
            let space = Some((chunks.size, chunks.haze));
            // SAFETY: the context is current.
            drawn.triangles += unsafe { self.figures.draw(gl, matrix, space, around, lit) };
        }
        if self.shows_still {
            let around = (self.still_around - base).as_vec3();
            let space = Some((chunks.size, chunks.haze));
            // SAFETY: the context is current.
            drawn.triangles += unsafe { self.things.draw_still(gl, matrix, space, around, lit) };
        }
        if self.loose_count > 0 {
            let [x, y, z] = (self.triangles_around - base).as_vec3().to_array();
            // SAFETY: the count matches the uploaded buffer.
            unsafe {
                self.program
                    .start(gl, matrix, Some((chunks.size, chunks.haze)), lit);
                gl.uniform_4_f32(self.program.placement.as_ref(), x, y, z, 1.0);
                gl.enable(glow::CULL_FACE);
                gl.bind_vertex_array(Some(self.triangles_loose.0));
                gl.draw_arrays(glow::TRIANGLES, 0, self.loose_count);
            }
            drawn.triangles += self.loose_count as usize / 3;
        }
        // A virtual copy goes straight into the depth buffer. The real models
        // occlude it. Light and shadows stay in world space, only the eye moves.
        if let Some(mirror) = self.mirror.and_then(|m| m.matrix(base)) {
            let lit = &Lit {
                viewer: mirror.transform_point3(lit.viewer),
                ..lit.clone()
            };
            let reflected = matrix * mirror;
            let space = (chunks.size, chunks.haze);
            // SAFETY: reflection reverses winding. Restore it for the glass.
            unsafe {
                gl.front_face(glow::CW);
                if !self.things.is_empty() {
                    let around = (self.things_around - base).as_vec3();
                    drawn.triangles += self.things.draw(gl, reflected, space, around, lit);
                }
                if self.shows_still {
                    let around = (self.still_around - base).as_vec3();
                    drawn.triangles +=
                        self.things
                            .draw_still(gl, reflected, Some(space), around, lit);
                }
                gl.front_face(glow::CCW);
            }
        }
        let watery = placed
            .iter()
            .filter(|(b, ..)| b.patches.is_some_and(|(_, _, counts)| counts[9] > 0));
        let waters: Vec<_> = watery.copied().collect();
        placed.retain(|(buffers, ..)| buffers.patches.is_some_and(|(_, _, counts)| counts[8] > 0));
        if !placed.is_empty() {
            drawn.triangles += unsafe { self.draw_seas(matrix, chunks, lit, placed) };
        }
        if !waters.is_empty() {
            self.seas_seen.set(true);
            drawn.triangles += unsafe { self.draw_water(matrix, chunks, lit, &waters) };
        }
        let things = (self.things_around - base).as_vec3();
        let still = (self.still_around - base).as_vec3();
        let around = (things, self.shows_still.then_some(still));
        let space = (chunks.size, chunks.haze);
        // SAFETY: the context is current.
        drawn.triangles += unsafe { self.things.draw_clear(gl, matrix, space, around, lit) };
        drawn
    }

    /// The surface of the water in these chunks, over all that is in it. Gives the number of
    /// triangles.
    unsafe fn draw_water(
        &self,
        matrix: Mat4,
        chunks: &Chunks,
        lit: &Lit,
        waters: &[(&ChunkBuffers, Vec4, u8, u8)],
    ) -> usize {
        let (gl, seas) = (&self.gl, &self.seas);
        let mut triangles = 0;
        // SAFETY: counts match the uploaded buffers.
        unsafe {
            seas.start(gl, matrix, Some((chunks.size, chunks.haze)), lit);
            gl.uniform_1_f32(seas.smoothness.as_ref(), chunks.smooth);
            gl.uniform_3_i32(seas.shift.as_ref(), 0, 0, 0);
            // One sees it from below, too.
            gl.disable(glow::CULL_FACE);
            gl.enable(glow::BLEND);
            // What is under it gets darker first, and then comes what the water shines back. Its
            // alpha is that of the water, as for all that isn't seen through.
            for (adds, from, to, alpha) in [
                (0, glow::ZERO, glow::SRC_COLOR, [glow::ZERO, glow::ONE]),
                (1, glow::ONE, glow::ONE, [glow::ONE, glow::ZERO]),
            ] {
                gl.uniform_1_i32(seas.adds.as_ref(), adds);
                gl.blend_func_separate(from, to, alpha[0], alpha[1]);
                gl.depth_mask(adds == 1);
                for (buffers, placement, lod, _) in waters {
                    let Some((array, buffer, counts)) = buffers.patches else {
                        continue;
                    };
                    let [x, y, z, size] = placement.to_array();
                    gl.uniform_4_f32(seas.placement.as_ref(), x, y, z, size);
                    if chunks.tint_lod {
                        let [r, g, b] = lod_color(*lod).map(|c| c as f32 / 255.0);
                        gl.uniform_4_f32(seas.tint.as_ref(), r, g, b, 0.6);
                    }
                    gl.bind_vertex_array(Some(array));
                    gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
                    patches_from(gl, counts[..9].iter().sum());
                    gl.draw_arrays_instanced(glow::TRIANGLES, 0, 6, counts[9]);
                    patches_from(gl, 0);
                    triangles += 2 * counts[9] as usize;
                }
            }
            gl.disable(glow::BLEND);
            gl.enable(glow::CULL_FACE);
        }
        triangles
    }

    /// The see-through patches of these chunks. Gives the number of triangles.
    unsafe fn draw_seas(
        &self,
        matrix: Mat4,
        chunks: &Chunks,
        lit: &Lit,
        mut placed: Vec<(&ChunkBuffers, Vec4, u8, u8)>,
    ) -> usize {
        let gl = &self.gl;
        let patches = if lit.rings.is_empty() {
            &self.patches
        } else {
            &self.patches_shaded
        };
        let place = |placement: Vec4, lod: u8| unsafe {
            let [x, y, z, size] = placement.to_array();
            gl.uniform_4_f32(patches.placement.as_ref(), x, y, z, size);
            if chunks.tint_lod {
                let [r, g, b] = lod_color(lod).map(|c| c as f32 / 255.0);
                gl.uniform_4_f32(patches.tint.as_ref(), r, g, b, 0.6);
            }
        };
        let mut triangles = 0;
        let base = chunk_base(chunks.eye);
        // See-through patches go over all else, the farthest first.
        let eye = (chunks.eye - base).as_vec3();
        let far = |placement: &Vec4| {
            let middle = placement.truncate() + 0.5 * placement.w;
            middle.distance_squared(eye)
        };
        placed.sort_by(|a, b| far(&b.1).total_cmp(&far(&a.1)));
        // SAFETY: counts match the uploaded buffers.
        unsafe {
            patches.start(gl, matrix, Some((chunks.size, chunks.haze)), lit);
            gl.uniform_1_i32(patches.clear.as_ref(), 1);
            gl.uniform_3_i32(patches.shift.as_ref(), 0, 0, 0);
            gl.enable(glow::BLEND);
            // What is behind keeps its alpha, or the page would show through.
            gl.blend_func_separate(
                glow::SRC_ALPHA,
                glow::ONE_MINUS_SRC_ALPHA,
                glow::ONE,
                // Keep the window's mark. Clear glass is 13/63 and lit glass 27/63.
                if lit.effects.bloom {
                    glow::ZERO
                } else {
                    glow::ONE_MINUS_SRC_ALPHA
                },
            );
            gl.depth_mask(false);
            for (buffers, placement, lod, _) in &placed {
                if let Some((array, buffer, counts)) = buffers.patches {
                    place(*placement, *lod);
                    gl.bind_vertex_array(Some(array));
                    gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
                    patches_from(gl, counts[..8].iter().sum());
                    gl.draw_arrays_instanced(glow::TRIANGLES, 0, 6, counts[8]);
                    patches_from(gl, 0);
                    triangles += 2 * counts[8] as usize;
                }
            }
            gl.depth_mask(true);
            gl.disable(glow::BLEND);
            gl.uniform_1_i32(patches.clear.as_ref(), 0);
        }
        triangles
    }

    /// Draw another scene directly into a texture for all instances marked
    /// with [`crate::models::Bend::display`]. No CPU readback or window swap.
    pub fn update_display(
        &mut self,
        source: &Self,
        pass: &Pass,
        size: (i32, i32),
    ) -> Result<(), String> {
        if !std::rc::Rc::ptr_eq(&self.gl, &source.gl) {
            return Err("display source must share the renderer context".into());
        }
        if self.feed.as_ref().is_none_or(|f| f.size != size) {
            let new = self.new_offscreen(size)?;
            if let Some(old) = self.feed.replace(new) {
                self.free_target(old);
            }
        }
        let target = Some(self.feed.as_ref().unwrap().framebuffer);
        let part = [0, 0, size.0, size.1];
        // SAFETY: the target belongs to the current context. Never sample
        // the attachment while it is being written.
        unsafe {
            self.gl.active_texture(glow::TEXTURE6);
            self.gl.bind_texture(glow::TEXTURE_2D, None);
            self.gl.active_texture(glow::TEXTURE0);
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, target);
            source.draw_to(target, pass, part, part, Some(1.));
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
        Ok(())
    }

    /// Make the offscreen target for `draw_offscreen`.
    pub fn prepare_offscreen(&mut self, size: (i32, i32)) -> Result<(), String> {
        if self.offscreen.as_ref().is_none_or(|o| o.size != size) {
            self.free_offscreen();
            self.offscreen = Some(self.new_offscreen(size)?);
        }
        Ok(())
    }

    /// Draw to the prepared target and read back RGBA rows, bottom first.
    /// Alpha is 0 where nothing was drawn.
    pub fn draw_offscreen(&self, pass: &Pass, read: (i32, i32)) -> (Vec<u8>, Drawn) {
        let target = self
            .offscreen
            .as_ref()
            .expect("prepare_offscreen comes first");
        assert!(read.0 <= target.size.0 && read.1 <= target.size.1);
        let mut pixels = vec![0; (read.0 * read.1 * 4) as usize];
        // SAFETY: `pixels` holds exactly the area read.
        let drawn = unsafe {
            self.gl
                .bind_framebuffer(glow::FRAMEBUFFER, Some(target.framebuffer));
            let part = [0, 0, target.size.0, target.size.1];
            let drawn = self.draw_to(Some(target.framebuffer), pass, part, part, Some(0.0));
            self.gl.read_pixels(
                0,
                0,
                read.0,
                read.1,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut pixels)),
            );
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            drawn
        };
        (pixels, drawn)
    }

    fn new_offscreen(&self, size: (i32, i32)) -> Result<Offscreen, String> {
        let gl = &self.gl;
        // SAFETY: plain object creation.
        unsafe {
            let framebuffer = gl.create_framebuffer()?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
            let colour = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(colour));
            for (name, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, name, value as i32);
            }
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                size.0,
                size.1,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(colour),
                0,
            );
            let depth = gl.create_renderbuffer()?;
            gl.bind_renderbuffer(glow::RENDERBUFFER, Some(depth));
            gl.renderbuffer_storage(glow::RENDERBUFFER, glow::DEPTH_COMPONENT24, size.0, size.1);
            gl.framebuffer_renderbuffer(
                glow::FRAMEBUFFER,
                glow::DEPTH_ATTACHMENT,
                glow::RENDERBUFFER,
                Some(depth),
            );
            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            let target = Offscreen {
                size,
                framebuffer,
                colour,
                depth,
            };
            if status != glow::FRAMEBUFFER_COMPLETE {
                self.free_target(target);
                return Err(format!("incomplete framebuffer: {status:#x}"));
            }
            Ok(target)
        }
    }

    fn free_target(&self, old: Offscreen) {
        // SAFETY: the objects are ours and no longer used.
        unsafe {
            self.gl.delete_framebuffer(old.framebuffer);
            self.gl.delete_texture(old.colour);
            self.gl.delete_renderbuffer(old.depth);
        }
    }

    fn free_offscreen(&mut self) {
        if let Some(old) = self.offscreen.take() {
            self.free_target(old);
        }
    }
}

impl Sink for Renderer {
    fn insert(&mut self, key: Key, mesh: &Mesh) {
        let gl = &self.gl;
        // SAFETY: the slices outlive the calls, which copy them.
        let created = unsafe { ChunkBuffers::new(gl, mesh) };
        self.remove(key);
        // Creation fails only when the context is lost; nothing can be drawn then.
        if let Ok(buffers) = created {
            self.chunks.insert(key, buffers);
        }
    }

    fn remove(&mut self, key: Key) {
        if let Some(old) = self.chunks.remove(&key) {
            // SAFETY: the objects are ours and no longer used.
            unsafe {
                if let Some((array, buffer, _)) = old.patches {
                    self.gl.delete_vertex_array(array);
                    self.gl.delete_buffer(buffer);
                }
            }
        }
    }
}

fn header(gl: &glow::Context) -> &'static str {
    if gl.version().is_embedded {
        "#version 300 es\nprecision highp float;\nprecision highp int;\nprecision highp sampler2D;\nprecision highp sampler2DArrayShadow;\n"
    } else {
        "#version 330 core\n"
    }
}

/// Chunks are placed relative to this point, within half a kilometre of the eye.
fn chunk_base(eye: DVec3) -> DVec3 {
    (eye / 1024.0).round() * 1024.0
}

/// Left, right, bottom and top planes of the view, facing inward, and the near
/// plane, which also drops what is behind.
pub(crate) fn side_planes(matrix: Mat4) -> [Vec4; 5] {
    let [x, y, z, w] = [0, 1, 2, 3].map(|i| matrix.row(i));
    [w + x, w - x, w + y, w - y, w + z]
}

pub(crate) unsafe fn vertex_array(
    gl: &glow::Context,
) -> Result<(glow::VertexArray, glow::Buffer), String> {
    unsafe {
        let array = gl.create_vertex_array()?;
        let buffer = gl.create_buffer()?;
        gl.bind_vertex_array(Some(array));
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
        let stride = size_of::<Vertex>() as i32;
        gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, stride, 0);
        gl.vertex_attrib_pointer_f32(1, 4, glow::BYTE, true, stride, 12);
        gl.vertex_attrib_pointer_f32(2, 4, glow::UNSIGNED_BYTE, true, stride, 16);
        (0..3).for_each(|i| gl.enable_vertex_attrib_array(i));
        Ok((array, buffer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reflection_fixes_the_plane_and_reverses_depth_relative_to_the_chunk() {
        let base = DVec3::splat(1e9);
        let point = Vec3::new(0.25, 2.0, -0.5);
        let normal = Vec3::new(0.0, 3.0, -4.0);
        let mirror = Mirror {
            point: base + point.as_dvec3(),
            normal,
        };
        let m = mirror.matrix(base).unwrap();
        assert!(
            m.transform_point3(point + Vec3::X)
                .abs_diff_eq(point + Vec3::X, 1e-5)
        );
        assert!(
            m.transform_point3(point + normal)
                .abs_diff_eq(point - normal, 1e-5)
        );
        assert!(m.determinant() < 0.);
        assert!((m * m).abs_diff_eq(Mat4::IDENTITY, 1e-5));
        assert!(
            Mirror {
                normal: Vec3::ZERO,
                ..mirror
            }
            .matrix(base)
            .is_none()
        );
    }
}
