import init, { View } from "../pkg/lohko_sightline.js";
import { renderer } from "./draw.js";

const $ = (s) => document.querySelector(s);
const canvas = $("canvas"), keys = new Set();
const value = (id) => Number($("#" + id).value), on = (id) => $("#" + id).checked;
const number = (n) => n.toLocaleString("en-US");
const settings = {
  rays: (n) => 512 << n,
  focus: (n) => n / 100,
  pixels: (n) => 2 ** (n / 2 - 1),
  life: (n) => n,
  keep: (n) => n * 1000,
  holes: (n) => n / 100,
  land: (n) => 2 ** n,
  speed: (n) => n * 10,
};
const words = {
  rays: number, focus: (n) => Math.round(n * 75) + "%", pixels: (n) => n.toFixed(1) + " px",
  life: (n) => n + " frames", keep: number,
  holes: (n) => (n ? "up to " + Math.round(n * 100) + "%" : "none"), land: (n) => number(n) + " MB", speed: (n) => n + " m/s",
};
const get = (id) => settings[id](value(id));
for (const id in settings) {
  const write = () => { $(`output[for=${id}]`).value = words[id](get(id)); };
  $("#" + id).addEventListener("input", write);
  write();
}
const toggles = {};
function toggle(id, change) {
  const button = $("#" + id);
  const set = (to) => {
    if (toggles[id] === to) return;
    toggles[id] = to;
    button.setAttribute("aria-pressed", to);
    change?.(to);
  };
  toggles[id] = false;
  button.onclick = () => set(!toggles[id]);
  return set;
}

const SEED = Number(new URLSearchParams(location.search).get("seed") ?? 1) >>> 0;
/** Workers that make land. Each has one tile at a time, so what is wanted most is always next. */
function makers(deliver) {
  const count = Math.max(1, Math.min(6, (navigator.hardwareConcurrency ?? 4) - 1));
  const free = [], away = new Set();
  let took = 0;
  for (let i = 0; i < count; i++) {
    const worker = new Worker(new URL("worker.js", import.meta.url), { type: "module" });
    worker.onmessage = ({ data }) => {
      away.delete(data.key.join());
      took = took ? took * 0.95 + data.took * 0.05 : data.took;
      free.push(worker);
      deliver(data.tile);
    };
    worker.onerror = (e) => { throw Error(e.message); };
    free.push(worker);
  }
  return {
    took: () => took,
    waiting: () => away.size,
    give(view) {
      if (!free.length) return;
      const wanted = view.wanted(free.length + away.size);
      for (let i = 0; i < wanted.length && free.length; i += 3) {
        const key = [...wanted.subarray(i, i + 3)];
        if (away.has(key.join())) continue;
        away.add(key.join());
        free.pop().postMessage([SEED, ...key]);
      }
    },
  };
}

