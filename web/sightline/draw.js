// Draws the rectangles of the live bricks. What a cell is made of comes from the bricks' own
// texture, so rectangles may go over different materials. Shadows are one look-up of a height.
const header = `#version 300 es
precision highp float;
precision highp int;
precision highp usampler2D;
uniform vec3 eye, forward, right, up;
uniform vec2 screen;
uniform ivec3 world;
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
layout(location=0) in uvec4 quad;
out vec3 at;
out vec3 place;
flat out vec3 normal, low, high;
flat out int level;
void main(){
  int side = int(quad.w & 7u), axis = side/2;
  level = int(quad.w >> 3 & 7u);
  float doubled = exp2(float(quad.w >> 12));
  vec2 extent = vec2(ivec2(quad.w >> 6 & 7u, quad.w >> 9 & 7u) + 1) * doubled;
  vec3 u = axis == 0 ? vec3(0,1,0) : vec3(1,0,0), v = axis == 2 ? vec3(0,1,0) : vec3(0,0,1);
  normal = vec3(0);
  normal[axis] = float(side & 1)*2. - 1.;
  low = vec3(quad.xyz) + max(normal, 0.);
  high = low + u*extent.x + v*extent.y;
  vec2 corner = vec2(gl_VertexID & 1, gl_VertexID >> 1);
  float size = exp2(float(level));
  at = low + u*extent.x*corner.x + v*extent.y*corner.y;
  // Large and small rectangles share edges but not corners, which leaves pinholes. So each is a
  // third of a pixel wider.
  float wide = max(0., dot(at*size - eye, forward)) * length(up) * .7 / screen.y / size;
  at += (u*(corner.x*2. - 1.) + v*(corner.y*2. - 1.)) * wide;
  place = at*size;
  vec3 d = place - eye;
  float w = dot(d, forward);
  gl_Position = vec4(dot(d,right)/dot(right,right), dot(d,up)/dot(up,up), w*1.0001 - .12, w);
  if (dot(d, normal) >= 0.) gl_Position = vec4(2., 2., 2., 1.);
}`;
const fragment = air + `
in vec3 at;
in vec3 place;
flat in vec3 normal, low, high;
flat in int level;
uniform usampler2D cells, bricks, open, sun;
uniform ivec4 levels[8];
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
float lit(ivec3 c){
  int x = c.x + (3*c.y >> 2), z = c.z - (c.y >> 1) + (world.y >> 1);
  ivec2 size = world.xz + ivec2(3*world.y >> 2, world.y >> 1);
  if (x < 0 || z < 0 || x >= size.x || z >= size.y) return 1.;
  return int(texelFetch(sun, ivec2(x, z), 0).r) <= c.y ? 1. : 0.;
}
float above(vec3 p){
  ivec2 c = clamp(ivec2(floor(p.xz)), ivec2(0), world.xz - 1);
  return clamp(1. - (float(texelFetch(open, c, 0).r) - p.y)/14., 0., 1.);
}
void main(){
  vec3 inside = clamp(at, low + .001*(1. - abs(normal)), high - .001*(1. - abs(normal)));
  ivec3 cell = ivec3(floor(inside - normal*.5));
  ivec3 brick = cell >> 3;
  ivec4 l = levels[level];
  int entry = l.w + brick.x + l.x*(brick.y + l.y*brick.z);
  int id = int(texelFetch(bricks, ivec2(entry & 1023, entry >> 10), 0).r);
  ivec3 c = cell & 7;
  int material = int(texelFetch(cells, ivec2((id & 7)*512 + c.x + 8*(c.y + 8*c.z), id >> 3), 0).r) & 15;
  // Behind something solid, where nothing is seen once that is found as well.
  if (material == 0) discard;

  vec3 d = place - eye, r = normalize(d);
  float size = exp2(float(level));
  vec3 p = inside*size + normal*.5;
  vec3 a = normal.yzx*.3, b = normal.zxy*.3;
  float shine = max(0., dot(normal, normalize(vec3(-.75,1.,.5))));
  if (shine > 0.) shine *= .25*(lit(ivec3(floor(p+a+b))) + lit(ivec3(floor(p+a-b))) + lit(ivec3(floor(p-a+b))) + lit(ivec3(floor(p-a-b))));
  float sky = .2*(above(p) + above(p + vec3(3,0,1)) + above(p + vec3(-1,0,3)) + above(p + vec3(-3,0,-1)) + above(p + vec3(1,0,-3)));
  vec3 light = mix(vec3(.15,.19,.27), vec3(.52,.61,.73), sky)*(.80 + .20*normal.y + .07*normal.z) + vec3(1.03,.87,.61)*shine;
  float grain = hash(vec3(cell));
  vec3 base = palette[material]*(.92 + grain*.15);
  vec3 c3 = base*light;
  if (material == 7) c3 += air(reflect(r, normal))*(.10 + .55*pow(1. - abs(r.y), 4.))*(.25 + .75*sky);
  if (material == 13) c3 = vec3(1.,.47,.05) + vec3(0,.32,.14)*grain;
  float far = length(d)/(float(world.x)*.95);
  c3 = mix(c3, air(vec3(r.x, max(r.y, 0.), r.z)), 1. - exp(-far*far*1.1));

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
  const names = ["eye", "forward", "right", "up", "screen", "world", "mode", "levels", "cells", "bricks", "open", "sun", "tint"];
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
     void main(){ vec3 d = p - eye; float w = dot(d, forward);
       gl_Position = vec4(dot(d,right)/dot(right,right), dot(d,up)/dot(up,up), w*1.0001 - .12, w); }`,
    "uniform vec3 tint; out vec4 color; void main(){ color = vec4(tint, 1.); }");
  const points = program(
    `layout(location=0) in vec3 p; flat out float found;
     void main(){ found = p.z; gl_PointSize = p.z > 0. ? 5. : 2.; gl_Position = vec4(p.xy, 0., 1.); }`,
    `flat in float found; out vec4 color;
     void main(){ color = found > 0. ? vec4(1.,.42,.2,1.) : vec4(1.,1.,1.,.55); }`);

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
  const quads = array(4, gl.UNSIGNED_SHORT, true), loose = array(3, gl.FLOAT, false);
  let room = 0, textures = [], levels, size;

  const bytes = (at, count) => new Uint8Array(memory.buffer, at, count);
  const shorts = (at, count) => new Uint16Array(memory.buffer, at, count);
  function texture(unit, format, width, height) {
    const t = gl.createTexture();
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.bindTexture(gl.TEXTURE_2D, t);
    gl.texStorage2D(gl.TEXTURE_2D, 1, format, width, height);
    for (const f of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) gl.texParameteri(gl.TEXTURE_2D, f, gl.NEAREST);
    textures.push(t);
  }
  function rows(unit, width, first, count, type, data) {
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, first, width, count, gl.RED_INTEGER, type, data);
  }
  const sunSize = () => [size[0] + (3 * size[1] >> 2), size[2] + (size[1] >> 1)];
  function light(view) {
    rows(2, size[0], 0, size[2], gl.UNSIGNED_SHORT, shorts(view.sky_at(), size[0] * size[2]));
    const [w, h] = sunSize();
    rows(3, w, 0, h, gl.UNSIGNED_SHORT, shorts(view.sun_at(), w * h));
  }
  /** Sends what has changed, and says how many bytes that was. */
  function send(view) {
    let sent = 0;
    const each = (list, f) => { for (let i = 0; i < list.length; i += 2) f(list[i], list[i + 1]); };
    const count = view.quads();
    gl.bindBuffer(gl.ARRAY_BUFFER, quads.buffer);
    const pages = view.quads_changed();
    if (count > room) {
      room = Math.max(1 << 16, count * 2);
      gl.bufferData(gl.ARRAY_BUFFER, room * 8, gl.DYNAMIC_DRAW);
      gl.bufferSubData(gl.ARRAY_BUFFER, 0, bytes(view.quads_at(), count * 8));
      sent += count * 8;
    } else each(pages, (first, n) => {
      const from = first * 1024, to = Math.min((first + n) * 1024, count * 8);
      if (to <= from) return;
      gl.bufferSubData(gl.ARRAY_BUFFER, from, bytes(view.quads_at() + from, to - from));
      sent += to - from;
    });
    each(view.cells_changed(), (first, n) => {
      rows(0, 4096, first, n, gl.UNSIGNED_BYTE, bytes(view.cells_at() + first * 4096, n * 4096));
      sent += n * 4096;
    });
    each(view.index_changed(), (first, n) => {
      rows(1, 1024, first, n, gl.UNSIGNED_SHORT, shorts(view.index_at() + first * 2048, n * 1024));
      sent += n * 2048;
    });
    return sent;
  }
  function use({ p, at }, camera, mode) {
    gl.useProgram(p);
    ["eye", "forward", "right", "up"].forEach((n, i) => gl.uniform3fv(at[n], camera, i * 3, 3));
    gl.uniform2f(at.screen, canvas.width, canvas.height);
    gl.uniform3iv(at.world, size);
    gl.uniform1i(at.mode, mode);
    ["cells", "bricks", "open", "sun"].forEach((n, i) => gl.uniform1i(at[n], i));
    gl.uniform4iv(at.levels, levels);
  }
  function put(data) {
    gl.bindVertexArray(loose.vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, loose.buffer);
    gl.bufferData(gl.ARRAY_BUFFER, data, gl.STREAM_DRAW);
  }

  return {
    light,
    send,
    open(view) {
      textures.forEach((t) => gl.deleteTexture(t));
      textures = [];
      gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
      size = [view.width(), view.height(), view.width()];
      levels = new Int32Array(32);
      levels.set(view.levels());
      texture(0, gl.R8UI, 4096, 4096);
      texture(1, gl.R16UI, 1024, view.index_rows());
      texture(2, gl.R16UI, size[0], size[2]);
      texture(3, gl.R16UI, ...sunSize());
      light(view);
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
        const at = (x, y, far) => [0, 1, 2].map((i) => from[i] + far * (from[3 + i] + x * from[6 + i] + y * from[9 + i]));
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
