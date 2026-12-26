// Lohko in a browser worker, for Kota's world-app page (public/world-host.js in Kota),
// which starts it as a module Worker. It speaks the same messages as the Kota World
// Renderer, whose camera this is too, so a page can have either. `just build-kota` makes
// one script of this: the worker's policy lets it load no other.
//
// Host → worker: init {info, canvas}, where info.world is [world] of app.toml, reply {id, ok | failure}, resize
// {width, height} (device pixels), pointer / wheel / key / blur (camera
// input), mode {mode: 'orbit' | 'fly'}, sticks {moveX, moveY, moveZ, lookX,
// lookY} (what the host's touch controls hold, each -1..1), shutdown.
// Worker → host: files.requestAsset, log, status {text},
// ready, failed {message}, closed.

import init, { World } from './pkg/lohko_kota.js';

const post = m => self.postMessage(m);
const log = (level, message) => post({ t: 'log', level, message });
const status = text => post({ t: 'status', text });

let nextId = 1;
const waiting = new Map();
function request(t, path) {
  return new Promise((resolve, reject) => {
    const id = nextId++;
    waiting.set(id, { resolve, reject });
    post({ t, id, path });
  });
}

// ---- drawing ----

// What the renderer clears to.
const SKY = [178, 201, 224];

let gl = null;
let canvas = null;
let world = null;
let scene = null; // { min, max, size }, in metres
let loaded = null; // of the world, for the host's logs
const camera = { target: [0, 0, 0], distance: 50, yaw: 0.6, pitch: 0.45 };
let dirty = false;
let scheduled = false;
let closed = false;
let frames = 0;

const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const unit = a => { const l = Math.hypot(...a) || 1; return [a[0] / l, a[1] / l, a[2] / l]; };

// The camera's eye and its right / up / back axes.
function frame() {
  const cp = Math.cos(camera.pitch);
  const back = [Math.sin(camera.yaw) * cp, Math.sin(camera.pitch), Math.cos(camera.yaw) * cp];
  const right = unit(cross([0, 1, 0], back));
  const up = cross(back, right);
  const eye = camera.target.map((v, i) => v + back[i] * camera.distance);
  return { eye, right, up, back };
}

// Of positions relative to the eye.
function viewMatrix(aspect, { right, up, back }) {
  const near = Math.max(0.05, camera.distance * 0.02);
  const far = camera.distance + scene.size * 2 + 10;
  const f = 1 / Math.tan((50 * Math.PI) / 360);
  const a = (far + near) / (near - far);
  const b = (2 * far * near) / (near - far);
  // projection × view, column-major.
  const rows = [right, up, back].map(axis => [...axis, 0]);
  const m = new Float32Array(16);
  for (let c = 0; c < 4; c++) {
    // The 50° field of view is the window's shorter side, so a portrait
    // phone sees as much of the world's width as a landscape screen.
    m[c * 4] = (f / Math.max(aspect, 1)) * rows[0][c];
    m[c * 4 + 1] = f * Math.min(aspect, 1) * rows[1][c];
    m[c * 4 + 2] = a * rows[2][c] + (c === 3 ? b : 0);
    m[c * 4 + 3] = -rows[2][c];
  }
  return m;
}

function draw() {
  scheduled = false;
  if (closed || !scene || !dirty) return;
  dirty = false;
  step();
  const at = frame();
  const { width, height } = canvas;
  const more = world.draw(width, height, viewMatrix(width / Math.max(1, height), at), new Float64Array(at.eye));
  if (frames++ === 0) firstFrame();
  if (more || keys.size || moving) invalidate();
}

