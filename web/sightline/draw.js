// Draws the rectangles of the live bricks. What a cell is made of, and its light, come from the
// bricks' own texture, so rectangles may go over different materials.
const header = `#version 300 es
precision highp float;
precision highp int;
precision highp usampler2D;
precision highp isampler2D;
uniform vec3 eye, forward, right, up;
uniform vec2 screen;
uniform ivec3 base;
uniform float radius;
uniform int mode;
`;
const skyVertex = `
out vec3 ray;
void main(){
  vec2 p = vec2(gl_VertexID == 1 ? 3. : -1., gl_VertexID == 2 ? 3. : -1.);
  ray = forward + right*p.x + up*p.y;
  gl_Position = vec4(p, 1., 1.);
}`;
const air = `
vec3 air(vec3 r){ return mix(vec3(.97,.91,.80), vec3(.36,.68,.90), smoothstep(-.06,.5,r.y)); }
`;
const skyFragment = air + `
in vec3 ray;
out vec4 color;
void main(){ color = vec4(mode == 0 ? air(normalize(ray)) : vec3(.07,.10,.11), 1.); }`;
const vertex = `
layout(location=0) in uint quad;
uniform isampler2D places;
out vec3 at;
out vec3 place;
flat out vec3 normal, low, high;
flat out ivec3 corner3;
flat out int level, id;
void main(){
  id = int(quad & 0x3fffu);
  int side = int(quad >> 14 & 7u), axis = side/2;
  ivec4 brick = texelFetch(places, ivec2(id & 127, id >> 7), 0);
  level = brick.w;
  corner3 = brick.xyz;
  vec2 extent = vec2(ivec2(quad >> 26 & 7u, quad >> 29 & 7u) + 1);
  vec3 u = axis == 0 ? vec3(0,1,0) : vec3(1,0,0), v = axis == 2 ? vec3(0,1,0) : vec3(0,0,1);
  normal = vec3(0);
  normal[axis] = float(side & 1)*2. - 1.;
  // In cells of its level, from the corner of its brick.
  low = abs(normal)*float(quad >> 17 & 7u) + u*float(quad >> 20 & 7u) + v*float(quad >> 23 & 7u) + max(normal, 0.);
  high = low + u*extent.x + v*extent.y;
  vec2 corner = vec2(gl_VertexID & 1, gl_VertexID >> 1);
  float size = exp2(float(level));
  at = low + u*extent.x*corner.x + v*extent.y*corner.y;
  // Large and small rectangles share edges but not corners, which leaves pinholes. So each is a
  // third of a pixel wider.
  // Whole numbers first, so it is exact anywhere in the world.
  vec3 from = vec3((brick.xyz << level) - base) - eye;
  float wide = max(0., dot(at*size + from, forward)) * length(up) * .7 / screen.y / size;
  at += (u*(corner.x*2. - 1.) + v*(corner.y*2. - 1.)) * wide;
  vec3 d = at*size + from;
  place = d;
  float w = dot(d, forward);
  gl_Position = vec4(dot(d,right)/dot(right,right), dot(d,up)/dot(up,up), w*1.0001 - .12, w);
  if (dot(d, normal) >= 0.) gl_Position = vec4(2., 2., 2., 1.);
}`;
const fragment = air + `
in vec3 at;
in vec3 place;
flat in vec3 normal, low, high;
flat in ivec3 corner3;
flat in int level, id;
uniform usampler2D cells;
out vec4 color;
const vec3 palette[16] = vec3[16](
  vec3(1,0,1), vec3(.54,.51,.51), vec3(.64,.586,.536), vec3(.42,.404,.431),
  vec3(.50,.70,.27), vec3(.69,.77,.31), vec3(.92,.80,.56), vec3(.10,.62,.70),
  vec3(.435,.26,.154), vec3(.11,.41,.24), vec3(.22,.53,.26), vec3(.93,.52,.14),
  vec3(.95,.97,1.), vec3(1.,.61,.12), vec3(.50,.335,.20), vec3(.97,.76,.18));
float hash(vec3 p){
  p = fract(p*.1031);
  p += dot(p, p.yzx + 33.33);
  return fract((p.x + p.y)*p.z);
}
void main(){
  vec3 inside = clamp(at, low + .001*(1. - abs(normal)), high - .001*(1. - abs(normal)));
  ivec3 c = ivec3(floor(inside - normal*.5));
  uvec2 cell = texelFetch(cells, ivec2((id & 7)*512 + c.x + 8*(c.y + 8*c.z), id >> 3), 0).rg;
  int material = int(cell.r);
  // Behind something solid, where nothing is seen once that is found as well.
  if (material == 0) discard;

  vec3 d = place, r = normalize(d);
  int bit = normal.x < 0. ? 1 : normal.y > 0. ? 2 : normal.z > 0. ? 4 : 0;
  float shine = (int(cell.g) & bit) == 0 ? 0. : dot(normal, normalize(vec3(-.75,1.,.5)));
  float sky = float(cell.g >> 3)/31.;
  vec3 light = mix(vec3(.15,.19,.27), vec3(.52,.61,.73), sky)*(.80 + .20*normal.y + .07*normal.z) + vec3(1.03,.87,.61)*shine;
  float grain = hash(vec3((corner3 + c) & 1023));
  vec3 base = palette[material]*(.92 + grain*.15);
  vec3 c3 = base*light;
  if (material == 7) c3 += air(reflect(r, normal))*(.10 + .55*pow(1. - abs(r.y), 4.))*(.25 + .75*sky);
  if (material == 13) c3 = vec3(1.,.47,.05) + vec3(0,.32,.14)*grain;
  float far = length(d)/radius;
  c3 = mix(c3, air(vec3(r.x, max(r.y, 0.), r.z)), 1. - exp(-far*far*far*far*4.));

  if (mode == 1) c3 = normal*.5 + .5;
  if (mode >= 2) {
    vec3 tint[8] = vec3[8](vec3(.37,.72,.62), vec3(.93,.76,.35), vec3(.90,.49,.34), vec3(.72,.42,.72), vec3(.42,.52,.88), vec3(.6), vec3(.8), vec3(1));
    vec3 e = min(at - low, high - at)/max(fwidth(at), vec3(1e-5)) + abs(normal)*99.;
    float wire = 1. - smoothstep(.3, 1.3, min(e.x, min(e.y, e.z)));
    float shade = .62 + .2*normal.y + .12*normal.x + .05*normal.z;
    c3 = mode == 2 ? mix(c3*.55, vec3(.62,1.,.83), wire*.8) : mix(tint[level]*shade, vec3(.05), wire*.35);
  }
  color = vec4(c3, 1.);
}`;

