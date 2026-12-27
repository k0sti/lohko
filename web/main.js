import { engine, waiting } from "./loading.js";
import init, { Demo, forms as formsJson, species, wall as wallJson } from "./pkg/lohko_demo.js";

const $ = (id) => document.getElementById(id);
const canvas = $("canvas");
const controls = ["scene", "depth", "lod", "detail", "tint", "outlines", "smooth", "plants", "walls", "mode", "cube"].map($);

function fail(error) {
  place.remove();
  $("status").textContent = `Error: ${error}`;
  throw error;
}

const place = waiting("Loading the land", $("status"));
await init({ module_or_path: engine(place, new URL("./pkg/lohko_demo_bg.wasm", import.meta.url)) }).catch(fail);
let demo;
try {
  demo = new Demo(canvas);
} catch (error) {
  fail(error);
}

function apply() {
  const [scene, depth, lod, detail, tint, outlines, smooth, plants, walls, mode, cube] = controls;
  for (const range of [depth, lod, smooth]) range.nextElementSibling.value = range.value;
  detail.nextElementSibling.value = detail.value === "0" ? "all" : detail.value;
  document.body.classList.toggle("huge", ["huge", "file"].includes(scene.value));
  document.body.classList.toggle("form", scene.value === "form");
  document.body.classList.toggle("cubed", mode.value === "cube");
  cube.nextElementSibling.value = cube.value < 10 ? `${2 ** cube.value} m` : `${2 ** (cube.value - 10)} km`;
  demo.set(scene.value, +depth.value, +lod.value, +detail.value, tint.checked, outlines.checked);
  demo.set_view(+smooth.value, plants.checked, walls.checked);
  demo.set_mode(mode.value, +cube.value);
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
  showPlants();
});
$("land").addEventListener("click", () => demo.land());
$("throw").addEventListener("click", () => demo.throw_thing());
$("clear").addEventListener("click", () => demo.clear_things());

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
  showForm();
  showPlants();
}