// The first frame, checked: how much of it is not sky (for the host's logs
// and browser tests), then the app is ready.
function firstFrame() {
  const w = canvas.width, h = canvas.height;
  const { started, ...rest } = loaded;
  const quads = world.quads();
  log('info', JSON.stringify({ world: { ...rest, quads, indices: quads * 6, ms: Math.round(performance.now() - started) } }));
  const px = new Uint8Array(4);
  let drawn = 0;
  const n = 16;
  for (let j = 0; j < n; j++) {
    for (let i = 0; i < n; i++) {
      gl.readPixels(Math.floor(((i + 0.5) * w) / n), Math.floor(((j + 0.5) * h) / n), 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, px);
      if (Math.abs(px[0] - SKY[0]) + Math.abs(px[1] - SKY[1]) + Math.abs(px[2] - SKY[2]) > 12) drawn++;
    }
  }
  log('info', JSON.stringify({ frame: { width: w, height: h, drawnSamples: drawn, samples: n * n } }));
  post({ t: 'ready' });
}

function invalidate() {
  dirty = true;
  if (scheduled || closed) return;
  scheduled = true;
  if (self.requestAnimationFrame) self.requestAnimationFrame(draw);
  else setTimeout(draw, 16);
}

// ---- camera input: orbit, pan, zoom, and keys to move ----
//
// Two modes. Orbit (the default) turns around a point of the world. Fly is
// the walk/fly camera of Holodeck's own page (public/input.js and the drone
// script): the eye moves, turned by yaw only, at one speed with an eased
// velocity; a held look turns at 2 rad/s. In fly mode the eye is the orbit
// camera drawn in to FLY_EYE from its target, so one camera serves both and
// switching either way leaves the picture where it is.

const pointers = new Map();
const keys = new Set();
let lastStep = 0;

const FLY_EYE = 0.01;
const FLY_RESPONSE = 7; // Holodeck's drone: how fast the velocity follows
const LOOK_RATE = 2; // rad/s at a full look deflection
let mode = 'orbit';
let orbitDistance = camera.distance;
const sticks = { moveX: 0, moveY: 0, moveZ: 0, lookX: 0, lookY: 0 };
let velocity = [0, 0, 0];
let moving = false;

const clampPitch = v => Math.min(Math.max(v, -1.5), 1.5);
const flySpeed = () => Math.min(Math.max(scene.size * 0.08, 1.5), 30);
// How far a pan or a pinch reaches: the orbit distance, or in fly mode a
// share of the world's size.
const reach = () => (mode === 'fly' ? scene.size * 0.25 : camera.distance);

// Where the camera is, for the host's logs and browser tests.
function report() {
  const { eye } = frame();
  const round = v => Math.round(v * 1000) / 1000;
  log('info', JSON.stringify({ view: { mode, eye: eye.map(round), yaw: round(camera.yaw), pitch: round(camera.pitch) } }));
}

function release() {
  for (const name of Object.keys(sticks)) sticks[name] = 0;
  keys.clear();
  pointers.clear();
}

function setMode(next) {
  if (!scene || (next !== 'orbit' && next !== 'fly') || next === mode) return;
  const { eye, back } = frame();
  if (next === 'fly') {
    orbitDistance = camera.distance;
    camera.distance = FLY_EYE;
  } else {
    camera.distance = Math.min(Math.max(orbitDistance, 0.5), scene.size * 4 + 10);
  }
  camera.target = eye.map((v, i) => v - back[i] * camera.distance);
  mode = next;
  release();
  velocity = [0, 0, 0];
  moving = false;
  report();
  invalidate();
}

function pan(dx, dy) {
  const { right, up } = frame();
  const k = (reach() * 1.1) / Math.max(1, Math.min(canvas.width, canvas.height));
  camera.target = camera.target.map((v, i) => v - right[i] * dx * k + up[i] * dy * k);
}

function zoom(factor) {
  if (mode === 'fly') {
    // No distance to change: the eye moves along its line of sight.
    const { back } = frame();
    const d = Math.log(factor) * scene.size * 0.25;
    camera.target = camera.target.map((v, i) => v + back[i] * d);
    return;
  }
  camera.distance = Math.min(Math.max(camera.distance * factor, 0.5), scene.size * 4 + 10);
}