export function renderer(canvas, memory) {
  const gl = canvas.getContext("webgl2", { antialias: true, alpha: false });
  if (!gl) throw Error("This needs WebGL 2.");
  const names = ["eye", "forward", "right", "up", "screen", "base", "radius", "mode", "cells", "places", "tint"];
  function program(v, f) {
    const p = gl.createProgram();
    for (const [kind, text] of [[gl.VERTEX_SHADER, v], [gl.FRAGMENT_SHADER, f]]) {
      const s = gl.createShader(kind);
      gl.shaderSource(s, header + text);
      gl.compileShader(s);
      if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw Error(gl.getShaderInfoLog(s));
      gl.attachShader(p, s);
    }
    gl.linkProgram(p);
    if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw Error(gl.getProgramInfoLog(p));
    return { p, at: Object.fromEntries(names.map((n) => [n, gl.getUniformLocation(p, n)])) };
  }
  const sky = program(skyVertex, skyFragment), surface = program(vertex, fragment);
  const lines = program(
    `layout(location=0) in vec3 p;
     void main(){ vec3 d = p; float w = dot(d, forward);
       gl_Position = vec4(dot(d,right)/dot(right,right), dot(d,up)/dot(up,up), w*1.0001 - .12, w); }`,
    "uniform vec3 tint; out vec4 color; void main(){ color = vec4(tint, 1.); }");
  const points = program(
    `layout(location=0) in vec3 p; flat out float found;
     void main(){ found = p.z; gl_PointSize = mod(p.z, 2.) > 0. ? 6. : p.z > 1. ? 4. : 2.; gl_Position = vec4(p.xy, 0., 1.); }`,
    `flat in float found; out vec4 color;
     void main(){ color = mod(found, 2.) > 0. ? vec4(1.,.42,.2,1.) : found > 1. ? vec4(.2,.95,1.,.9) : vec4(1.,1.,1.,.55); }`);

  const array = (size, type, whole) => {
    const vao = gl.createVertexArray(), buffer = gl.createBuffer();
    gl.bindVertexArray(vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
    gl.enableVertexAttribArray(0);
    if (whole) {
      gl.vertexAttribIPointer(0, size, type, 0, 0);
      gl.vertexAttribDivisor(0, 1);
    } else gl.vertexAttribPointer(0, size, type, false, 0, 0);
    gl.bindVertexArray(null);
    return { vao, buffer };
  };
  const quads = array(1, gl.UNSIGNED_INT, true), loose = array(3, gl.FLOAT, false);
  let room = 0, textures = [], radius = 1;

  const bytes = (at, count) => new Uint8Array(memory.buffer, at, count);
  function texture(unit, format, width, height) {
    const t = gl.createTexture();
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.bindTexture(gl.TEXTURE_2D, t);
    gl.texStorage2D(gl.TEXTURE_2D, 1, format, width, height);
    for (const f of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) gl.texParameteri(gl.TEXTURE_2D, f, gl.NEAREST);
    textures.push(t);
  }
  function rows(unit, width, first, count, format, type, data) {
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, first, width, count, format, type, data);
  }
  /** Sends what has changed, and says how many bytes that was. */
  function send(view) {
    let sent = 0;
    const each = (list, f) => { for (let i = 0; i < list.length; i += 2) f(list[i], list[i + 1]); };
    const count = view.quads();
    gl.bindBuffer(gl.ARRAY_BUFFER, quads.buffer);
    const pages = view.quads_changed();
    if (count > room) {
      room = Math.max(1 << 17, count * 2);
      gl.bufferData(gl.ARRAY_BUFFER, room * 4, gl.DYNAMIC_DRAW);
      gl.bufferSubData(gl.ARRAY_BUFFER, 0, bytes(view.quads_at(), count * 4));
      sent += count * 4;
    } else each(pages, (first, n) => {
      const from = first * 1024, to = Math.min((first + n) * 1024, count * 4);
      if (to <= from) return;
      gl.bufferSubData(gl.ARRAY_BUFFER, from, bytes(view.quads_at() + from, to - from));
      sent += to - from;
    });
    each(view.cells_changed(), (first, n) => {
      rows(0, 4096, first, n, gl.RG_INTEGER, gl.UNSIGNED_BYTE, bytes(view.cells_at() + first * 8192, n * 8192));
      sent += n * 8192;
    });
    each(view.places_changed(), (first, n) => {
      rows(1, 128, first, n, gl.RGBA_INTEGER, gl.INT, new Int32Array(memory.buffer, view.places_at() + first * 2048, n * 512));
      sent += n * 2048;
    });
    return sent;
  }
  function use({ p, at }, camera, mode) {
    gl.useProgram(p);
    const base = [0, 1, 2].map((i) => i === 1 ? 0 : Math.floor(camera[i] / 64) * 64);
    gl.uniform3iv(at.base, base);
    gl.uniform3f(at.eye, ...base.map((b, i) => camera[i] - b));
    ["forward", "right", "up"].forEach((n, i) => gl.uniform3f(at[n], ...camera.slice(i * 3 + 3, i * 3 + 6)));
    gl.uniform2f(at.screen, canvas.width, canvas.height);
    gl.uniform1f(at.radius, radius);
    gl.uniform1i(at.mode, mode);
    gl.uniform1i(at.cells, 0);
    gl.uniform1i(at.places, 1);
  }
  function put(data) {
    gl.bindVertexArray(loose.vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, loose.buffer);
    gl.bufferData(gl.ARRAY_BUFFER, data, gl.STREAM_DRAW);
  }

  return {
    send,
    /** For a new view that one sees so far in. */
    open(far) {
      textures.forEach((t) => gl.deleteTexture(t));
      textures = [];
      gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
      radius = far;
      texture(0, gl.RG8UI, 4096, 2048);
      texture(1, gl.RGBA32I, 128, 128);
      room = 0;
    },
    /** `from` is the camera that rays come from, if the picture is not from there. */
    draw(view, camera, mode, from, samples) {
      gl.viewport(0, 0, canvas.width, canvas.height);
      gl.clear(gl.DEPTH_BUFFER_BIT);
      gl.disable(gl.DEPTH_TEST);
      use(sky, camera, from ? 2 : mode);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      gl.enable(gl.DEPTH_TEST);
      use(surface, camera, mode);
      gl.bindVertexArray(quads.vao);
      gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, view.quads());
      if (from) {
        const at = (x, y, far) => [0, 1, 2].map((i) => from[i] - camera[i] + far * (from[3 + i] + x * from[6 + i] + y * from[9 + i]));
        const ends = [[-1, -1], [1, -1], [1, 1], [-1, 1]].map(([x, y]) => at(x, y, 60));
        put(new Float32Array(ends.flatMap((e, i) => [...at(0, 0, 0), ...e, ...e, ...ends[(i + 1) % 4]])));
        use(lines, camera, mode);
        gl.uniform3f(lines.at.tint, 1, .45, .2);
        gl.drawArrays(gl.LINES, 0, 16);
      }
      if (samples) {
        gl.disable(gl.DEPTH_TEST);
        gl.enable(gl.BLEND);
        gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);
        put(samples);
        use(points, camera, mode);
        gl.drawArrays(gl.POINTS, 0, samples.length / 3);
        gl.disable(gl.BLEND);
      }
      gl.bindVertexArray(null);
    },
  };
}