// The form scene: one grown form, from demo/src/grow.
const forms = JSON.parse(formsJson());
const kindOf = Object.fromEntries(forms.likes);
const formText = () => JSON.parse(demo.view()).form;
let numbersOf = "";
$("form-like").append(...forms.likes.map(([like]) => new Option(like)));
/** Show in the panel which form it is. */
function showForm() {
  const text = formText();
  const [like, seed] = text.split(",")[0].split(":");
  $("form-text").value = text;
  $("form-like").value = like;
  $("form-seed").value = seed;
  if (!stopSearch) $("search-go").textContent = `Find a ${like}`;
  const kind = kindOf[like];
  // Seeds of species are all good.
  $("search").hidden = kind === "living";
  for (const tile of $("wall-tiles").children) tile.ariaPressed = tile.title === text;
  if (kind !== numbersOf) {
    numbersOf = kind;
    const all = new Map();
    for (const { key, group, label, hint, min, max, step } of forms.numbers[kind]) {
      if (!all.has(group)) {
        const details = document.createElement("details");
        details.append(Object.assign(document.createElement("summary"), { textContent: group }));
        all.set(group, details);
      }
      const row = Object.assign(document.createElement("label"), { title: hint, textContent: label });
      const input = Object.assign(document.createElement("input"), { type: "range" });
      Object.assign(input, { id: `form-${key}`, min, max, step });
      const output = document.createElement("output");
      input.show = () => (output.value = (+input.value).toFixed(step < 1 ? 2 : 0));
      input.addEventListener("input", input.show);
      // The form follows when the slider is released.
      input.addEventListener("change", () => {
        demo.set_form_number(key, +input.value);
        showForm();
      });
      row.append(input, output);
      all.get(group).append(row);
    }
    $("form-numbers").replaceChildren(...all.values());
  }
  showRules(kind);
  showPlanted();
  for (const input of $("form-numbers").querySelectorAll("input")) {
    input.value = demo.form_number(input.id.slice("form-".length));
    input.show();
  }
}
// The rule that grows the form, step by step, from terrain/src/grow/rules.rs.
let rulesOf = "";
function showRules(kind) {
  const rule = forms.rules[kind];
  $("form-rule").textContent = `Grown by the ${kind} rule. Function shows its steps.`;
  $("form-rule").title = rule.says;
  if ($("rules").hidden) return;
  const { says, numbers } = JSON.parse(demo.form_origins());
  $("rules-says").textContent = `${rule.says} ${says}`;
  if (kind !== rulesOf) {
    rulesOf = kind;
    $("rules-name").textContent = `The ${kind} rule`;
    $("rules-name").title = rule.file;
    const infos = new Map(forms.numbers[kind].map((info) => [info.key, info]));
    let by, steps;
    $("rules-steps").replaceChildren();
    for (const step of rule.steps) {
      if (step.by !== by) {
        by = step.by;
        steps = Object.assign(document.createElement("div"), { className: "steps" });
        $("rules-steps").append(Object.assign(document.createElement("h3"), { textContent: by }), steps);
      }
      const section = document.createElement("section");
      const formula = document.createElement("p");
      for (const part of step.formula.split(/(\{[^}]+\})/)) {
        formula.append(part[0] === "{" ? ruleNumber(infos.get(part.slice(1, -1))) : part);
      }
      section.append(Object.assign(document.createElement("h4"), { textContent: step.title }), formula, Object.assign(document.createElement("small"), { textContent: step.says }));
      steps.append(section);
    }
  }
  for (const number of $("rules-steps").querySelectorAll(".number")) number.show(numbers[number.dataset.key]);
}
/** A number in a formula. The form follows when it is let go. */
function ruleNumber({ key, label, hint, min, max, step }) {
  const number = Object.assign(document.createElement("span"), { className: "number", role: "slider", tabIndex: 0, ariaLabel: label, ariaValueMin: min, ariaValueMax: max });
  number.dataset.key = key;
  let value, drawn, from;
  const say = (v) => {
    value = +Math.min(max, Math.max(min, min + Math.round((v - min) / step) * step)).toFixed(3);
    number.textContent = value;
    number.ariaValueNow = value;
    number.classList.toggle("changed", value !== drawn);
  };
  const keep = () => {
    if (value === demo.form_number(key)) return;
    demo.set_form_number(key, value);
    showForm();
  };
  number.show = ([now, was, limits]) => {
    drawn = was;
    const like = $("form-like").value;
    const range = limits && limits[0] < limits[1] ? `${limits[0]} to ${limits[1]} for ${like}` : `always ${was} for ${like}`;
    number.title = `${label} (${key}): ${hint}\nDrawn as ${was}, ${range}. It can be ${min} to ${max}.`;
    say(now);
  };
  number.addEventListener("pointerdown", (e) => {
    number.setPointerCapture(e.pointerId);
    from = { x: e.clientX, value };
  });
  number.addEventListener("pointermove", (e) => from && say(from.value + ((e.clientX - from.x) * (max - min)) / 200));
  for (const type of ["pointerup", "pointercancel"]) {
    number.addEventListener(type, () => {
      from = null;
      keep();
    });
  }
  number.addEventListener("dblclick", () => {
    say(drawn);
    keep();
  });
  number.addEventListener("keydown", (e) => {
    const by = { ArrowUp: 1, ArrowRight: 1, ArrowDown: -1, ArrowLeft: -1 }[e.code];
    if (!by) return;
    e.preventDefault();
    say(value + by * step);
    keep();
  });
  return number;
}
const toggleRules = (open) => {
  $("rules").hidden = !open;
  showRules(kindOf[formText().split(":")[0]]);
};
$("rules-stop").addEventListener("click", () => toggleRules(false));
// What the plants of the huge scene are grown from.
const plants = () => JSON.parse(demo.plants());
$("plant").append(...plants().map(([name]) => new Option(name)));
/** Is the form shown already the plant's? */
function showPlanted() {
  const used = Object.fromEntries(plants())[$("plant").value] === formText();
  $("plant-as").disabled = used;
  $("plant-as").textContent = used ? "Planted" : "Plant as this";
}
/** Without a text, as usual. */
function setPlant(name, text) {
  let problem = "";
  try {
    demo.set_plant(name, text);
    showPlants();
  } catch (error) {
    problem = `${error}`;
  }
  $("plant-problem").textContent = problem;
  $("plant-problem").hidden = !problem;
}
function showPlants() {
  for (const [name, text] of plants()) $(`plant-${name}`).value = text;
  showPlanted();
}
for (const [name] of plants()) {
  const input = Object.assign(document.createElement("input"), { id: `plant-${name}`, spellcheck: false, title: "The form as text. Enter plants it." });
  input.addEventListener("change", () => setPlant(name, input.value.trim()));
  const label = Object.assign(document.createElement("label"), { htmlFor: input.id, textContent: name });
  const look = Object.assign(document.createElement("button"), { textContent: "Look", title: "Open it in the form scene." });
  look.addEventListener("click", () => {
    openForm(Object.fromEntries(plants())[name]);
    $("plant").value = name;
    $("scene").value = "form";
    apply();
    showPlanted();
  });
  const back = Object.assign(document.createElement("button"), { textContent: "↺", title: "As usual." });
  back.addEventListener("click", () => setPlant(name, ""));
  $("plant-forms").append(label, input, look, back);
}
$("plant").addEventListener("change", showPlanted);
$("plant-as").addEventListener("click", () => setPlant($("plant").value, formText()));
function openForm(text) {
  let problem = "";
  try {
    demo.set_form(text);
    showForm();
  } catch (error) {
    problem = `${error}`;
  }
  $("form-problem").textContent = problem;
  $("form-problem").hidden = !problem;
}
const drawn = () => openForm(`${$("form-like").value}:${$("form-seed").value}`);
$("form-like").addEventListener("change", drawn);
$("form-seed").addEventListener("change", drawn);
$("form-random").addEventListener("click", () => {
  $("form-seed").value = Math.floor(Math.random() * 1e6);
  drawn();
});
$("form-text").addEventListener("change", () => openForm($("form-text").value.trim()));
for (const button of document.querySelectorAll("[data-grow]")) button.addEventListener("click", () => demo.grow(button.dataset.grow));
const formButton = (says, text) => {
  const button = Object.assign(document.createElement("button"), { textContent: says, title: text });
  button.addEventListener("click", () => openForm(text));
  return button;
};
$("presets").append(...forms.presets.map(([name, text]) => formButton(name, text)));
let favourites = [];
try {
  favourites = JSON.parse(localStorage.getItem("favourites") ?? "[]");
} catch {
  // Private windows may refuse. They then last as long as the page.
}
function keepForms(list) {
  favourites = list;
  try {
    localStorage.setItem("favourites", JSON.stringify(list));
  } catch {}
  $("favourites").replaceChildren(...list.map((text) => {
    const row = Object.assign(document.createElement("div"), { className: "row" });
    const remove = Object.assign(document.createElement("button"), { textContent: "×", title: "Remove" });
    remove.addEventListener("click", () => keepForms(favourites.filter((f) => f !== text)));
    row.append(remove, formButton(text, text));
    return row;
  }));
}
keepForms(favourites);
$("form-keep").addEventListener("click", () => keepForms([...new Set([...favourites, formText()])]));