function pointer(m) {
  if (!scene) return;
  if (m.kind === 'down') {
    pointers.set(m.id, { x: m.x, y: m.y, pan: m.button !== 0 || m.shift });
    return;
  }
  const p = pointers.get(m.id);
  if (!p) return;
  if (m.kind === 'up' || m.kind === 'cancel') {
    pointers.delete(m.id);
    return;
  }
  const dx = m.x - p.x, dy = m.y - p.y;
  if (pointers.size >= 2) {
    // Two fingers: the pinch zooms, their common movement pans.
    const other = [...pointers.entries()].find(([id]) => id !== m.id)[1];
    const before = Math.hypot(p.x - other.x, p.y - other.y);
    const after = Math.hypot(m.x - other.x, m.y - other.y);
    if (before > 1 && after > 1) zoom(before / after);
    pan(dx / 2, dy / 2);
  } else if (p.pan) {
    pan(dx, dy);
  } else if (mode === 'fly') {
    // One finger or the mouse looks around from where the eye is.
    camera.yaw -= dx * 0.004;
    camera.pitch = clampPitch(camera.pitch + dy * 0.004);
  } else {
    camera.yaw -= dx * 0.006;
    camera.pitch = clampPitch(camera.pitch + dy * 0.006);
  }
  p.x = m.x;
  p.y = m.y;
  invalidate();
}

// Fly mode, one frame: the host's sticks and the same keys as orbit, added
// and clamped as Holodeck's input does, move the eye and turn the view.
function fly(dt) {
  const has = (...codes) => (codes.some(c => keys.has(c)) ? 1 : 0);
  const clamp = v => Math.max(-1, Math.min(1, v));
  const x = clamp(sticks.moveX + has('KeyD', 'ArrowRight') - has('KeyA', 'ArrowLeft'));
  const y = clamp(sticks.moveY + has('KeyE') - has('KeyQ'));
  const z = clamp(sticks.moveZ + has('KeyS', 'ArrowDown') - has('KeyW', 'ArrowUp'));
  camera.yaw -= sticks.lookX * LOOK_RATE * dt;
  camera.pitch = clampPitch(camera.pitch + sticks.lookY * LOOK_RATE * dt);
  const { right, back } = frame();
  const behind = unit([back[0], 0, back[2]]);
  const length = Math.hypot(x, y, z);
  const k = length > 0 ? flySpeed() / length : 0;
  const wanted = [0, 1, 2].map(i => (right[i] * x + (i === 1 ? y : 0) + behind[i] * z) * k);
  const blend = 1 - Math.exp(-FLY_RESPONSE * dt);
  velocity = velocity.map((v, i) => v * (1 - blend) + wanted[i] * blend);
  camera.target = camera.target.map((v, i) => v + velocity[i] * dt);
  const active = length > 0 || sticks.lookX !== 0 || sticks.lookY !== 0 || Math.hypot(...velocity) > 0.01;
  if (!active) velocity = [0, 0, 0];
  if (moving && !active) report();
  moving = active;
}

// Held keys move the camera's target: W/S A/D or arrows along the ground,
// Q/E down and up.
function step() {
  const now = performance.now();
  const dt = Math.min((now - lastStep) / 1000, 0.1);
  lastStep = now;
  if (mode === 'fly') return fly(dt);
  if (!keys.size) return;
  const has = (...codes) => codes.some(c => keys.has(c));
  const { right, back } = frame();
  const ahead = unit([-back[0], 0, -back[2]]);
  const move = [0, 0, 0];
  const add = (v, s) => v.forEach((x, i) => { move[i] += x * s; });
  if (has('KeyW', 'ArrowUp')) add(ahead, 1);
  if (has('KeyS', 'ArrowDown')) add(ahead, -1);
  if (has('KeyD', 'ArrowRight')) add(right, 1);
  if (has('KeyA', 'ArrowLeft')) add(right, -1);
  if (has('KeyE')) add([0, 1, 0], 1);
  if (has('KeyQ')) add([0, 1, 0], -1);
  const speed = Math.max(camera.distance, 2) * 0.8 * dt;
  camera.target = camera.target.map((v, i) => v + move[i] * speed);
}

// ---- lifecycle ----

