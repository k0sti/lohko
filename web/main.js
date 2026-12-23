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
// All land first, then the biomes: each has a tab with its spectrum and settings.
const biomes = JSON.parse(Demo.biomes());
const pages = [{ name: "All land", key: "", bars: Demo.bars(), settings: [] }, ...biomes].map((biome) => {
  const page = document.createElement("div");
  const tab = Object.assign(document.createElement("button"), { textContent: biome.name, role: "tab" });
  tab.addEventListener("click", () => open(biome.key));
  $("tabs").append(tab);
  $("params").append(page);
  return { ...biome, prefix: biome.key && `${biome.key}.`, page, tab, values: Array(Demo.bars()).fill(1) };
});
let shown = pages[0];
const setting = (parent, { key, label, hint, min, max, step, value }) => {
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
  parent.append(row);
};
for (const { prefix, page, settings } of pages) {
  for (const info of settings) setting(page, { ...info, key: prefix + info.key });
}
for (const info of JSON.parse(Demo.params())) {
  const own = pages.find(({ name }) => name === info.group);
  if (!own && info.group && !groups.has(info.group)) {
    const details = document.createElement("details");
    details.open = true;
    details.append(Object.assign(document.createElement("summary"), { textContent: info.group }));
    pages[0].page.append(details);
    groups.set(info.group, details);
  }
  setting(own?.page ?? groups.get(info.group) ?? pages[0].page, info);
}
// The terrain spectrum: long waves on the left, a bar for each octave.
const top = 2;
const bars = [];
const marks = new Map();
let solo = -1;
let hovered = -1;
function drawBars() {
  bars.forEach((column, i) => {
    const value = shown.values[i];
    column.classList.toggle("dead", i >= shown.bars);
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
    mark.hidden = shown.key !== "";
    mark.classList.toggle("none", strength === 0);
    mark.style.left = `${Math.min(0.98, Math.max(0.02, place)) * 100}%`;
    mark.style.top = `${103 - strength * 96}px`;
  }
  // Sizes in metres follow the feature size.
  for (const show of shows) show();
  const named = hovered >= 0 ? hovered : solo;
  $("bar").textContent = named < 0 ? "Drag bars. Click a length to have it alone." + (shown.key ? "" : " Letters are landforms, set below or with their biome.")
    : named >= shown.bars ? "Too long for this biome."
    : `Waves of ${demo.bar_waves(named).join(" to ")}: ${(shown.values[named] ** 3).toFixed(2)} times${solo === named ? ", alone" : ""}`;
}
for (let i = Demo.bars() - 1; i >= 0; i--) {
  const column = document.createElement("div");
  column.append(document.createElement("i"), document.createElement("b"));
  column.dataset.wave = 2 ** i;
  $("spectrum").append(column);
  bars[i] = column;
}
const sendBars = () => {
  shown.values.forEach((value, i) => demo.set_param(`${shown.prefix}wave-${2 ** i}`, value));
  demo.set_param("solo", solo < 0 ? 0 : 2 ** solo);
  drawBars();
};
const level = ({ values, bars }, value) => {
  values.fill(value, 0, bars);
  solo = -1;
};
function open(key) {
  shown = pages.find((page) => page.key === key);
  for (const { page, tab } of pages) {
    page.hidden = page !== shown.page;
    tab.ariaSelected = page === shown.page;
  }
  $("about").hidden = !key;
  $("about").lastChild.textContent = "On top of what is set for all land.";
  drawBars();
}
$("find").addEventListener("click", () => {
  if (!demo.visit(biomes.findIndex(({ key }) => key === shown.key))) $("about").lastChild.textContent = "None found in this world.";
});
/** The bar under the pointer, and how high on it. */
function barAt(e) {
  const box = $("spectrum").getBoundingClientRect();
  const i = Math.floor(((e.clientX - box.left) / box.width) * bars.length);
  const { top: high, height } = bars[0].firstChild.getBoundingClientRect();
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
  dragging = bar < shown.bars;
  if (!dragging) return;
  shown.values[bar] = value;
  drawBars();
});
$("spectrum").addEventListener("pointermove", (e) => {
  const { bar, value } = barAt(e);
  hovered = bar;
  if (dragging && bar < shown.bars) shown.values[bar] = value;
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
  if (label || bar >= shown.bars) return;
  shown.values[bar] = 1;
  sendBars();
});
$("even").addEventListener("click", () => {
  level(shown, 1);
  sendBars();
});
const setParam = (key, value) => {
  const input = $(`param-${key}`);
  input.value = value;
  input.dispatchEvent(new Event("change", { bubbles: true }));
};
$("flat").addEventListener("click", () => {
  level(shown, 0);
  if (!shown.key) for (const { key } of JSON.parse(demo.landforms())) setParam(key, 0);
  sendBars();
});
$("double").addEventListener("click", () => setParam("shift", +$("param-shift").value + 1));
$("halve").addEventListener("click", () => setParam("shift", +$("param-shift").value - 1));
// Sizes move the whole spectrum, and landforms are marked on it.
$("params").addEventListener("change", drawBars);
open("");

