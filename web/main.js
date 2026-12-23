import init, { Demo } from "./pkg/atom_demo.js";

const $ = (id) => document.getElementById(id);
const canvas = $("canvas");
const controls = ["scene", "depth", "lod", "detail", "tint", "outlines", "smooth", "plants", "walls"].map($);

function fail(error) {
  $("status").textContent = `Error: ${error}`;
  throw error;
}

await init().catch(fail);
let demo;
try {
  demo = new Demo(canvas);
} catch (error) {
  fail(error);
}

function apply() {
  const [scene, depth, lod, detail, tint, outlines, smooth, plants, walls] = controls;
  for (const range of [depth, lod, smooth]) range.nextElementSibling.value = range.value;
  detail.nextElementSibling.value = detail.value === "0" ? "all" : detail.value;
  document.body.classList.toggle("huge", scene.value === "huge");
  demo.set(scene.value, +depth.value, +lod.value, +detail.value, tint.checked, outlines.checked);
  demo.set_view(+smooth.value, plants.checked, walls.checked);
}
controls.forEach((control) => control.addEventListener("input", apply));
apply();

// The parameters of the huge terrain, from the table in demo/src/params.rs.
const groups = new Map();
const shows = [];
for (const { key, group, label, hint, min, max, step, value } of JSON.parse(Demo.params())) {
  if (!groups.has(group)) {
    const details = document.createElement("details");
    details.open = true;
    details.append(Object.assign(document.createElement("summary"), { textContent: group }));
    $("params").append(details);
    groups.set(group, details);
  }
  const row = Object.assign(document.createElement("label"), { title: hint, textContent: label });
  const input = document.createElement("input");
  input.type = "range";
  Object.assign(input, { id: `param-${key}`, min, max, step, defaultValue: value });
  const output = document.createElement("output");
  const show = () => (output.value = demo.describe(key, +input.value));
  shows.push(show);
  show();
  input.addEventListener("input", show);
  // The world follows when the slider is released.
  input.addEventListener("change", () => demo.set_param(key, +input.value));
  row.append(input, output);
  groups.get(group).append(row);
}
// The terrain spectrum: long waves on the left, a bar for each octave.
const top = 2;
const bars = [];
const marks = new Map();
let solo = -1;
let hovered = -1;
function drawBars() {
  bars.forEach(({ column, value }, i) => {
    column.firstChild.style.setProperty("--height", `${Math.max(1, (value / top) * 100)}%`);
    column.lastChild.textContent = demo.bar_waves(i)[0];
    column.classList.toggle("off", solo >= 0 && solo !== i);
    column.classList.toggle("solo", solo === i);
  });
  for (const { name, key, place, strength } of JSON.parse(demo.landforms())) {
    if (!marks.has(key)) {
      marks.set(key, document.createElement("span"));
      $("spectrum").append(marks.get(key));
    }
    const mark = marks.get(key);
    mark.textContent = name[0];
    mark.classList.toggle("none", strength === 0);
    mark.style.left = `${Math.min(0.98, Math.max(0.02, place)) * 100}%`;
    mark.style.top = `${103 - strength * 96}px`;
  }
  // Sizes in metres follow the feature size.
  for (const show of shows) show();
  const shown = hovered >= 0 ? hovered : solo;
  $("bar").textContent = shown < 0 ? "Drag bars. Click a length to have it alone. Letters are landforms, set below."
    : `Waves of ${demo.bar_waves(shown).join(" to ")}: ${(bars[shown].value ** 3).toFixed(2)} times${solo === shown ? ", alone" : ""}`;
}
for (let i = Demo.bars() - 1; i >= 0; i--) {
  const column = document.createElement("div");
  column.append(document.createElement("i"), document.createElement("b"));
  column.dataset.wave = 2 ** i;
  $("spectrum").append(column);
  bars[i] = { column, value: 1 };
}
const sendBars = () => {
  bars.forEach(({ value }, i) => demo.set_param(`wave-${2 ** i}`, value));
  demo.set_param("solo", solo < 0 ? 0 : 2 ** solo);
  drawBars();
};
const evenOut = () => {
  bars.forEach((bar) => (bar.value = 1));
  solo = -1;
};
/** The bar under the pointer, and how high on it. */
function barAt(e) {
  const box = $("spectrum").getBoundingClientRect();
  const i = Math.floor(((e.clientX - box.left) / box.width) * bars.length);
  const { top: high, height } = bars[0].column.firstChild.getBoundingClientRect();
  const value = Math.min(1, Math.max(0, 1 - (e.clientY - high) / height)) * top;
  return { bar: bars.length - 1 - Math.min(bars.length - 1, Math.max(0, i)), value: Math.round(value * 20) / 20, label: e.clientY > high + height };
}
let dragging = false;
$("spectrum").addEventListener("pointerdown", (e) => {
  if (e.button !== 0) return;
  const { bar, value, label } = barAt(e);
  if (label) {
    solo = solo === bar ? -1 : bar;
    return sendBars();
  }
  $("spectrum").setPointerCapture(e.pointerId);
  dragging = true;
  bars[bar].value = value;
  drawBars();
});
$("spectrum").addEventListener("pointermove", (e) => {
  const { bar, value } = barAt(e);
  hovered = bar;
  if (dragging) bars[bar].value = value;
  drawBars();
});
$("spectrum").addEventListener("pointerleave", () => {
  hovered = -1;
  drawBars();
});
for (const type of ["pointerup", "pointercancel"]) {
  $("spectrum").addEventListener(type, () => {
    // The world follows when the pointer is released.
    if (dragging) sendBars();
    dragging = false;
  });
}
$("spectrum").addEventListener("dblclick", (e) => {
  const { bar, label } = barAt(e);
  if (label) return;
  bars[bar].value = 1;
  sendBars();
});
$("even").addEventListener("click", () => {
  evenOut();
  sendBars();
});
const setParam = (key, value) => {
  const input = $(`param-${key}`);
  input.value = value;
  input.dispatchEvent(new Event("change", { bubbles: true }));
};
$("flat").addEventListener("click", () => {
  evenOut();
  bars.forEach((bar) => (bar.value = 0));
  for (const { key } of JSON.parse(demo.landforms())) setParam(key, 0);
  sendBars();
});
$("double").addEventListener("click", () => setParam("shift", +$("param-shift").value + 1));
$("halve").addEventListener("click", () => setParam("shift", +$("param-shift").value - 1));
// Sizes move the whole spectrum, and landforms are marked on it.
$("params").addEventListener("change", drawBars);
drawBars();

