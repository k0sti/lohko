// The page of one app at a web address of its own, such as that of a Kota space. Whoever serves it
// tells the files at /_lohko/files. What a person did is kept in their browser.
import { fetched, progress, waiting } from "./loading.js";

const $ = (id) => document.getElementById(id);
const here = location.pathname, EVERY = 30000;

/** Words, and a button for what can be done about them. */
function tell(words, button, then) {
  const part = document.createElement("section"), text = document.createElement("p"), element = document.createElement("button");
  part.className = "told";
  text.textContent = words;
  element.textContent = button;
  element.onclick = () => { part.remove(); then(); };
  part.append(text, element);
  $("running").before(part);
}

// How large the engine is, on the way and unpacked. `build-page.ts` fills it in.
const [SIZE, UNPACKED] = globalThis.ENGINE_SIZES;
$("about").textContent = "";
const bar = waiting("Loading the app", document.querySelector("main"));
const add = progress(bar, SIZE);
globalThis.bringEngine = () => fetched(new URL("./pkg/lohko_app_bg.wasm", import.meta.url), () => (length) => add((length / UNPACKED) * SIZE));

/** Not a plain import: if the engine can't be loaded, somebody has to say so. */
const { faults, onsave, running, start, stop } = await import("./app.js").catch((error) => {
  bar.remove();
  tell(globalThis.WebAssembly ? "The app can't be loaded. Is there a connection?" : "The app can't be loaded: this browser has no WebAssembly.", "Try again", () => location.reload());
  document.documentElement.dataset.ready = "";
  throw error;
});

/** One value for each address. Without a place for them, nothing is kept. */
const place = new Promise((done) => {
  try {
    const ask = indexedDB.open("lohko", 1);
    ask.onupgradeneeded = () => ask.result.createObjectStore("saves");
    ask.onsuccess = () => done(ask.result);
    ask.onerror = ask.onblocked = () => done(undefined);
  } catch {
    done(undefined);
  }
});
async function kept() {
  const base = await place;
  if (!base) return undefined;
  return new Promise((done, no) => {
    const get = base.transaction("saves").objectStore("saves").get(here);
    get.onsuccess = () => done(get.result?.text);
    // Not the same as no save, which the next one would take the place of.
    get.onerror = () => no(new Error("Your save can't be read. Load the page again."));
  });
}

// Other tabs with this app. The one that wrote last has the save, and the others leave it alone.
const others = new BroadcastChannel(`lohko ${here}`);
let base, last, behind = false;
others.onmessage = () => {
  if (!base || behind) return;
  behind = true;
  tell("This app was played in another tab since. What you do here is not kept.", "Go on from there", () => location.reload());
};
function keep() {
  if (behind) return;
  const text = base && running()?.save();
  if (!text || text === last) return;
  try {
    const put = base.transaction("saves", "readwrite");
    put.objectStore("saves").put({ text, at: Date.now() }, here);
    // Without this, it would be lost when the page is closed before the answer.
    put.commit();
    last = text;
    others.postMessage(0);
  } catch (error) {
    console.warn(`Not saved: ${error.message}`);
  }
}
/** From now on, what happens is kept. Not before, or an app that didn't open would lose it. */
async function keeping() {
  keys();
  base = await place;
  // Only what happens from here on is worth a new save.
  last = running()?.save();
  onsave(keep);
  // In a tab behind others nobody plays, and one in front may have the app too.
  setInterval(() => { if (!document.hidden) keep(); }, EVERY);
  // The page may never hear more than this, as on a phone.
  document.addEventListener("visibilitychange", () => { if (document.hidden) keep(); });
  addEventListener("pagehide", () => { if (!document.hidden) keep(); });
}

/** The app opens without its save, so the save is to blame. */
function sorry(again) {
  stop();
  $("running").hidden = true;
  tell("Your save is from another version and can't be opened.", "Start from the beginning", again);
}

async function files() {
  const at = decodeURIComponent(here).replace(/^\/|\/$/g, "");
  // An app that `export.ts` has put together has its files beside the page.
  const answer = await fetch(document.documentElement.dataset.files ?? `/_lohko/files?at=${encodeURIComponent(at)}`);
  if (!answer.ok) throw new Error(answer.status === 404 ? "There is no app here any more." : `The server answered ${answer.status}.`);
  const all = await answer.json();
  await Promise.all([all.app, ...all.kits].flatMap((folder) => folder.sounds.map(async (sound) => {
    const got = await fetch(sound[1]);
    if (!got.ok) throw new Error(`${folder.folder}/${sound[0]} can't be read.`);
    sound[1] = await got.blob();
  })));
  return all;
}

/** What the keys do, for who has them. An app has no other place that surely tells it. */
function keys() {
  const { actions } = JSON.parse(running().about()), all = document.createElement("details"), list = document.createElement("dl");
  const name = (key) => ({ ArrowLeft: "←", ArrowRight: "→", ArrowUp: "↑", ArrowDown: "↓" })[key] ?? key.replace(/^(Key|Digit)/, "");
  for (const { hint, keys } of actions) if (keys.length) {
    const what = document.createElement("dt"), by = document.createElement("dd");
    what.textContent = hint;
    by.textContent = keys.map(name).join(" ");
    list.append(by, what);
  }
  if (!list.children.length) return;
  const title = document.createElement("summary");
  title.textContent = "Keys";
  all.id = "keys";
  all.open = true;
  all.append(title, list);
  // A click must not take the keys from the app.
  title.onclick = () => setTimeout(() => $("picture").focus());
  $("running").append(all);
}

async function open() {
  try {
    const [{ app, kits, faults: found }, saved] = await Promise.all([files(), kept()]);
    if (found.length) return faults(found.join("\n"));
    if (await start(app, kits, saved)) return await keeping();
    if (!saved || !(await start(app, kits))) return;
    sorry(async () => { if (await start(app, kits)) await keeping(); });
  } catch (error) {
    faults(error.message);
  } finally {
    bar.remove();
    document.documentElement.dataset.ready = "";
  }
}
await open();