async function start() {
  const { memory } = await init();
  const gpu = renderer(canvas, memory);
  let view, eye, turn, tilt, mode = 0, rays = null, began = 0, endless = true, high = 0;
  const land = makers((tile) => { if (endless) view.deliver(tile); });

  const camera = () => {
    const [s, c, t, u] = [Math.sin(turn), Math.cos(turn), Math.sin(tilt), Math.cos(tilt)];
    const v = 0.535, h = v * canvas.width / canvas.height;
    return new Float64Array([...eye, s * u, t, -c * u, c * h, 0, s * h, -s * t * v, u * v, c * t * v]);
  };
  const home = () => {
    [turn, tilt] = [0.008, -0.095];
    // Over the trees, which are up to 15 high.
    const top = () => Math.max(...[-6, 0, 6].flatMap((x) => [-6, 0, 6].map((z) => view.high(x, z))));
    eye = endless ? [0.5, top() + 18, 0.5] : [126.5, 33.5, 207.5];
  };
  const open = async () => {
    $("#loading").hidden = false;
    await new Promise((done) => requestAnimationFrame(() => setTimeout(done)));
    fly(false);
    outside(false);
    view?.free();
    endless = $("#world").value === "endless";
    const radius = value("radius");
    view = endless ? View.endless(SEED, radius) : View.gorge();
    gpu.open(endless ? radius : 512);
    home();
    $("#loading").hidden = true;
  };
  const fly = toggle("fly", (yes) => { if (yes) { outside(false); if (!endless) home(); high = eye[1]; began = performance.now(); } });
  let kept;
  const outside = toggle("outside", (yes) => {
    if (yes) {
      fly(false);
      rays = camera();
      kept = [eye, turn, tilt];
      eye = [eye[0] + 55, eye[1] + 90, eye[2] + 25];
      turn -= 0.75;
      tilt = -0.75;
    } else if (rays) {
      rays = null;
      [eye, turn, tilt] = kept;
    }
  });
  toggle("stop");
  $("#clear").onclick = () => view.clear();
  $("#world").onchange = $("#radius").onchange = open;
  const panel = (show) => {
    $("#panel").hidden = !show;
    $("#fold").setAttribute("aria-expanded", show);
  };
  $("#fold").onclick = () => panel($("#panel").hidden);
  if (innerWidth < 720) panel(false);

  // The mouse as in other Lohko games: a click takes it, Tab shows the settings and frees it, and
  // Tab again puts them away and takes it back.
  const held = () => document.pointerLockElement === canvas;
  const take = () => { canvas.focus(); canvas.requestPointerLock()?.catch?.(() => {}); };
  const edit = (material) => { view.edit(rays ?? camera(), 2, material); };
  const look = (x, y) => {
    if (!x && !y) return;
    if (toggles.fly) fly(false);
    turn += x;
    tilt = Math.max(-1.54, Math.min(1.54, tilt - y));
  };
  document.addEventListener("pointerlockchange", () => {
    $("#cross").hidden = !held();
    // Escape lets go too.
    panel(!held());
    if (!held()) keys.clear();
  });
  document.addEventListener("mousemove", (e) => { if (held()) look(e.movementX * 0.0022, e.movementY * 0.0022); });
  document.addEventListener("mousedown", (e) => {
    if (!held()) return;
    e.preventDefault();
    if (e.button === 0) edit(0);
    if (e.button === 2) edit(13);
  });
  canvas.addEventListener("contextmenu", (e) => e.preventDefault());
  const modes = [...document.querySelectorAll("nav button")];
  modes.forEach((b, i) => { b.onclick = () => {
    mode = i;
    modes.forEach((o) => o.setAttribute("aria-pressed", o === b));
  }; });

  function move(ahead, aside, rise) {
    const b = camera(), n = Math.ceil(Math.hypot(ahead, aside, rise) * 3);
    for (let k = 0; k < n; k++) for (let i = 0; i < 3; i++) {
      const to = eye.slice();
      to[i] += (ahead * b[3 + i] + aside * [Math.cos(turn), 0, Math.sin(turn)][i] + (i === 1 ? rise : 0)) / n;
      // From outside, one may go anywhere, and out of what came around the eye.
      if (rays || view.free_at(...to) || !view.free_at(...eye)) eye = to;
    }
  }
  addEventListener("keydown", (e) => {
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    // Shift and Tab goes from one setting to the next, as everywhere.
    if (e.code === "Tab" && !e.shiftKey) {
      e.preventDefault();
      if (e.repeat) return;
      if (held()) document.exitPointerLock();
      else if ($("#panel").hidden) panel(true);
      else take();
      return;
    }
    if (e.target.matches("select")) return;
    if (e.code === "Space" && e.target.matches("button, input")) return;
    keys.add(e.code);
    if (/^Key[WASDQE]$/.test(e.code)) fly(false);
    if (e.repeat) return;
    if (e.code === "Space") { e.preventDefault(); $("#stop").click(); }
    if (e.code === "KeyO") $("#outside").click();
    if (e.code === "KeyX") edit(0);
    if (e.code === "KeyC") edit(13);
  });
  addEventListener("keyup", (e) => keys.delete(e.code));
  addEventListener("blur", () => keys.clear());
  let last;
  canvas.onpointerdown = (e) => {
    if (held()) return;
    // This click only takes the mouse. A finger drags.
    if (e.pointerType === "mouse") return e.button === 0 ? take() : undefined;
    canvas.setPointerCapture(e.pointerId);
    last = [e.clientX, e.clientY];
  };
  canvas.onpointermove = (e) => {
    if (!last || held() || !canvas.hasPointerCapture(e.pointerId)) return;
    look((e.clientX - last[0]) * 0.004, (e.clientY - last[1]) * 0.004);
    last = [e.clientX, e.clientY];
  };
  canvas.onwheel = (e) => { e.preventDefault(); move(Math.max(-5, Math.min(5, -e.deltaY * 0.03)), 0, 0); };

  let before = performance.now(), told = 0, took = 0, sent = 0, frames = 0;
  function frame(now) {
    requestAnimationFrame(frame);
    if (!$("#loading").hidden) return;
    const scale = Math.min(1.5, devicePixelRatio);
    const [w, h] = [Math.round(canvas.clientWidth * scale), Math.round(canvas.clientHeight * scale)];
    if (canvas.width !== w || canvas.height !== h) [canvas.width, canvas.height] = [w, h];
    const passed = Math.min(0.1, (now - before) / 1000);
    before = now;
    if (toggles.fly) {
      if (endless) {
        // Over the land, higher before something high.
        const speed = get("speed");
        turn += Math.sin((now - began) / 7000) * 0.05 * passed;
        const way = [Math.sin(turn), -Math.cos(turn)];
        const top = Math.max(...[0, 1, 2, 3].map((i) => view.high(eye[0] + way[0] * i * speed * 0.5, eye[2] + way[1] * i * speed * 0.5)));
        high += (top + 22 - high) * Math.min(1, passed * 1.5);
        eye = [eye[0] + way[0] * speed * passed, high, eye[2] + way[1] * speed * passed];
        tilt += (-0.15 - tilt) * Math.min(1, passed);
      } else {
        // Up the river, through the cave, and back.
        const f = 0.5 - 0.5 * Math.cos((now - began) / 9000);
        eye = [126.5 - 10 * f, 33.5 - 6 * f, 207.5 - 95 * f];
        turn = 0.5 * Math.sin(f * 9);
        tilt = -0.05;
      }
    } else if (keys.size) {
      const speed = passed * get("speed") * (keys.has("ShiftLeft") || keys.has("ShiftRight") ? 3 : 0.5);
      const axis = (a, b) => speed * (keys.has("Key" + a) - keys.has("Key" + b));
      move(axis("W", "S"), axis("D", "A"), axis("E", "Q"));
    }
    view.configure(get("pixels"), get("focus"), get("holes"), get("life"), get("keep"), on("spread"), on("ahead"), get("land"));
    const drawn = camera(), from = rays ?? drawn;
    if (!toggles.stop) {
      const start = performance.now();
      view.trace(from, w, h, get("rays"));
      took += performance.now() - start;
      if (endless) land.give(view);
      // The gorge is made here. It is small.
      else view.make_here(4);
    }
    sent += gpu.send(view);
    gpu.draw(view, drawn, mode, rays, on("show") && !rays && !toggles.stop ? view.samples() : null);
    frames++;
    if (now - told > 400) {
      $("#missing").textContent = (view.missing(from, w, h)[0] * 100).toFixed(2) + "%";
      $("#tiles").textContent = number(view.tiles()) + (endless && land.waiting() ? " + " + land.waiting() : "");
      $("#tiles").title = endless ? `${(view.land_bytes() / 1048576).toFixed(0)} MB, ${land.took().toFixed(1)} ms each` : "";
      $("#bricks").textContent = number(view.bricks());
      $("#quads").textContent = number(view.quads());
      $("#time").textContent = (took / frames).toFixed(1) + " ms";
      $("#sent").textContent = number(Math.round(sent / frames / 1024)) + " KB a frame";
      [told, took, sent, frames] = [now, 0, 0, 0];
    }
  }
  await open();
  requestAnimationFrame(frame);
}
start().catch((e) => {
  $("#loading").hidden = false;
  $("#loading").textContent = e.message;
  console.error(e);
});
