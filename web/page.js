// The page of one app at a web address of its own, such as that of a Kota space. Whoever serves it
// tells the files at /_lohko/files. What a person did is kept in their browser.
import { faults, onsave, running, start, stop } from "./app.js";

const $ = (id) => document.getElementById(id);
const here = location.pathname, EVERY = 30000;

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
  return new Promise((done) => {
    const get = base.transaction("saves").objectStore("saves").get(here);
    get.onsuccess = () => done(get.result?.text);
    get.onerror = () => done(undefined);
  });
}

let base, last;
function keep() {
  const text = base && running()?.save();
  if (!text || text === last) return;
  try {
    const put = base.transaction("saves", "readwrite");
    put.objectStore("saves").put({ text, at: Date.now() }, here);
    // Without this, it would be lost when the page is closed before the answer.
    put.commit();
    last = text;
  } catch (error) {
    console.warn(`Not saved: ${error.message}`);
  }
}
/** From now on, what happens is kept. Not before, or an app that didn't open would lose it. */
async function keeping() {
  base = await place;
  onsave(keep);
  setInterval(keep, EVERY);
  // The page may never hear more than this, as on a phone.
  document.addEventListener("visibilitychange", () => { if (document.hidden) keep(); });
  addEventListener("pagehide", keep);
}

/** The app opens without its save, so the save is to blame. */
function sorry(again) {
  stop();
  $("running").hidden = true;
  const part = document.createElement("section"), text = document.createElement("p"), button = document.createElement("button");
  text.textContent = "Your save is from another version and can't be opened.";
  button.textContent = "Start from the beginning";
  button.onclick = () => { part.remove(); again(); };
  part.append(text, button);
  $("running").before(part);
}

async function files() {
  const at = decodeURIComponent(here).replace(/^\/|\/$/g, "");
  const answer = await fetch(`/_lohko/files?at=${encodeURIComponent(at)}`);
  if (!answer.ok) throw new Error(answer.status === 404 ? "There is no app here any more." : `The server answered ${answer.status}.`);
  const all = await answer.json();
  await Promise.all([all.app, ...all.kits].flatMap((folder) => folder.sounds.map(async (sound) => {
    const got = await fetch(sound[1]);
    if (!got.ok) throw new Error(`${folder.folder}/${sound[0]} can't be read.`);
    sound[1] = await got.blob();
  })));
  return all;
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
    if (!running()) $("about").textContent = "";
    document.documentElement.dataset.ready = "";
  }
}
await open();
