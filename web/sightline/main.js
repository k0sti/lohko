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
  joins: (n) => n,
};
const words = {
  rays: number, focus: (n) => Math.round(n * 75) + "%", pixels: (n) => n.toFixed(1) + " px",
  life: (n) => n + " frames", keep: number, joins: (n) => (n ? "up to " + (8 << n) : "never"),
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

async function start() {
  const { memory } = await init();
  const gpu = renderer(canvas, memory);
  let view, eye, turn, tilt, mode = 0, middle, rays = null, began = 0;

  const camera = () => {
    const [s, c, t, u] = [Math.sin(turn), Math.cos(turn), Math.sin(tilt), Math.cos(tilt)];
    const v = 0.535, h = v * canvas.width / canvas.height;
    return new Float32Array([...eye, s * u, t, -c * u, c * h, 0, s * h, -s * t * v, u * v, c * t * v]);
  };
  const home = () => { eye = [126.5 + middle, 33.5, 207.5 + middle]; turn = 0.008; tilt = -0.095; };
  const open = async () => {
    $("#loading").hidden = false;
    await new Promise((done) => requestAnimationFrame(() => setTimeout(done)));
    view?.free();
    fly(false);
    outside(false);
    const width = value("world");
    middle = (width - 256) / 2;
    view = View.gorge(width);
    gpu.open(view);
    home();
    $("#loading").hidden = true;
  };
  const fly = toggle("fly", (yes) => { if (yes) { outside(false); home(); began = performance.now(); } });
  let kept;
  const outside = toggle("outside", (yes) => {
    if (yes) {
      fly(false);
      rays = camera();
      kept = [eye, turn, tilt];
      eye = [eye[0] + 55, 112, eye[2] + 25];
      turn -= 0.75;
      tilt = -0.75;
    } else if (rays) {
      rays = null;
      [eye, turn, tilt] = kept;
    }
  });
  toggle("stop");
  $("#clear").onclick = () => view.clear();
  $("#world").onchange = open;
  $("#fold").onclick = () => {
    const hide = !$("#panel").hidden;
    $("#panel").hidden = hide;
    $("#fold").setAttribute("aria-expanded", !hide);
  };
  if (innerWidth < 720) $("#fold").click();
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
      // From outside, one may go anywhere.
      if (rays || view.free_at(...to)) eye = to;
    }
  }
  addEventListener("keydown", (e) => {
    if (e.ctrlKey || e.metaKey || e.altKey || e.target.matches("select")) return;
    if (e.code === "Space" && e.target.matches("button, input")) return;
    keys.add(e.code);
    if (/^Key[WASDQE]$/.test(e.code)) fly(false);
    if (e.repeat) return;
    if (e.code === "Space") { e.preventDefault(); $("#stop").click(); }
    if (e.code === "KeyO") $("#outside").click();
    if (e.code === "KeyX" && view.edit(rays ?? camera(), 2, 0)) gpu.light(view);
    if (e.code === "KeyC" && view.edit(rays ?? camera(), 2, 13)) gpu.light(view);
  });
  addEventListener("keyup", (e) => keys.delete(e.code));
  addEventListener("blur", () => keys.clear());
  let last;
  canvas.onpointerdown = (e) => { canvas.focus(); canvas.setPointerCapture(e.pointerId); last = [e.clientX, e.clientY]; };
  canvas.onpointermove = (e) => {
    if (!canvas.hasPointerCapture(e.pointerId)) return;
    fly(false);
    turn += (e.clientX - last[0]) * 0.004;
    tilt = Math.max(-1.54, Math.min(1.54, tilt - (e.clientY - last[1]) * 0.004));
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
      // Up the river, through the cave, and back.
      const f = 0.5 - 0.5 * Math.cos((now - began) / 9000);
      eye = [126.5 + middle - 10 * f, 33.5 - 6 * f, 207.5 + middle - 95 * f];
      turn = 0.5 * Math.sin(f * 9);
      tilt = -0.05;
    } else if (keys.size) {
      const speed = passed * (keys.has("ShiftLeft") || keys.has("ShiftRight") ? 45 : 14);
      const axis = (a, b) => speed * (keys.has("Key" + a) - keys.has("Key" + b));
      move(axis("W", "S"), axis("D", "A"), axis("E", "Q"));
    }
    view.configure(get("pixels"), get("focus"), get("life"), get("keep"), get("joins"), on("spread"), on("ahead"));
    const drawn = camera(), from = rays ?? drawn;
    if (!toggles.stop) {
      const start = performance.now();
      view.trace(from, w, h, get("rays"));
      took += performance.now() - start;
    }
    sent += gpu.send(view);
    gpu.draw(view, drawn, mode, rays, on("show") && !rays && !toggles.stop ? view.samples() : null);
    frames++;
    if (now - told > 400) {
      $("#missing").textContent = (view.missing(from, w, h) * 100).toFixed(2) + "%";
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