// The search tries seeds on workers, and shows the best as they are found.
const SEEDS = 2000;
const KEPT = 12;
let stopSearch = null;
$("search-go").addEventListener("click", () => {
  if (stopSearch) return stopSearch();
  const like = $("form-like").value;
  const from = +$("search-from").value;
  $("search-from").value = from + SEEDS;
  let [next, tried, best] = [from, 0, []];
  const count = Math.max(1, Math.min(8, (navigator.hardwareConcurrency ?? 2) - 1));
  const workers = Array.from({ length: count }, () => new Worker("search.js", { type: "module" }));
  const before = (a, b) => b.score - a.score || a.seed - b.seed;
  stopSearch = () => {
    for (const worker of workers) worker.terminate();
    stopSearch = null;
    showForm();
  };
  $("search-go").textContent = "Stop";
  $("found").replaceChildren();
  const give = (worker) => {
    // Pictures are made only of what can still be among the best.
    if (next < from + SEEDS) worker.postMessage({ like, seed: next++, beat: best[KEPT - 1]?.score ?? 0 });
  };
  for (const worker of workers) {
    worker.addEventListener("error", (e) => {
      stopSearch?.();
      $("search-said").textContent = `Error: ${e.message}`;
    });
    worker.addEventListener("message", ({ data }) => {
      if (!stopSearch) return;
      if (data.ready) return give(worker);
      tried++;
      $("search-said").textContent = `${tried} of ${SEEDS} from ${from}`;
      if (data.pixels) {
        const canvas = Object.assign(document.createElement("canvas"), { width: data.side, height: data.side });
        canvas.getContext("2d").putImageData(new ImageData(new Uint8ClampedArray(data.pixels), data.side), 0, 0);
        const button = formButton("", data.text);
        button.title = button.ariaLabel = `${data.text}, score ${data.score.toFixed(2)}`;
        button.append(canvas);
        best = [...best, { ...data, button }].sort(before).slice(0, KEPT);
        $("found").replaceChildren(...best.map((b) => b.button));
      }
      if (tried === SEEDS) return stopSearch();
      give(worker);
    });
  }
});

