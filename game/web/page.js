// The page around the race: time, keys, gamepads and sound. All else is in game/src.
import init, { Race } from "./pkg/race.js";

const $ = (id) => document.getElementById(id);
const canvas = $("picture");
// Samples in a second, and how many are kept waiting so that a slow picture is not heard.
const RATE = 48000, AHEAD = 5000, PART = 1200;
let race, speaker, sent = 0, played = 0;

function fail(error) {
  console.error(error);
  race = undefined;
  $("menu").hidden = false;
  $("play").disabled = true;
  $("state").textContent = `The race can't go on: ${error?.message ?? error}. Reload the page to try again.`;
}

async function listen() {
  const audio = new AudioContext({ sampleRate: RATE });
  await audio.audioWorklet.addModule("speaker.js");
  speaker = new AudioWorkletNode(audio, "speaker", { numberOfInputs: 0, outputChannelCount: [2] });
  speaker.port.onmessage = (e) => { played = e.data; };
  speaker.connect(audio.destination);
  await audio.resume();
}

function pads() {
  const all = [];
  for (const pad of navigator.getGamepads?.() ?? []) {
    if (!pad?.connected || pad.mapping !== "standard") continue;
    all.push(pad.index, ...[0, 1, 2, 3].map((i) => pad.axes[i] ?? 0));
    for (let i = 0; i < 17; i++) all.push(pad.buttons[i]?.value ?? 0);
  }
  return new Float32Array(all);
}

function frame() {
  if (!race) return;
  try {
    const scale = Math.min(devicePixelRatio || 1, 2);
    const [width, height] = [canvas.clientWidth, canvas.clientHeight].map((v) => Math.max(1, Math.round(v * scale)));
    if (canvas.width !== width || canvas.height !== height) Object.assign(canvas, { width, height });
    race.pads(pads());
    race.frame(width, height, document.hasFocus());
    while (speaker && sent - played < AHEAD) {
      const part = race.sound(PART);
      speaker.port.postMessage(part, [part.buffer]);
      sent += PART;
    }
  } catch (error) { return fail(error); }
  requestAnimationFrame(frame);
}

function key(e, down) {
  // Those of the browser stay its own.
  if (!race || (down && (e.ctrlKey || e.metaKey || e.altKey))) return;
  if (down && e.repeat) return e.preventDefault();
  if (race.key(e.code, down)) e.preventDefault();
}
addEventListener("keydown", (e) => key(e, true));
addEventListener("keyup", (e) => key(e, false));
addEventListener("blur", () => race?.let_go());
canvas.addEventListener("webglcontextlost", () => fail(new Error("the graphics card was reset")));

$("play").onclick = () => {
  $("play").disabled = true;
  try {
    // The land behind it never shows through.
    if (!canvas.getContext("webgl2", { alpha: false, powerPreference: "high-performance" })) throw new Error("this browser has no WebGL2");
    const asked = new URLSearchParams(location.search).get("seed");
    const seed = /^\d{1,9}$/.test(asked ?? "") ? Number(asked) : Math.floor(Date.now() / 1000) % 10000;
    race = new Race(canvas, seed, Number($("bots").value));
  } catch (error) { return fail(error); }
  window.about = () => race?.about();
  listen().catch((error) => console.warn("There is no sound:", error));
  $("menu").hidden = true;
  canvas.focus();
  requestAnimationFrame(frame);
};

try {
  await init();
  $("state").textContent = "";
  $("play").disabled = false;
} catch (error) { fail(error); }