// What [world] of the manifest asks for. Kota checks the file's path when it is read.
function shown(asked) {
  if (!asked || asked.schema !== 'io-world@0.1.0' || typeof asked.file !== 'string') {
    throw new Error('invalid: world: expected schema io-world@0.1.0 and a file');
  }
  const { schema, file, view, ...rest } = asked;
  const within = (v, low, high) => Number.isFinite(v) && low <= v && v <= high;
  const right = ({ target, distance, yaw, pitch, ...rest }) => !Object.keys(rest).length
    && Array.isArray(target) && target.length === 3 && target.every(v => within(v, -1e5, 1e5))
    && within(distance, 0.1, 1e5) && Number.isFinite(yaw) && within(pitch, -89, 89);
  if (Object.keys(rest).length) throw new Error(`invalid: world.${Object.keys(rest)[0]}: not known`);
  if (view && !right(view)) {
    throw new Error('invalid: world.view: expected target = [x, y, z], distance from 0.1 m, yaw, and pitch from -89 to 89 degrees');
  }
  return { file, view };
}

async function begin(m) {
  canvas = m.canvas;
  if (!canvas) throw new Error('this browser cannot draw in a worker (no OffscreenCanvas)');
  gl = canvas.getContext('webgl2', { antialias: true, alpha: false });
  if (!gl) throw new Error('this browser has no WebGL2');
  status('Loading the world…');
  const loading = init({ module_or_path: new URL('./world.wasm', import.meta.url) });
  const app = shown(m.info.world);
  await loading;
  const file = await request('files.requestAsset', app.file);
  if (closed) return;
  const started = performance.now();
  world = new World(gl, new Uint8Array(file.bytes));
  const cell = world.cell();
  const bounds = [...world.bounds()];
  const [min, max] = [bounds.slice(0, 3), bounds.slice(3)];
  loaded = { nodes: world.nodes(), cell, min, max, file: app.file, bytes: file.bytes.byteLength, started };
  scene = { min: min.map(v => v * cell), max: max.map(v => v * cell) };
  scene.size = Math.hypot(...scene.max.map((v, i) => v - scene.min[i]));
  if (app.view) {
    Object.assign(camera, {
      target: app.view.target,
      distance: app.view.distance,
      yaw: (app.view.yaw * Math.PI) / 180,
      pitch: (app.view.pitch * Math.PI) / 180,
    });
  } else {
    camera.target = scene.min.map((v, i) => (v + scene.max[i]) / 2);
    camera.distance = scene.size * 0.85;
  }
  lastStep = performance.now();
  invalidate();
}

self.onmessage = event => {
  const m = event.data || {};
  switch (m.t) {
    case 'init':
      begin(m).catch(err => {
        log('error', String(err && err.message || err));
        post({ t: 'failed', message: String(err && err.message || err) });
      });
      break;
    case 'reply': {
      const w = waiting.get(m.id);
      if (!w) break;
      waiting.delete(m.id);
      if (m.ok) w.resolve(m.ok);
      else w.reject(new Error(`${m.failure.code}: ${m.failure.message}`));
      break;
    }
    case 'resize':
      if (canvas && m.width > 0 && m.height > 0) {
        canvas.width = Math.min(m.width, 4096);
        canvas.height = Math.min(m.height, 4096);
        invalidate();
      }
      break;
    case 'pointer':
      pointer(m);
      break;
    case 'wheel':
      if (scene) { zoom(Math.exp(m.dy * 0.0012)); invalidate(); }
      break;
    case 'key':
      if (m.kind === 'down') keys.add(m.code); else keys.delete(m.code);
      lastStep = performance.now();
      invalidate();
      break;
    case 'mode':
      setMode(m.mode);
      break;
    case 'sticks': {
      const held = v => (Number.isFinite(v) ? Math.max(-1, Math.min(1, v)) : 0);
      for (const name of Object.keys(sticks)) sticks[name] = held(m[name]);
      lastStep = performance.now();
      invalidate();
      break;
    }
    case 'blur':
      release();
      break;
    case 'shutdown':
      closed = true;
      waiting.clear();
      post({ t: 'closed' });
      break;
  }
};