$("reset").addEventListener("click", () => {
  for (const input of [...$("params").querySelectorAll("input"), $("detail")]) input.value = input.defaultValue;
  demo.reset_params();
  evenOut();
  drawBars();
  apply();
});
$("land").addEventListener("click", () => demo.land());

canvas.addEventListener("pointerdown", (e) => canvas.setPointerCapture(e.pointerId));
canvas.addEventListener("pointermove", (e) => {
  if (e.buttons & 1) demo.drag(e.movementX, e.movementY);
});
canvas.addEventListener("wheel", (e) => {
  e.preventDefault();
  demo.scroll(-Math.sign(e.deltaY));
}, { passive: false });

const held = new Set();
addEventListener("keydown", (e) => {
  if (e.ctrlKey || e.metaKey || e.altKey || e.target.matches("input, select, button")) return;
  held.add(e.code);
  if (e.code === "KeyV" && !e.repeat) {
    $("smooth").value = +$("smooth").value > 0 ? 0 : 1;
    apply();
  }
  if (e.code === "Space") e.preventDefault();
});
addEventListener("keyup", (e) => held.delete(e.code));
addEventListener("blur", () => held.clear());
// Give the keyboard back to the scene after using a control.
canvas.addEventListener("pointerdown", () => document.activeElement?.blur());
const axis = (plus, minus) => held.has(plus) - held.has(minus);

let last = performance.now();
let benchmarking = false;
let frames = 0;
let since = performance.now();
function frame(now) {
  requestAnimationFrame(frame);
  if (benchmarking) return;
  const width = Math.max(1, Math.round(innerWidth * devicePixelRatio));
  const height = Math.max(1, Math.round(innerHeight * devicePixelRatio));
  if (canvas.width !== width || canvas.height !== height) Object.assign(canvas, { width, height });
  const boost = held.has("ShiftLeft") ? 5 : 1;
  const seconds = Math.min((now - last) / 1000, 0.1);
  last = now;
  demo.travel(axis("KeyD", "KeyA") * boost, axis("Space", "KeyC") * boost, axis("KeyW", "KeyS") * boost, seconds);
  if ($("spin").checked) demo.drag(1, 0);
  demo.frame(width, height);
  frames += 1;
  if (now - since > 500) {
    $("status").textContent = `${Math.round((frames * 1000) / (now - since))} fps\n${demo.status().replaceAll(" | ", "\n")}`;
    frames = 0;
    since = now;
  }
}
requestAnimationFrame(frame);

/** The GPU behind WebGL, where the browser tells. */
function renderer() {
  const gl = canvas.getContext("webgl2");
  const info = gl.getExtension("WEBGL_debug_renderer_info");
  return info ? gl.getParameter(info.UNMASKED_RENDERER_WEBGL) : demo.renderer();
}

/** Run every case, yielding between them so the page can update. */
async function bench() {
  benchmarking = true;
  $("bench").disabled = true;
  $("results").replaceChildren();
  const cases = [];
  try {
    for (let i = 0, json; (json = demo.bench(i)); i++) {
      const result = JSON.parse(json);
      cases.push(result);
      const row = $("results").insertRow();
      row.insertCell().textContent = result.name;
      row.insertCell().textContent = `${result.ms.toFixed(3)} ms`;
      await new Promise((resolve) => setTimeout(resolve));
    }
  } finally {
    benchmarking = false;
    $("bench").disabled = false;
  }
  return { renderer: renderer(), cases };
}
$("bench").addEventListener("click", bench);

// For web/e2e.ts.
window.atom = { demo, bench, renderer };