// The wall: pictures of trees. A click on one shows it, and others like it.
const TILES = 12;
let wall = { of: "all", turn: 0 };
let [past, wallers, waits] = [[], null, []];
$("wall-like").append(...JSON.parse(species()).map((name) => new Option(name)));
function showWall(next) {
  wall = next;
  const texts = JSON.parse(wallJson(wall.of, wall.turn, TILES));
  const one = wall.of.includes(":");
  const [like] = wall.of.split(":");
  // So that its species can be chosen too.
  $("wall-like").value = one ? "like" : like;
  $("wall-back").disabled = !past.length;
  $("wall-said").textContent = one ? `Others like the first: ${like}` : "Click one for others like it.";
  $("wall-tiles").replaceChildren(...texts.map((text) => {
    const tile = Object.assign(document.createElement("button"), { title: text, ariaLabel: text, ariaPressed: text === formText() });
    tile.addEventListener("click", () => {
      openForm(text);
      goTo({ of: text, turn: 0 });
    });
    return tile;
  }));
  waits = texts.map((text, i) => ({ text, i }));
  const count = Math.max(1, Math.min(8, (navigator.hardwareConcurrency ?? 2) - 1));
  wallers ??= Array.from({ length: count }, () => {
    const worker = Object.assign(new Worker("search.js", { type: "module" }), { free: false });
    worker.addEventListener("error", (e) => ($("wall-said").textContent = `Error: ${e.message}`));
    worker.addEventListener("message", ({ data: { text, i, of, turn, pixels, side } }) => {
      const tile = $("wall-tiles").children[i];
      // The wall may show others by now.
      if (pixels && of === wall.of && turn === wall.turn && tile?.title === text) {
        const picture = Object.assign(document.createElement("canvas"), { width: side, height: side });
        picture.getContext("2d").putImageData(new ImageData(new Uint8ClampedArray(pixels), side), 0, 0);
        tile.replaceChildren(picture);
      }
      worker.free = true;
      giveWork();
    });
    return worker;
  });
  giveWork();
}
function giveWork() {
  for (const worker of wallers) {
    if (!worker.free || !waits.length) continue;
    const { text, i } = waits.shift();
    worker.free = false;
    worker.postMessage({ wanted: { text, i, ...wall } });
  }
}
function goTo(next) {
  past.push(wall);
  showWall(next);
}
$("wall-like").addEventListener("change", () => goTo({ of: $("wall-like").value, turn: 0 }));
$("wall-back").addEventListener("click", () => showWall(past.pop()));
$("wall-others").addEventListener("click", () => goTo({ ...wall, turn: wall.turn + 1 }));
$("wall-this").addEventListener("click", () => goTo({ of: formText(), turn: 0 }));
// Only for who looks at it.
const wallSeen = () => $("scene").value === "form" && !wallers && showWall(wall);
$("scene").addEventListener("input", wallSeen);
wallSeen();
showForm();
showPlants();