$("reset").addEventListener("click", () => {
  for (const input of [...$("params").querySelectorAll("input"), $("detail")]) input.value = input.defaultValue;
  demo.reset_params();
  for (const page of pages) level(page, 1);
  drawBars();
  apply();
});
$("land").addEventListener("click", () => demo.land());

/** Show in the panel what the world is set to. */
function sync() {
  const view = JSON.parse(demo.view());
  for (const control of controls) {
    const value = view[control.id];
    if (control.type === "checkbox") control.checked = value;
    else control.value = value;
  }
  for (const { prefix, values, bars } of pages) {
    for (let i = 0; i < bars; i++) values[i] = demo.param(`${prefix}wave-${2 ** i}`);
  }
  const alone = demo.param("solo");
  solo = alone ? Math.log2(alone) : -1;
  for (const input of $("params").querySelectorAll("input")) input.value = demo.param(input.id.slice("param-".length));
  apply();
  drawBars();
}

// The testbed: screens from demo/src/testbed.rs, that explain, show and check.
const screens = JSON.parse(Demo.testbed());
const results = new Map();
let screen = 0;
function show(view) {
  [...$("views").children].forEach((button, i) => (button.ariaPressed = i === view));
  demo.show(screens[screen].views[view][1]);
  sync();
}
function drawChecks() {
  $("checks").replaceChildren(...screens[screen].checks.map((says, i) => {
    const row = Object.assign(document.createElement("li"), { textContent: `${says} ` });
    const result = results.get(`${screen}.${i}`);
    if (result) {
      row.className = result[0] === "+" ? "ok" : "failed";
      row.append(Object.assign(document.createElement("small"), { textContent: result.slice(1) }));
    }
    return row;
  }));
}
function turn(to) {
  screen = (to + screens.length) % screens.length;
  const { title, text, views } = screens[screen];
  $("guide").hidden = false;
  $("number").textContent = `${screen + 1} of ${screens.length}`;
  $("guide").querySelector("h2").textContent = title;
  $("text").replaceChildren(...text.split("\n").map((line) => Object.assign(document.createElement("p"), { textContent: line })));
  $("views").replaceChildren(...views.map(([says], i) => {
    const button = Object.assign(document.createElement("button"), { textContent: says });
    button.addEventListener("click", () => show(i));
    return button;
  }));
  drawChecks();
  show(0);
}
$("testbed").addEventListener("click", () => turn(screen));
$("previous").addEventListener("click", () => turn(screen - 1));
$("next").addEventListener("click", () => turn(screen + 1));
$("leave").addEventListener("click", () => ($("guide").hidden = true));
$("check").addEventListener("click", async () => {
  $("check").disabled = true;
  const now = screen;
  for (let i = 0; i < screens[now].checks.length; i++) {
    // Let the page show the last one first.
    await new Promise((resolve) => setTimeout(resolve));
    results.set(`${now}.${i}`, demo.check(now, i));
    drawChecks();
  }
  $("check").disabled = false;
});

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
  if (e.code === "PageDown") turn(screen + !$("guide").hidden);
  if (e.code === "PageUp") turn(screen - !$("guide").hidden);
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
// Idle pages draw only what tests tell them to.
let benchmarking = location.hash === "#idle";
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

// For web/test.ts.
window.atom = { demo, bench, renderer, screens };
// The address of a screen: #testbed or #testbed-3.
const [, number] = location.hash.match(/^#testbed(?:-(\d+))?$/) ?? [null];
if (location.hash.startsWith("#testbed")) turn((number ?? 1) - 1);
