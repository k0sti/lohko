// The page around the app of lohko.app. The app asks for files in a folder `Page`, and gets from
// here what only a page has: its address and size, the clipboard, and other pages.
import { openSpace } from "/space.js";

const root = document.documentElement;
const { titles, plays, sizes } = JSON.parse(document.getElementById("pages").textContent);
const engine = new URL("/app.html", location.href).href;

/** Shows in `place` how much of `total` bytes has come. */
function progress(place, total) {
  const bar = place.querySelector("progress"), words = place.querySelector("small"), status = place.querySelector("[role=status]");
  const mb = (n) => (n / 1e6).toFixed(1);
  let got = 0;
  const add = (n) => {
    got = Math.min(got + n, total);
    bar.value = got / total;
    const all = got > total - 1;
    place.classList.toggle("all", all);
    words.textContent = all ? "Starting …" : `${mb(got)} of ${mb(total)} MB`;
  };
  status.textContent = place.dataset.what;
  add(0);
  return add;
}

/** Bytes at an address. `add` hears of each part, in the `size` that they have on the way. */
async function get(url, size, add) {
  const answer = await fetch(url);
  if (!answer.ok) throw new Error(`${url}: ${answer.status}`);
  const bytes = await answer.arrayBuffer();
  add(size);
  return bytes;
}

const files = (folder, add) => {
  let all;
  return {
    list: async () => Object.keys(all = await (await fetch(`${folder}/files.json`)).json()),
    // Large pictures come with their width and height, and are not in the bar.
    later: () => Object.fromEntries(Object.entries(all).filter(([, size]) => Array.isArray(size))),
    read: (path) => Array.isArray(all[path]) ? get(`${folder}/${path}`, 0, () => {}) : get(`${folder}/${path}`, all[path], add),
  };
};

// The engine is here once, for the pages and all examples.
let engineHere;
const hears = new Set();
function wasm(add) {
  hears.add(add);
  return engineHere ??= (async () => {
    const answer = await fetch("/pkg/lohko_app_bg.wasm");
    if (!answer.ok) throw new Error(`the engine: ${answer.status}`);
    const parts = [], from = answer.body.getReader();
    let length = 0;
    for (;;) {
      const { done, value } = await from.read();
      if (done) break;
      parts.push(value);
      length += value.length;
      // It is unpacked here already, so its own length tells how much has come.
      for (const hear of hears) hear((value.length / sizes.unpacked) * sizes.engine);
    }
    const all = new Uint8Array(length);
    let at = 0;
    for (const part of parts) { all.set(part, at); at += part.length; }
    hears.clear();
    return all.buffer;
  })().catch((error) => { engineHere = undefined; hears.clear(); throw error; });
}

const here = () => {
  const name = location.pathname.split("/").find(Boolean) ?? "home";
  return name in titles ? name : "home";
};
const now = () => `${here()}\n${innerWidth}\n${innerHeight}`;
let told, waiting;
function tell() {
  document.title = titles[here()];
  if (!waiting || now() === told) return;
  told = now();
  waiting({ text: told, version: "1" });
  waiting = undefined;
}
addEventListener("resize", tell);
addEventListener("popstate", () => { leave(); tell(); });

async function copy(text) {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    // Where the clipboard is only for the frame that has the focus.
    const area = Object.assign(document.createElement("textarea"), { value: text });
    document.body.append(area);
    area.select();
    const done = document.execCommand("copy");
    area.remove();
    document.querySelector("#stage iframe").focus();
    if (!done) throw new Error("the browser doesn't let this page copy");
  }
}

let world;
function leave() {
  if (!root.classList.contains("playing")) return;
  root.classList.remove("playing");
  world?.remove();
  document.querySelector("#stage iframe").focus();
}
async function play(id) {
  const example = plays[id];
  if (!example) throw new Error(`there is no example \`${id}\``);
  // The key that opened it may come once more before the example has the focus.
  if (root.classList.contains("playing")) return;
  const stage = document.getElementById("world"), keys = stage.querySelector("p");
  const wait = stage.querySelector(".wait");
  stage.querySelector("h2").textContent = example.title;
  keys.textContent = "";
  wait.hidden = false;
  const add = progress(wait, example.size); // The engine is here, as the pages use it.
  root.classList.add("playing");
  world = Object.assign(document.createElement("iframe"), { title: example.title });
  stage.append(world);
  const own = world;
  try {
    await openSpace(own, { engine, wasm: () => wasm(() => {}), files: files(`/apps/${id}`, add), kits: async () => [], allow: async () => [] });
    if (own !== world) return;
    wait.hidden = true;
    own.focus();
    keys.replaceChildren(...example.keys.map(([key, hint]) => {
      const one = document.createElement("span"), name = document.createElement("kbd");
      name.textContent = key;
      one.append(name, hint);
      return one;
    }));
  } catch (error) {
    if (own !== world) return;
    wait.hidden = true;
    keys.textContent = `It can't be opened: ${error.message}`;
  }
}

const docs = {
  list: async () => [],
  read: async (path) => {
    if (path === "Page/now") return { text: (told = now()), version: "1" };
    if (path !== "Page/next") return { text: null, version: null };
    // It asks this when it has drawn the page of this address. The answer comes when there is something new.
    root.classList.add("ready");
    return new Promise((done) => { waiting = done; tell(); });
  },
  write: async (path, text) => {
    if (path === "Page/at" && text in titles) {
      if (text !== here()) history.pushState(null, "", text === "home" ? "/" : `/${text}/`);
      document.title = titles[text];
      told = now();
    } else if (path === "Page/copy") await copy(text);
    else if (path === "Page/play") play(text);
    else if (path === "Page/open" && /^(https:\/\/|app\.html$)/.test(text)) open(new URL(text, engine), "_blank", "noopener");
    else throw new Error(`there is no \`${path}\``);
    return { version: "1" };
  },
};

if (root.classList.contains("app")) {
  const frame = document.querySelector("#stage iframe");
  document.querySelector("#world button").onclick = leave;
  const add = progress(document.querySelector("#stage .wait"), sizes.engine + sizes.app);
  try {
    await openSpace(frame, { engine, wasm: () => wasm(add), files: files("/app", add), kits: async () => [], allow: async () => ["Page"], docs });
    frame.focus();
  } catch (error) {
    // The same pages are here as text.
    console.error(error);
    root.classList.remove("app");
  }
}