// The generator as a flow of cards, from demo/src/flow.rs.
const steps = JSON.parse(Demo.steps());
const limits = new Map([
  ...JSON.parse(Demo.params()),
  ...biomes.flatMap(({ key, settings }) => settings.map((info) => ({ ...info, key: `${key}.${info.key}` }))),
].map((info) => [info.key, info]));
let trying = null;
let flow = null;
let flowKey = "";
let pointed = -1;
const numbers = [];
const biomeName = () => pages.find(({ key }) => key === flow?.biome)?.name ?? "";
for (const card of steps.cards) {
  const [column, row, wide] = card.at;
  const section = document.createElement("section");
  section.style.gridArea = `${row + 1} / ${column + 1} / auto / span ${wide}`;
  section.classList.toggle("last", column + wide === 4);
  const formula = document.createElement("p");
  for (const part of card.formula.split(/(\{[^}]+\})/)) {
    if (part[0] !== "{") {
      formula.append(part);
      continue;
    }
    const number = Object.assign(document.createElement("span"), { className: "number", role: "slider", tabIndex: 0 });
    number.dataset.key = part.slice(1, -1);
    numbers.push(number);
    formula.append(number);
  }
  card.canvas = document.createElement("canvas");
  card.canvas.addEventListener("pointermove", (e) => {
    pointed = Math.floor((e.offsetX / card.canvas.clientWidth) * flow.plots[0].after.length);
    drawCards();
  });
  card.canvas.addEventListener("pointerleave", () => {
    pointed = -1;
    drawCards();
  });
  section.append(Object.assign(document.createElement("h3"), { textContent: card.title, title: card.says }), formula, card.canvas);
  $("cards").append(section);
}
const keyOf = (number) => number.dataset.key.replace("@", `${flow.biome}.`);
/** Bring the cards up to date, if anything has changed. */
function updateCards() {
  if ($("flow").hidden || $("scene").value !== "huge") return;
  const metres = 2 ** +$("metres").value;
  const key = [demo.line(), metres, trying?.join("=")].join();
  if (key === flowKey) return;
  flowKey = key;
  flow = JSON.parse(demo.flow(metres, trying?.join("=") ?? ""));
  $("metres").nextElementSibling.value = metres < 1024 ? `${Math.round(metres)} m` : `${+(metres / 1024).toPrecision(3)} km`;
  for (const number of numbers) {
    const key = keyOf(number);
    const { min, max, label } = limits.get(key);
    const value = trying?.[0] === key ? trying[1] : demo.param(key);
    number.textContent = `${key.includes(".") ? `${biomeName()} ` : ""}${demo.describe(key, value)}`;
    Object.assign(number, { ariaValueMin: min, ariaValueMax: max, ariaValueNow: value, ariaLabel: label, title: `${label}: ${min} to ${max}` });
  }
  drawCards();
}
function drawCards() {
  steps.cards.forEach(({ canvas, shows }, n) => {
    const { before, after, solid, range: [lo, hi], strip } = flow.plots[n];
    const [w, h] = [canvas.clientWidth, canvas.clientHeight];
    Object.assign(canvas, { width: w * devicePixelRatio, height: h * devicePixelRatio });
    const g = canvas.getContext("2d");
    g.scale(devicePixelRatio, devicePixelRatio);
    g.fillStyle = "#0d1015";
    g.fillRect(0, 0, w, h);
    const bottom = strip.length ? h - 6 : h;
    const each = w / after.length;
    const y = (v) => bottom - ((v - lo) / (hi - lo)) * bottom;
    const column = (i, a, b, color, gap = -0.3) => {
      g.fillStyle = color;
      g.fillRect(i * each + gap, Math.min(a, b), each - 2 * gap, Math.abs(a - b));
    };
    const curve = (values, width, color) => {
      g.beginPath();
      values.forEach((v, i) => g.lineTo((i + 0.5) * each, y(v)));
      Object.assign(g, { lineWidth: width, strokeStyle: color });
      g.stroke();
    };
    const upright = (x, color) => {
      g.fillStyle = color;
      g.fillRect(x, 0, 1, h);
    };
    if (shows === "waves") return after.forEach((v, i) => column(i, bottom, y(Math.min(v, 2)) - 1, "#6096dc", 1));
    if ((shows === "height" || shows === "ground") && lo < 0 && hi > 0) {
      g.fillStyle = "#285aaa";
      g.fillRect(0, y(0), w, 1);
    }
    for (let i = 0; i < solid.length; i += 3) column(solid[i], y(solid[i + 1]), y(solid[i + 2]), "#786450");
    if (shows === "climate") curve(before, 1.5, "#f0785a");
    else if (before.length) {
      before.forEach((a, i) => Math.abs(after[i] - a) > (hi - lo) * 0.004 && column(i, y(a), y(after[i]), after[i] > a ? "#466e46" : "#78413c"));
      curve(before, 1, "#787878");
    }
    curve(after, 1.5, "#8cbefa");
    strip.forEach((v, i) => column(i, h - 5, h, shows === "climate" ? `rgb(${steps.colors[v]})` : `color-mix(in srgb, #ffc460 ${v * 100}%, #0d1015)`));
    upright(w / 2, "#fff3");
    Object.assign(g, { font: "10px system-ui, sans-serif", fillStyle: "#aab3c0", textBaseline: "top" });
    g.fillText(shows === "climate" ? "red: temperature, blue: moisture, 0 to 1" : `${hi.toFixed(0)} m`, 3, 2);
    if (pointed < 0 || pointed >= after.length) return;
    upright((pointed + 0.5) * each, "#fff9");
    Object.assign(g, { fillStyle: "#fff", textAlign: "right" });
    g.fillText(shows === "climate" ? `${before[pointed].toFixed(2)}, ${after[pointed].toFixed(2)}` : `${after[pointed].toFixed(0)} m`, w - 3, 2);
  });
}
/** Try a value: the curves follow. */
function attempt(key, value) {
  const { min, max, step } = limits.get(key);
  const nearest = min + Math.round((value - min) / step) * step;
  trying = [key, +Math.min(max, Math.max(min, nearest)).toFixed(3)];
  updateCards();
}
/** Keep it: the world follows. */
function keep() {
  if (trying && trying[1] !== demo.param(trying[0])) setParam(...trying);
  trying = null;
  updateCards();
}
for (const number of numbers) {
  let from = null;
  number.addEventListener("pointerdown", (e) => {
    number.setPointerCapture(e.pointerId);
    from = { key: keyOf(number), x: e.clientX, value: demo.param(keyOf(number)) };
  });
  number.addEventListener("pointermove", (e) => {
    if (!from) return;
    const { min, max } = limits.get(from.key);
    attempt(from.key, from.value + ((e.clientX - from.x) * (max - min)) / 200);
  });
  for (const type of ["pointerup", "pointercancel"]) {
    number.addEventListener(type, () => {
      from = null;
      keep();
    });
  }
  number.addEventListener("dblclick", () => {
    attempt(keyOf(number), limits.get(keyOf(number)).value);
    keep();
  });
  number.addEventListener("keydown", (e) => {
    const by = { ArrowUp: 1, ArrowRight: 1, ArrowDown: -1, ArrowLeft: -1 }[e.code];
    if (!by) return;
    e.preventDefault();
    const key = keyOf(number);
    attempt(key, demo.param(key) + by * limits.get(key).step);
    keep();
  });
}
const toggleCards = (open) => {
  $("flow").hidden = !open;
  flowKey = "";
  updateCards();
};
const toggleFunction = () => ($("scene").value === "form" ? toggleRules($("rules").hidden) : toggleCards($("flow").hidden));
$("function").addEventListener("click", toggleFunction);
$("stop").addEventListener("click", () => toggleCards(false));
$("metres").addEventListener("input", updateCards);
addEventListener("resize", () => flow && drawCards());
setInterval(updateCards, 200);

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
  $("views").previousElementSibling.hidden = !views.length;
  drawChecks();
  if (views.length) show(0);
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
// A world of Kota opens when its file is dropped on the page.
addEventListener("dragover", (e) => e.preventDefault());
addEventListener("drop", async (e) => {
  e.preventDefault();
  const [file] = e.dataTransfer.files;
  if (!file) return;
  try {
    demo.open(new Uint8Array(await file.arrayBuffer()));
    sync();
  } catch (error) {
    alert(`${file.name}: ${error}`);
  }
});
canvas.addEventListener("wheel", (e) => {
  e.preventDefault();
  demo.scroll(-Math.sign(e.deltaY));
}, { passive: false });

