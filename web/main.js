import init, { Demo } from "./pkg/atom_demo.js";

const $ = (id) => document.getElementById(id);
const canvas = $("canvas");
const controls = ["scene", "depth", "lod", "detail", "tint", "outlines"].map($);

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
  const [scene, depth, lod, detail, tint, outlines] = controls;
  for (const range of [depth, lod]) range.nextElementSibling.value = range.value;
  detail.nextElementSibling.value = detail.value === "0" ? "all" : detail.value;
  demo.set(scene.value, +depth.value, +lod.value, +detail.value, tint.checked, outlines.checked);
}
controls.forEach((control) => control.addEventListener("input", apply));
apply();

canvas.addEventListener("pointerdown", (e) => canvas.setPointerCapture(e.pointerId));
canvas.addEventListener("pointermove", (e) => {
  if (e.buttons & 1) demo.orbit(e.movementX, e.movementY);
});
canvas.addEventListener("wheel", (e) => {
  e.preventDefault();
  demo.zoom(-Math.sign(e.deltaY));
}, { passive: false });

let benchmarking = false;
let frames = 0;
let since = performance.now();
function frame(now) {
  requestAnimationFrame(frame);
  if (benchmarking) return;
  const width = Math.max(1, Math.round(innerWidth * devicePixelRatio));
  const height = Math.max(1, Math.round(innerHeight * devicePixelRatio));
  if (canvas.width !== width || canvas.height !== height) Object.assign(canvas, { width, height });
  if ($("spin").checked) demo.orbit(1, 0);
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