const held = new Set();
addEventListener("keydown", (e) => {
  if (e.ctrlKey || e.metaKey || e.altKey || e.target.matches("input, select, button, .number")) return;
  held.add(e.code);
  if (e.code === "F3") {
    e.preventDefault();
    toggleFunction();
  }
  if (e.code === "PageDown") turn(screen + !$("guide").hidden);
  if (e.code === "PageUp") turn(screen - !$("guide").hidden);
  if (e.code === "KeyV" && !e.repeat) {
    $("smooth").value = +$("smooth").value > 0 ? 0 : 1;
    apply();
  }
  if (e.code === "KeyM" && !e.repeat) {
    $("mode").selectedIndex = ($("mode").selectedIndex + 1) % 3;
    apply();
  }
  if (e.code === "KeyB") demo.throw_thing();
  if (e.code === "KeyX") demo.clear_things();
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
  if (document.hasFocus()) {
    for (const pad of navigator.getGamepads?.() ?? []) {
      // Of others it is not known which button is where.
      if (pad?.connected && pad.mapping === "standard") demo.hear_pad(pad.axes, pad.buttons.map((b) => b.value));
    }
  }
  const changed = demo.steer(axis("KeyD", "KeyA") * boost, axis("Space", "KeyC") * boost, axis("KeyW", "KeyS") * boost, seconds);
  if (changed) sync();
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
window.lohko = { demo, bench, renderer, screens };
// The address of a screen: #testbed or #testbed-3.
const [, number] = location.hash.match(/^#testbed(?:-(\d+))?$/) ?? [null];
if (location.hash.startsWith("#testbed")) turn((number ?? 1) - 1);
