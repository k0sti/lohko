// Opens apps from a folder of the person and shows their trees. All texts of an app go in as
// text, never as HTML.

import { engine as bringing, waiting } from "./loading.js";
import { chat, retryDelay, cameraFeed } from "./chat.js";
import { audioBuffer, easing, meter, tuning, frameBudget, gpuClock, routeYaw, routeReport } from "./meter.js";
import { trip_bar, trips } from "./trip.js";
import { bubbles } from "./bubbles.js";
import { tabs } from "./tabs.js";

const $ = (id) => document.getElementById(id);
const make = (tag, text = "", ...inner) => {
  const element = document.createElement(tag);
  element.textContent = text;
  element.append(...inner);
  return element;
};
const STEP = 1000 / 60;
// The page around may bring the engine too: a frame without an origin has no cache to find it in.
const given = parent !== window && location.hash === "#inside-given";
const inside = given || (parent !== window && location.hash === "#inside");
let bring;
const brought = given && new Promise((done) => { bring = done; });
const LINES = 200;
// A page that is only for one world, whose link holds an invitation. It shows no more than that.
const visit = globalThis.lohkoRoom?.visit ?? new URLSearchParams(location.hash.slice(1)).get("visit");
// A page of one app at an address of its own: see page.js.
const single = document.documentElement.classList.contains("page");
let app, picture, actions = [], timer = 0;
export const running = () => app;
/** What to do when a script asks to save. */
let saving;
export const onsave = (then) => { saving = then; };

// What the person said of themselves on some page here: a name, and a card for the apps. Apps know
// what is in it, such as how they want to look.
let me = { name: "", card: "" };
try { me = { ...me, ...JSON.parse(localStorage.getItem("lohko:me") ?? "{}") }; } catch {}
/** At once, also in the middle of a game, and on this computer also later. */
export function introduce(name, card) {
  me = { name: name.trim().slice(0, 30), card };
  if (app && about_me) {
    app.introduce(me.name, me.card);
    if (line) line.name = me.name;
    words.called(me.name);
    talk();
    wake();
  }
  try { localStorage.setItem("lohko:me", JSON.stringify(me)); } catch {}
}
// The panel of the page around, about who one is: { element, name() }. It is only there in a game.
let about_me;
export function profile(panel) {
  if (about_me) panels.remove("you");
  about_me = panel;
  if (panel) panels.add({ id: "you", title: "You", element: panel.element, changed: panel.changed });
  words.draw();
}
/** What the menu of an app can do with the account on this server: `login` and `logout`. */
export const account = async (what) => server && (await server).obey(app.person_of(keys) ?? 1, what);
/** Tells the app of the person with the keys something, as `on_machine` with `about` 'server'. */
export function say(value) {
  app?.tell_server(app.person_of(keys) ?? 1, JSON.stringify(value));
  if (line) talk();
  wake();
}

/** A small square of the picture that is drawn next, as an address: from the middle at `x` and `y`, both
    parts of the whole, and as wide as `part` of its height. */
export function photo({ x, y, part, size }) {
  return new Promise((done) => { photos.push({ x, y, part, size, done }); draw(); });
}
const photos = [];
function takes(canvas, from = photos) {
  for (const { x, y, part, size, done } of from.splice(0)) {
    const small = Object.assign(document.createElement("canvas"), { width: size, height: size }), wide = canvas.height * part;
    const pen = small.getContext("2d");
    pen.imageSmoothingQuality = "high";
    pen.drawImage(canvas, canvas.width * x - wide / 2, canvas.height * y - wide / 2, wide, wide, 0, 0, size, size);
    done(small.toDataURL("image/webp", 0.85));
  }
}

/** The engine. After a crash it can't be used again, and a new one is made. */
let module, WebApp, code, made = 0;
/** What comes of an address or an answer, so that a worker can have the same engine: see `ahead`. */
async function compiled(from) {
  if (from instanceof WebAssembly.Module) return from;
  const answer = await (from instanceof URL ? fetch(from) : from);
  if (!(answer instanceof Response)) return WebAssembly.compile(answer);
  if (!answer.ok) throw new Error(`The engine: ${answer.status}`);
  // While it comes, if it is said to be what it is.
  const known = answer.headers.get("Content-Type")?.split(";")[0] === "application/wasm";
  return known ? WebAssembly.compileStreaming(answer) : WebAssembly.compile(await answer.arrayBuffer());
}
async function engine() {
  // A page of its own around this one shows how far it is. So does the page around a frame.
  const own = !inside && !globalThis.bringEngine && waiting("Loading the engine", $("running").parentElement);
  try {
    module = await import(`./pkg/lohko_app.js?${made++}`);
    const url = new URL("./pkg/lohko_app_bg.wasm", import.meta.url);
    code = await compiled(await (given ? brought : globalThis.bringEngine?.() ?? (own ? bringing(own, url) : url)));
    await module.default({ module_or_path: code });
  } finally {
    if (own) own.remove();
  }
  WebApp = module.WebApp;
  try {
    picture = new module.WebPicture($("picture"));
    if (new URLSearchParams(location.search).get("look") === "0") picture.effects(false);
    const omit = new URLSearchParams(location.search).get("omit");
    if (omit) picture.omit(omit);
    groundWorker?.stop();
    triedGround = false;
  } catch {
    picture = undefined; // Without WebGL2 there is the tree still.
  }
}

let groundWorker, triedGround = false;
function startGround(view) {
  triedGround = true;
  if (new URLSearchParams(location.search).get("landWorker") === "0") return;
  let worker, timer;
  function stop() {
    clearTimeout(timer);
    worker?.terminate();
    groundWorker = undefined;
    if (picture === view) view.background(false);
  }
  try {
    worker = new Worker(new URL("./grower.js", import.meta.url), { type: "module" });
    worker.onerror = event => { event.preventDefault(); stop(); };
    worker.onmessageerror = stop;
    let pending = 0;
    function watch() {
      clearTimeout(timer);
      if (pending) timer = setTimeout(stop, 10000);
    }
    worker.onmessage = ({ data: { job, bytes } }) => {
      if (picture !== view) return stop();
      pending--;
      watch();
      view.chunk_received(job, bytes);
      draw();
    };
    worker.postMessage({ module: code });
    view.background(true);
    groundWorker = {
      stop,
      send() {
        try {
          const recipe = view.land_recipe();
          if (recipe) worker.postMessage({ recipe, hardTrees: new URLSearchParams(location.search).get("omit") === "trees" }, [recipe.buffer]);
          const keys = view.chunk_requests();
          for (let i = 0; i < keys.length; i += 5) {
            if (++pending === 1) watch();
            worker.postMessage({ job: keys.slice(i, i + 5) });
          }
        } catch { stop(); }
      },
    };
  } catch { stop(); }
}

let modelWorker;
function startModels(session) {
  modelWorker?.stop();
  if (new URLSearchParams(location.search).get("modelWorker") !== "1") return;
  let worker, timer, pending = 0;
  function stop() {
    clearTimeout(timer);
    worker?.terminate();
    modelWorker = undefined;
    if (app === session) session.model_stop();
  }
  function watch() {
    clearTimeout(timer);
    if (pending) timer = setTimeout(stop, 10000);
  }
  try {
    const models = session.model_files();
    if (!models) return;
    worker = new Worker(new URL("./grower.js", import.meta.url), { type: "module" });
    worker.onerror = event => { event.preventDefault(); stop(); };
    worker.onmessageerror = stop;
    worker.onmessage = ({ data: { model, bytes } }) => {
      if (app !== session) return stop();
      pending--;
      watch();
      session.model_received(model, bytes);
      draw();
    };
    worker.postMessage({ module: code });
    worker.postMessage({ models }, [models.buffer]);
    modelWorker = {
      stop,
      send() {
        try {
          for (let model; (model = session.next_model());) {
            if (++pending === 1) watch();
            worker.postMessage({ model }, [model.buffer]);
          }
        } catch { stop(); }
      },
    };
  } catch { stop(); }
}

let growers;
/**
 * Grows the forms of trees that take long in workers, for a page whose game has a land. The land has
 * those that have come at once, and grows the others itself when it needs them, which it also does
 * where there can't be workers. Gives how many have come once no more do.
 */
export const ahead = () => growers ??= (async () => {
  let next = 0, came = 0;
  const all = module.trees_ahead();
  const grower = () => new Promise((ends) => {
    const worker = new Worker(new URL("./grower.js", import.meta.url), { type: "module" });
    const end = () => { worker.terminate(); ends(); };
    const more = () => {
      while (next < all && module.has_tree(next)) next++;
      if (next < all) worker.postMessage({ number: next++ }); else end();
    };
    worker.onerror = (event) => { event.preventDefault(); end(); };
    worker.onmessage = ({ data: { number, packed } }) => {
      // The engine may have crashed meanwhile. The one after it takes them as well.
      try { if (packed && module.tree_grown(number, packed)) came++; more(); } catch { end(); }
    };
    worker.postMessage({ module: code });
    more();
  });
  // The page itself and the picture need some of the computer, too.
  const count = navigator.hardwareConcurrency > 4 ? 2 : 1;
  await Promise.allSettled(Array.from({ length: count }, grower));
  return came;
})();

/** Folders with app.toml or share.toml, however deep the chosen one holds them. */
async function folders(files) {
  const paths = files.map((f) => [f.webkitRelativePath || f.name, f]);
  const all = [];
  for (const [path] of paths) {
    const [, folder, name] = /^(.*?)\/?(app\.toml|share\.toml)$/.exec(path) ?? [];
    if (name) all.push({ path: folder, folder: folder.split("/").pop(), kit: name === "share.toml", texts: {}, sounds: [] });
  }
  // nodes/app.toml is a node of the app around it, not another app.
  const inside = (path, a) => path.startsWith(`${a.path}/`);
  const outer = all.filter((a) => !all.some((b) => inside(a.path, b)));
  for (const [path, file] of paths) {
    const own = outer.find((a) => inside(path, a));
    if (own && /\.(toml|json|koto)$/.test(path)) {
      // More than the engine takes is enough for it to say so.
      own.texts[path.slice(own.path.length + 1)] = await file.slice(0, 1 << 17).text();
    } else if (own && /\.(ogg|wav|png|ttf|figure|land)$/.test(path)) {
      own.sounds.push([path.slice(own.path.length + 1), file]);
    }
  }
  return outer.sort((a, b) => a.folder.localeCompare(b.folder));
}

export function faults(text) {
  $("faults").querySelector("ul").replaceChildren(...text.split("\n").map((line) => make("li", "", make("code", line))));
  $("faults").hidden = false;
}

/** What the engine throws is a fault of the app, or the engine has crashed. */
async function crashed(error) {
  app = undefined;
  stop();
  $("running").hidden = true;
  faults(`The engine stopped: ${error.message}`);
  await engine();
}

// Of several that are asked for soon after each other, the last one counts.
let starts = 0;
/** True if it runs. If not, its faults are shown. */
export async function start(files, kits, saved) {
  const own = ++starts;
  leave();
  stop();
  $("faults").hidden = $("running").hidden = true;
  document.title = "Lohko apps";
  $("about").textContent = files.folder;
  const sounds = new module.WebSounds();
  for (const { folder, sounds: own } of [files, ...kits]) for (const [path, file] of own) {
    sounds.add(folder, path, new Uint8Array(await file.arrayBuffer()));
  }
  if (own !== starts) return false;
  for (const { folder, later = [] } of [files, ...kits]) for (const [path, width, height] of later) sounds.later(folder, path, width, height);
  try {
    const texts = [files, kits].map((all) => JSON.stringify(all));
    app = saved ? WebApp.open(...texts, saved, sounds) : new WebApp(...texts, crypto.getRandomValues(new Uint32Array(1))[0], sounds);
  } catch (error) {
    return error instanceof WebAssembly.RuntimeError ? crashed(error) : faults(error.message);
  }
  app.introduce(me.name, me.card);
  await opened();
  return !!app;
}

/** A small app of the page on a canvas of its own, beside the one that runs: such as how one looks. It
    hears `say` as that one does, and stays until `end`. */
export async function beside_it(files, canvas) {
  const all = await folders(files), sounds = new module.WebSounds(), own = [];
  for (const { folder, sounds: more } of all) for (const [path, file] of more) sounds.add(folder, path, new Uint8Array(await file.arrayBuffer()));
  let small = new WebApp(JSON.stringify(all.find((a) => !a.kit)), JSON.stringify(all.filter((a) => a.kit)), 1, sounds), glass, last = 0, time = performance.now();
  const end = () => {
    if (!small) return;
    for (const it of [glass, small]) try { it?.free(); } catch {}
    small = glass = undefined;
    canvas.getContext("webgl2")?.getExtension("WEBGL_lose_context")?.loseContext();
  };
  try { glass = new module.WebPicture(canvas); small.sit("keys", "Keyboard"); } catch (error) { end(); throw error; }
  const paints = (now) => {
    if (!small) return;
    requestAnimationFrame(paints);
    // Half as often as the game beside it, which needs the graphics card more.
    if (now - last < 30 || !canvas.clientWidth) return;
    last = now;
    try {
      for (time = Math.max(time, now - 200); time < now; time += STEP) small.step();
      const sharp = Math.min(devicePixelRatio, 2), [width, height] = [canvas.clientWidth, canvas.clientHeight].map((n) => Math.round(n * sharp));
      if (canvas.width !== width || canvas.height !== height) Object.assign(canvas, { width, height });
      glass.draw(small, sharp, 0, 0, 3, 1, 0);
      if (own.length) takes(canvas, own);
    } catch (error) { console.warn("Beside the game:", error); end(); }
  };
  requestAnimationFrame(paints);
  return {
    say(value) { small?.tell_server(1, JSON.stringify(value)); },
    photo: (what) => new Promise((done) => { own.push({ ...what, done }); }),
    end,
  };
}

/** Shows an app that is there now. */
// The person's own files, for apps that ask for some. A page gets them folder by folder: which one
// stands for `Lists` is up to the person. In a frame, the page around it has them.
let own = new Map();
function asks() {
  own = new Map();
  const all = Object.entries(JSON.parse(app.asks())), reasons = single ? [] : Object.entries(JSON.parse(app.reasons()) ?? {});
  // Who comes in has read that they will hear others.
  $("asks").hidden = inside || !!visit || !(all.length + reasons.length);
  $("speak").hidden = !(visit && reasons.some(([name]) => name === "voice"));
  if (visit) for (const [name] of reasons) if (name === "voice") allow(name, true);
  $("why").replaceChildren(...reasons.map(([name, why]) => make("li", why, make("small", ` (${WHAT[name] ?? name})`))));
  $("asks").querySelector(".row").replaceChildren(...reasons.map(([name]) => {
    const element = make("button", `Allow ${name}`);
    element.ariaPressed = false;
    element.onclick = () => {
      const yes = element.ariaPressed !== "true";
      element.ariaPressed = yes;
      allow(name, yes);
    };
    return element;
  }), ...all.map(([name, writes]) => {
    const words = () => own.has(name) ? `Stop using ${name}` : `Let it ${writes ? "read and write" : "read"} ${name}…`;
    const element = make("button", words());
    element.onclick = async () => {
      const here = app;
      if (own.has(name)) own.delete(name);
      else if (!window.showDirectoryPicker) return $("log").append(make("code", "This browser can't let a page use a folder. Chrome and Edge can."));
      else try {
        const folder = await showDirectoryPicker({ id: "lohko", mode: writes ? "readwrite" : "read" });
        if (app !== here) return;
        own.set(name, folder);
      } catch { return; } // They changed their mind.
      element.textContent = words();
      app.allow(name, own.has(name));
      wake();
    };
    return element;
  }));
}
const WHAT = {
  voice: "all who are in the world get what your microphone hears, and you hear them",
  speech: "it speaks, and listens to your microphone when it asks for that, until you stop. What you say goes to the machine that runs the app, and can go from there to a service that writes it down",
  mind: "what you say or write to it can go to a language model",
};
const allowed = new Set();
function allow(name, yes) {
  if (!app) return;
  allowed[yes ? "add" : "delete"](name);
  app.allow(name, yes);
  if (name === "voice") voices(yes);
  if (name === "speech" && !yes) deaf();
  wake();
}
const MOST_TEXT = 1 << 20;
async function fulfil(wish) {
  const path = wish.path ?? wish.folder;
  const [name, folder] = [...own].find(([n]) => path === n || path.startsWith(`${n}/`)) ?? [];
  if (!folder) return { refused: "it is not allowed any more" };
  const parts = path.slice(name.length + 1).split("/").filter(Boolean);
  const last = wish.do === "list" ? undefined : parts.pop();
  const missing = (e) => { if (e.name === "NotFoundError") return null; throw e; };
  try {
    let at = folder;
    for (const part of parts) at = at && await at.getDirectoryHandle(part, { create: wish.do === "write" }).catch(missing);
    if (wish.do === "list") {
      const names = [];
      if (at) for await (const [n, { kind }] of at.entries()) if (!n.startsWith(".")) names.push(kind === "directory" ? `${n}/` : n);
      return { listed: { names: names.sort() } };
    }
    const file = await (at && await at.getFileHandle(last).catch(missing))?.getFile();
    if (file?.size > MOST_TEXT) return { refused: `\`${path}\` is too large` };
    const text = file ? new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(await file.arrayBuffer()) : null;
    const version = text === null ? null : module.version_of(text);
    if (wish.do === "read") return { read: { text, version } };
    if (version !== (wish.version ?? null)) return { refused: `\`${path}\` has changed meanwhile` };
    const out = await (await at.getFileHandle(last, { create: true })).createWritable();
    await out.write(wish.text);
    await out.close();
    return { written: { version: module.version_of(wish.text) } };
  } catch (error) {
    return { refused: `\`${path}\`: ${error.message}` };
  }
}
function errands() {
  const here = app;
  for (const { number, wish, listen, transcribe, room } of JSON.parse(app.errands())) {
    const answer = (answer) => {
      if (app !== here) return;
      if (answer.said) app.spoken(number, answer.said);
      else app.answer(number, JSON.stringify(answer));
      wake();
    };
    if (room) enter(room);
    else if (listen) hear().then((sound) => [sound, ""], (error) => [undefined, error.message]).then((all) => { if (app === here) { app.listened(number, ...all); talk(); wake(); } });
    else if (transcribe) serviced({ transcribe: letter(app.heard(number)) }).then(answer);
    else if (around) around.postMessage({ t: "wish", number, wish });
    else (["say", "ask"].includes(wish.do) ? serviced({ wish }) : fulfil(wish)).then(answer);
  }
}

// Speech and language models, if the server of this page has some. It keeps the keys.
const services = inside ? Promise.resolve([]) : fetch("services").then((r) => r.ok ? r.json() : { able: [] }).then(({ able }) => able).catch(() => []);
/** In base 64. */
function letter(bytes) {
  let text = "";
  for (let at = 0; at < bytes.length; at += 8192) text += String.fromCharCode(...bytes.subarray(at, at + 8192));
  return btoa(text);
}
async function serviced(what) {
  try {
    const reply = await fetch("services", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(what) });
    if (!reply.ok) return { refused: "it did not work" };
    const { said, answer } = await reply.json();
    return said ? { said: Uint8Array.from(atob(said), (c) => c.charCodeAt(0)) } : answer;
  } catch {
    return { refused: "it did not work" };
  }
}

// The microphone is on only while the app listens, or while the person is in the room of voices.
let ears = 0;
async function microphone(take) {
  await sounding();
  const stream = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true } });
  const close = ear(stream, take);
  return { track: stream.getAudioTracks()[0], close: () => { close(); stream.getTracks().forEach((t) => t.stop()); } };
}
/** Takes the samples of a stream, until it is closed. */
function ear(stream, take) {
  const from = audio.createMediaStreamSource(stream), node = new AudioWorkletNode(audio, "ear", { numberOfOutputs: 0 });
  ears++;
  audio.resume();
  node.port.onmessage = ({ data }) => take(data);
  from.connect(node);
  return () => { node.port.onmessage = null; from.disconnect(); ears--; };
}
/** What the person says until they stop, as a WAV file. */
async function hear() {
  await sounding();
  const listener = new module.WebListener(audio.sampleRate);
  let own, quit, over = false;
  try {
    return await new Promise((done, fail) => {
      hears.add(quit = () => fail(new Error("it is not allowed any more")));
      microphone((samples) => {
        if (over || !listener.hear(samples)) return;
        const sound = listener.take();
        if (sound) done(sound); else fail(new Error("nothing was said"));
      // The browser may have asked the person for so long that nobody waits any more.
      }).then((m) => { if (over) m.close(); else own = m; }, fail);
    });
  } finally {
    over = true;
    hears.delete(quit);
    own?.close();
    listener.free();
  }
}
const hears = new Set();
/** Stops listening to what someone says. */
function deaf() {
  for (const quit of [...hears]) quit();
}

// The voices of others, each from where they stand. The host says where the room is.
let room, asked = 0, speaks = !visit;
function voices(yes) {
  clearInterval(asked);
  room?.leave();
  room = undefined;
  if (!yes || !line) return;
  const ask = () => { if (!room) { app?.enter(); talk(); } };
  asked = setInterval(ask, 5000);
  ask();
}
async function enter({ address, token }) {
  if (room || !allowed.has("voice")) return;
  const here = app, there = new Map();
  let over = false;
  const own = room = { leave() {
    if (over) return;
    over = true;
    own.out?.leave();
    own.microphone?.close();
    for (const person of [...there.keys()]) gone(person);
    if (app === here) app.loud(0);
    if (room === own) room = undefined;
  } };
  const gone = (person) => {
    there.get(person)?.close();
    there.delete(person);
    if (app === here) { app.voice(person, undefined); listen(); }
  };
  // Their microphone is sent only while they want it, and is closed otherwise.
  let level = 0, turn = 0;
  own.speak = async () => {
    const mine = ++turn, late = () => over || mine !== turn;
    const old = own.microphone;
    own.microphone = undefined;
    old?.close();
    if (old && own.out) await own.out.hush(old.track);
    if (app === here) { app.loud(level = 0); talk(); }
    if (!speaks || late()) return;
    const next = await microphone((samples) => {
      const loud = Math.min(1, Math.hypot(...samples) / Math.sqrt(samples.length) / 0.12);
      level = Math.max(loud, level - samples.length / audio.sampleRate * 2, 0);
      if (app === here && !late()) { app.loud(level); talk(); }
    });
    // They may have changed their mind while the browser asked.
    if (late()) return next.close();
    own.microphone = next;
    if (own.out) await own.out.speak(next.track);
  };
  const silent = (error) => { $("log").append(make("code", `No microphone: ${error.message}`)); };
  try {
    if (!visit) await own.speak().catch(silent);
    if (over) return;
    const { enter } = await import("./pkg/voice.js");
    if (over) return;
    const out = await enter({
      address, token, gone, over: own.leave,
      came(person, track) {
        gone(person);
        const live = new module.WebLive(audio.sampleRate), stream = new MediaStream([track]);
        // Chrome gives the samples of someone else only if something plays them, too.
        const player = Object.assign(new Audio(), { srcObject: stream, muted: true });
        player.play().catch(() => {});
        const close = ear(stream, (samples) => live.push(samples));
        there.set(person, { close: () => { close(); player.srcObject = null; live.free(); } });
        if (app === here) { app.voice(person, live.copy()); listen(); }
      },
    });
    if (over) return out.leave();
    own.out = out;
    if (visit) $("line").textContent = "";
    if (own.microphone) await out.speak(own.microphone.track);
    // It was turned on before, and the room is another one now.
    else if (visit && speaks) await own.speak().catch((error) => { silent(error); mute(); });
  } catch (error) {
    $("log").append(make("code", `No voices: ${error.message}`));
    if (visit) $("line").textContent = "Voices don't work now. Trying again…";
    own.leave();
  }
}

/** Turns the microphone on or off, and always shows which. */
function mute() {
  speaks = false;
  const button = $("speak");
  button.ariaPressed = false;
  button.textContent = "Microphone is off";
}
$("speak").onclick = async () => {
  if (speaks) { mute(); return room?.speak(); }
  speaks = true;
  $("speak").ariaPressed = true;
  $("speak").textContent = "Microphone is ON";
  try {
    await sounding();
    await room?.speak();
  } catch (error) {
    mute();
    $("line").textContent = `There is no microphone: ${error.message}`;
  }
};

async function opened() {
  gauge.history.reset();
  const about = JSON.parse(app.about());
  document.title = `${about.name} · Lohko`;
  $("about").textContent = `${about.name}, version ${about.version}`;
  actions = about.actions;
  // One with a button on the glass is always there. An axis has keys, a gamepad or the stick.
  $("actions").replaceChildren(...actions.filter((a) => !a.axis).map(button));
  $("ways").textContent = actions.filter((a) => a.axis && a.keys.length).map((a) => `${a.hint}: ${a.keys.join(" and ")}`).join(" · ");
  $("stick").hidden = !actions.some((a) => a.touch?.startsWith("stick"));
  app.able(around ? around.able : await services);
  const reasons = JSON.parse(app.reasons()) ?? {}, sounds = about.sounds || "voice" in reasons || "speech" in reasons;
  $("hearing").hidden = !sounds;
  if (sounds) await speakers();
  $("log").replaceChildren(...about.notes.map((note) => make("code", note)));
  $("running").hidden = false;
  if (visit) $("join").hidden = true;
  asks();
  picture?.clear();
  Object.assign(look, START);
  if (!line) { keys = app.sit("keys", "Keyboard"); mouse = app.sit("mouse", "Mouse"); }
  glass = $("stick").hidden ? 0 : app.sit("touch", "Touch screen");
  pads.clear();
  asking ||= requestAnimationFrame(ask);
  show();
  wake();
}

// The way to the host of a shared app. It is made anew whenever it breaks.
const SILENCE = 15000, LAST = 3;       // what the last part of a large message begins with: PARTS in together.rs
let line, watch = 0;
/** Why this page can't go to such an address, if it can't. Browsers let a safe page only to safe
    ones, and a page from a server with rooms only goes to those. */
function barred(link) {
  let url;
  try { url = new URL(link); } catch { return; }
  const own = ["127.0.0.1", "localhost", "[::1]"].includes(url.hostname);
  if (server ? url.origin === ROOMS.replace(/^http/, "ws") : location.protocol !== "https:" || url.protocol === "wss:" || own) return;
  return "A page in a browser can't go to that computer. Ask its owner to open the game through a server, and to send the link, which begins with https://.";
}
export function join(link, name) {
  const [address, code] = link.trim().split(/#(.*)/s);
  const why = barred(address);
  if (why) return faults(why);
  starts++;
  leave();
  stop();
  $("faults").hidden = $("running").hidden = true;
  if (!/^wss?:\/\/[^/]/.test(address) || !code) return faults("An invitation looks like ws://192.168.1.5:7777/#letters.");
  // Whoever comes back from this page is the same person, also after it was loaded again.
  let key = sessionStorage.getItem("key");
  if (!key) sessionStorage.setItem("key", key = [...crypto.getRandomValues(new Uint8Array(16))].map((b) => b.toString(16).padStart(2, "0")).join(""));
  app = WebApp.guest(code, name.trim().slice(0, 30), key);
  app.introduce(name.trim().slice(0, 30), me.card);
  keys = app.sit("keys", "Keyboard");
  mouse = app.sit("mouse", "Mouse");
  const own = line = { address, code, failures: 0, game: server ? crypto.randomUUID() : undefined, name: name.trim().slice(0, 30) }, session = app;
  $("line").textContent = "Looking for the host…";
  kept(address).then((files) => {
    if (line !== own || app !== session) return;
    if (files) try { app.remember(files); } catch (error) { if (error instanceof WebAssembly.RuntimeError) return leave(), crashed(error); }
    call();
  });
}
// The files of a world stay in the browser, so that whoever comes back only waits for what has
// changed. The host says whether they are the right ones. Not every page may keep something.
const KEPT = "lohko-worlds", MANY = 4;
const kept_at = (address) => new URL(`./kept-world?of=${encodeURIComponent(address)}`, location.href).href;
async function kept(address) {
  try {
    const found = await (await caches.open(KEPT)).match(kept_at(address));
    return found && new Uint8Array(await found.arrayBuffer());
  } catch { /* It comes from the host then. */ }
}
async function keep(address, files) {
  try {
    const all = await caches.open(KEPT), at = kept_at(address);
    // What was kept last is last.
    await all.delete(at);
    const old = await all.keys();
    for (const one of old.slice(0, Math.max(0, old.length - MANY + 1))) await all.delete(one);
    await all.put(at, new Response(files));
  } catch { /* There may be no room. */ }
}
function call() {
  const own = line, session = app;
  $("line").textContent = "Looking for the host…";
  const socket = own.socket = new WebSocket(own.address);
  socket.binaryType = "arraybuffer";
  const heard = () => { clearTimeout(watch); watch = setTimeout(() => socket.close(), SILENCE); };
  socket.onopen = () => {
    if (line !== own) return;
    heard();
    if (own.game) socket.send("chat " + own.game);
    app.connected();
    talk();
  };
  // Making the world of what has come keeps the page busy for a while, so that it says so first.
  let later, waiting = [], rests = 0;
  const gathered = new MessageChannel();
  gathered.port1.onmessage = takes_all;
  socket.onmessage = ({ data }) => {
    if (line !== own || app !== session) return socket.close();
    heard();
    if (later) return void later.push(data);
    if (app.ready()) {
      // What has come meanwhile is in the line before this message, so that all of it is taken in at once.
      if (waiting.push(data) > 1) return;
      const rest = document.hidden ? 0 : rests - performance.now();
      if (rest > 1) setTimeout(() => gathered.port2.postMessage(0), rest);
      else gathered.port2.postMessage(0);
      return;
    }
    if (new Uint8Array(data, 0, 1)[0] !== LAST) return void takes_in(data);
    later = [data];
    coming(true);
    // A page that nobody sees draws nothing.
    Promise.race([new Promise((done) => requestAnimationFrame(() => setTimeout(done))), new Promise((done) => setTimeout(done, 100))]).then(() => {
      const all = later;
      later = undefined;
      for (const data of all) if (line === own && app === session) takes_in(data);
    });
  };
  /** How much of the world has come, for this page and for one around the engine. */
  function coming(making = false) {
    const [got, total] = app.coming();
    if (!total) return;
    $("line").textContent = making ? "Making the world…" : `The world is coming: ${(got / 1e6).toFixed(1)} of ${(total / 1e6).toFixed(1)} MB`;
    dispatchEvent(new CustomEvent("lohko-coming", { detail: { got, total, making } }));
  }
  function fails(error) {
    if (error instanceof WebAssembly.RuntimeError) return leave(), crashed(error);
    leave();
    stop();
    $("running").hidden = true;
    if (!globalThis.lohkoRoom?.refused(error.message)) faults(error.message);
  }
  /** Of a world that is there already. The steps of who is here are run again once, after the last one. */
  function takes_all() {
    const all = waiting;
    waiting = [];
    if (!all.length || line !== own || app !== session) return;
    try {
      const began = performance.now();
      // When the app itself comes anew, more is to be done for each.
      while (all.length && app.ready()) { gauge.packet(performance.now()); app.take_in(new Uint8Array(all.shift())); }
      app.settle();
      const now = performance.now(), took = now - began;
      // Running the steps again may take a third of the time. If it took all of it, pictures would come
      // late, more steps would wait for an answer, and it would take longer still.
      rests = now + took * 2;
      gauge.history.hear(took);
    } catch (error) { return fails(error); }
    for (const data of all) if (line === own && app === session) takes_in(data);
    if (line !== own || app !== session) return;
    talk();
    wake();
  }
  async function takes_in(data) {
    gauge.packet(performance.now());
    const was = app.ready();
    try {
      const began = performance.now();
      app.hear(new Uint8Array(data));
      gauge.history.hear(performance.now() - began);
    } catch (error) { return fails(error); }
    if (!app.ready()) coming();
    if (!was && app.ready()) {
      own.failures = 0;
      startModels(session);
      const files = app.files_to_keep();
      if (files) keep(own.address, files);
      $("line").textContent = visit ? "" : "You are in the world of someone else.";
      if (!own.opened) { own.opened = true; if (beside(own)) words.enter(() => beside(own), own.code, own.name, own.game); await opened(); }
      else {
        // The app may have come anew, and then it knows nothing of this person's choices.
        app.able(await services);
        if (app === session) for (const name of allowed) app.allow(name, true);
      }
    }
    talk();
    wake();
  }
  socket.onclose = () => {
    takes_all();
    gathered.port1.close();
    if (line !== own) return;
    clearTimeout(watch);
    // Nobody waits for what is said now, and the host may have another room when it is back.
    if (app === session) app.lost();
    room?.leave();
    deaf();
    $("line").textContent = "The connection is gone. Trying again…";
    own.again = setTimeout(call, retryDelay(own.failures++));
    if (globalThis.lohkoRoom) globalThis.lohkoRoom.lost();
    else if (server) server.then((all) => all.lost());
  };
}
/** Where the chat of that world is, if its server has one. */
function beside({ address }) {
  return server ? address.replace(/\/socket$/, "/chat") : globalThis.lohkoChat;
}
// Since when they play beside panels, and whether the app had the mouse before those were used.
let since = 0, mouse_was = false;
let redrawn = false;
/** Lets the mouse go, and gives true if the app had it. */
function lets_go() {
  const had = locked();
  dispatchEvent(new Event("blur"));
  if (had) { freed = true; document.exitPointerLock(); }
  return had;
}
/** All panels are in tabs, also those that the app draws. Tab shows them and frees the mouse, and
    gives the mouse back, with what is open still there. */
/** Alt and a number is for the tabs, unless the app has a use of its own for Alt. */
const counts = () => !actions.some((a) => a.keys.some((key) => key.startsWith("Alt")));
const writes = (element) => element === writing || !!element?.closest?.("input, textarea, select, [contenteditable]");
const panels = tabs({
  counts,
  free: lets_go,
  back(had) {
    $("picture").focus();
    // What the app says of the mouse can still be from before it knew.
    if (had && mouse_was && !panels.points) lock();
  },
  plays(yes) {
    since = performance.now();
    app?.rest(yes);
    if (app) say({ Map: { play: { Flag: yes } } });
    flat();
  },
  moved: dock,
  drawn() {
    if (redrawn) return;
    redrawn = true;
    queueMicrotask(() => { redrawn = false; words.draw(); });
  },
  turned(node, open) { app?.turn(node, open); flat(); },
});
let docked = "[]";
/** Tells the app where its panels are on the picture. */
function dock() {
  if (!app?.ready()) return;
  const { left, top } = $("picture").getBoundingClientRect();
  const now = JSON.stringify(panels.docks().map(([node, at]) => [node, at && [at[0] - left, at[1] - top, at[2], at[3]]]));
  if (now === docked) return;
  docked = now;
  app.dock(now);
  draw();
}
let listed = "[]";
/** The app has other panels, or shows others. */
function lists() {
  const now = app?.ready() ? app.panels() : "[]";
  if (now === listed) return;
  listed = now;
  const keys_of = (action) => actions.find((a) => a.name === action)?.keys[0]?.replace(/^Key|^Digit/, "");
  panels.app(JSON.parse(now).map((panel) => ({ ...panel, letter: panel.key && keys_of(panel.key), element: globalThis.lohkoPanels?.[panel.page]?.element })));
}
// What pages have in panels of the app instead of what it would draw, and what they were told last.
const heard_by = new Map();
let looked = 0;
function pages(now) {
  if (!globalThis.lohkoPanels || now - looked < 80) return;
  looked = now;
  for (const panel of JSON.parse(listed)) {
    const page = globalThis.lohkoPanels[panel.page];
    if (page?.element.isConnected) for (const name of page.reads) {
      const value = app.look(panel.node, name), key = `${panel.page} ${name}`;
      if (value === undefined || heard_by.get(key) === value) continue;
      heard_by.set(key, value);
      page.show(name, JSON.parse(value));
    }
  }
}
addEventListener("keydown", (e) => {
  if (!app || e.ctrlKey || e.metaKey || e.isComposing) return;
  if (e.altKey) {
    // By its place on the keyboard, as Alt can write another sign. Browsers on Linux would go to their own tab with it.
    // So a number without a tab here does nothing.
    if (!/^Digit[1-9]$/.test(e.code) || e.shiftKey || e.getModifierState("AltGraph") || !counts() || writes(e.target)) return;
    e.preventDefault();
    e.stopPropagation();
    const id = panels.of_place(+e.code.slice(5));
    if (id && !e.repeat) panels.turn(id, !panels.is_on(id));
    return;
  }
  // In an app without panels it goes from one thing to the next, as everywhere, unless the page around
  // has some, and an app can have a use of its own for it.
  if (e.code === "Tab" && (panels.shown || ((panels.has_app || locked() || about_me) && !app.is_button("Tab") && !actions.some((a) => a.keys.includes("Tab"))))) {
    if (e.shiftKey && panels.shown && e.target !== $("picture") && e.target !== writing) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.shiftKey) { if (panels.shown) panels.focus(); return; }
    if (e.repeat) return;
    if (!panels.shown) panels.show(true);
    else if (panels.playing) panels.use(true);
    else {
      if (holds) panels.play(); else panels.show(false);
      if (panels.playing && mouse_was && !panels.points && !locked()) { freed = true; lock(); }
    }
  } else if (e.key === "Escape" && panels.shown && !panels.playing && !panels.app_on && (e.target === $("picture") || e.target === document.body)) {
    e.preventDefault();
    e.stopPropagation();
    panels.show(false);
  } else if (/^F\d+$/.test(e.key) && panels.of_number(+e.key.slice(1)) && !["F1", "F2", "F3"].includes(e.key)) {
    // Wherever one writes, the function key of a tab opens and closes it, where that has its place.
    e.preventDefault();
    e.stopPropagation();
    const id = panels.of_number(+e.key.slice(1));
    if (!e.repeat) panels.turn(id, !panels.is_on(id));
  } else if (!e.repeat && (e.target === $("picture") || e.target === document.body)) {
    // The key of a panel moves its tab, without waiting for what the app says.
    const action = actions.find((a) => a.keys.includes(e.code)), id = action && panels.of_key(action.name);
    if (!id) return;
    e.preventDefault();
    e.stopPropagation();
    panels.turn(id, !panels.is_on(id));
  }
}, true);
// Over the heads of people is what they said last.
let drawn_at = 0;
const above = bubbles({
  sees: (player) => player && picture && app?.ready() && !$("picture").hidden ? picture.words_of(app, player, drawn_at) : [],
  calm: () => calm.matches,
  reserve(pixels) {
    document.body.style.setProperty("--below-panels", pixels ? pixels + "px" : "");
    panels.pushed();
  },
  room() {
    if (cameraFeed) return { area: { left: 36, top: 100, w: innerWidth - 72, h: innerHeight - 200 }, taken: [] };
    const beside = (side) => { const all = panels.shown && document.querySelector(`#tabs .${side}`); return all?.firstChild ? all.offsetWidth + 12 : 0; };
    const left = beside("left") + 16, right = innerWidth - beside("right") - 16, top = 60, bottom = innerHeight - (innerHeight > 500 ? 116 : 70);
    // The lines of the chat that are still there.
    const lines = [...document.querySelectorAll("#chat:not(.open, [hidden]) .lines p:not(.old)")].map((line) => line.getBoundingClientRect()).filter((r) => r.width);
    const [x, y] = [Math.min(...lines.map((r) => r.left)), Math.min(...lines.map((r) => r.top))];
    return { area: { left, top, w: Math.max(right - left, 0), h: Math.max(bottom - top, 0) },
      taken: lines.length ? [{ left: x, top: y, w: Math.max(...lines.map((r) => r.right)) - x, h: Math.max(...lines.map((r) => r.bottom)) - y }] : [] };
  },
});
const words = chat({
  bubbles: above,
  tabs: panels,
  player: () => keys && app?.person_of(keys),
  // The page around has a picture of one's avatar, and knows whether its game brings one to others.
  face: () => globalThis.lohkoFace?.() ?? "",
  goes: () => globalThis.lohkoGoes,
  me: () => about_me && { name: about_me.name(), open: () => panels.turn("you", !panels.is_on("you"), true) },
  // The page around knows how one gets to talk there. A server with rooms has accounts.
  way() {
    const own = globalThis.lohkoWay?.(!line);
    if (own) return own;
    if (!line) return { text: "You play alone, so nobody would hear you. Join a world to write and talk with others." };
    if (!beside(line)) return { text: "This world has no chat." };
    return { text: "Sign in to write and talk with the others.", ...(server && { name: "Sign in", act: () => account("login") }) };
  },
  // A key is for what has the focus in the app, for its own actions, or a button of a gamepad.
  taken: (code) => !app?.ready() || app.busy() || panels.app_on || app.is_button(code) || actions.some((a) => a.keys.includes(code)),
  free: lets_go,
  back(had) {
    $("picture").focus();
    if (had && app?.grabs() && !panels.shown) lock();
  },
  switches: () => [{ name: "Sound", on: $("loud").ariaPressed === "true", act: () => $("loud").click() },
    ...(document.fullscreenEnabled ? [{ name: "Full screen", on: !!document.fullscreenElement, act: () => document.fullscreenElement ? document.exitFullscreen() : full() }] : [])],
});
/** On a touch screen the open panels hide the stick and the buttons, so they close as the whole screen is taken. */
function full() {
  if (matchMedia("(pointer: coarse)").matches) panels.show(false);
  document.documentElement.requestFullscreen().catch(() => {});
}
document.addEventListener("fullscreenchange", () => words.draw());
/** Sends what people here have done. */
function talk() {
  if (line?.socket?.readyState !== WebSocket.OPEN) return;
  const began = performance.now();
  for (const bytes of app.say()) line.socket.send(bytes);
  gauge.history.hear(performance.now() - began);
}
export function leave() {
  words.leave();
  const old = line;
  line = undefined;
  clearTimeout(watch);
  clearTimeout(old?.again);
  old?.socket?.close();
  $("line").textContent = "";
}
$("join").onsubmit = async (e) => {
  e.preventDefault();
  const link = $("link").value.trim();
  join(server && (await server).socket(link) || link, $("name").value);
};

export function stop() {
  modelWorker?.stop();
  voices(false);
  deaf();
  allowed.clear();
  clearTimeout(timer);
  timer = 0;
  const old = app;
  app = undefined;
  lists();
  gauge.here(false);
  holds = false;
  trip(0, [], undefined, 0);
  trip_shown();
  docked = "[]";
  heard_by.clear();
  old?.free();
  mixer?.free();
  mixer = undefined;
}

// The mixer of the engine makes the samples here, a little ahead, and speaker.js plays them.
const PART = 512;
let aheadOfSpeaker;
let audio, speaker, mixer, sent = 0;
let ready;
function sounding() {
  return ready ??= (async () => {
    audio = new AudioContext({ latencyHint: "interactive" });
    await audio.audioWorklet.addModule(new URL("speaker.js", import.meta.url));
    speaker = new AudioWorkletNode(audio, "speaker", { numberOfInputs: 0, outputChannelCount: [2] });
    speaker.port.onmessage = ({ data }) => pour(data);
    speaker.connect(audio.destination);
  })();
}
async function speakers() {
  try {
    await sounding();
    aheadOfSpeaker = audioBuffer();
    mixer = new module.WebMixer(audio.sampleRate);
    mixer.mute($("loud").ariaPressed !== "true");
  } catch (error) {
    mixer = undefined;
    $("log").append(make("code", `No sound: ${error.message}`));
  }
}
function pour(played) {
  if (mixer?.sounds()) {
    const wanted = audio.sampleRate * aheadOfSpeaker(played, audio.sampleRate);
    for (; sent - played < wanted; sent += PART) speaker.port.postMessage(mixer.fill(PART));
  } else if (sent === played && !ears) audio.suspend();
}
function listen() {
  if (!app || !mixer) return;
  mixer.listen(app, picture?.eye(look.yaw, look.pitch, look.far) ?? []);
  // Browsers let a page sound only after the person has done something on it.
  if (mixer.sounds() && audio.state !== "running") audio.resume();
}
$("loud").onclick = () => {
  const loud = $("loud").ariaPressed !== "true";
  $("loud").ariaPressed = loud;
  mixer?.mute(!loud);
};

function button(action) {
  const element = make("button", action.hint);
  element.append(action.keys.length ? make("small", `  ${action.keys.join(", ")}`) : "");
  element.onpointerdown = (e) => { element.setPointerCapture(e.pointerId); press(action, true); };
  element.onpointerup = element.onpointercancel = () => press(action, false);
  // Enter and Space on the button itself, and assistive tools, which only click.
  element.onclick = (e) => { if (!e.detail) { press(action, true); press(action, false); } };
  action.element = element;
  return element;
}

function press(action, down) {
  if (!app || !!action.down === down) return;
  action.down = down;
  action.element.classList.toggle("held", down);
  app.press(action.name, down);
  talk();
  wake();
}

// What people hold goes to the engine as it is, and the engine makes actions of it.
let keys = 0, glass = 0, mouse = 0;
const held = new Set(), pads = new Map();
function feel(device, control, far) {
  if (!app || !device) return;
  app.feel(device, control, far);
  talk();
  wake();
}
for (const [event, down] of [["keydown", true], ["keyup", false]]) {
  addEventListener(event, (e) => {
    if (e.repeat || !e.code || e.target === writing) return;
    // The canvas has asked already.
    if (down && e.target !== $("picture") && flatKey(e)) return;
    // A button has its own use for keys, and the browser for those with Ctrl.
    if (down && (e.target instanceof HTMLButtonElement || e.ctrlKey || e.altKey || e.metaKey)) return;
    if (!down && !held.has(e.code)) return;
    held[down ? "add" : "delete"](e.code);
    for (const action of actions) if (action.keys.includes(e.code)) {
      e.preventDefault();
      action.element?.classList.toggle("held", down);
    }
    if (down && app?.is_button(e.code)) e.preventDefault();
    feel(keys, e.code, +down);
  });
}
addEventListener("blur", () => {
  actions.forEach((action) => press(action, false));
  for (const code of held) feel(keys, code, 0);
  held.clear();
  letGo();
  document.querySelectorAll(".held").forEach((e) => e.classList.remove("held"));
});

/** Gamepads tell nothing by themselves, so they are asked, also while the app sleeps. */
const NAMES = ["south", "east", "west", "north", "left-bumper", "right-bumper", "left-trigger", "right-trigger", "view", "menu",
  "left-stick", "right-stick", "up", "down", "left", "right", "home"];
const AXES = ["left-stick-x", "left-stick-y", "right-stick-x", "right-stick-y"];
let asking = 0;
// With a gamepad, a press on the left stick opens the bar of everything. While it is there the cross
// goes from one button to the next, south presses it, and east or the stick closes it all.
let padded = false;
const taken_by = new Set();
function pads_in(yes) {
  padded = yes;
  document.body.classList.toggle("padded", yes);
}
const pressable = () => ["#live button", "#tabs [role=tab], #tabs .body.own :is(button, input, select)"].flatMap((all) => [...document.querySelectorAll(all)]).filter((b) => b.offsetParent !== null && !b.disabled);
function chooses(name) {
  if (padded && (!panels.shown || panels.playing) && $why()?.hidden !== false) pads_in(false);
  if (name === "left-stick" && document.getElementById("live")?.hidden === false && !actions.some((a) => a.pad === name)) {
    if (padded && panels.whole) { pads_in(false); panels.show(false); }
    else { if (!panels.whole) panels.everything(); pads_in(true); pressable()[0]?.focus(); }
    return true;
  }
  if (!padded) return false;
  const way = { left: -1, up: -1, right: 1, down: 1 }[name], all = pressable(), at = all.indexOf(document.activeElement);
  if (way) all[(Math.max(at, way < 0 ? 0 : -1) + way + all.length) % all.length]?.focus();
  else if (name === "south") {
    const on = document.activeElement;
    // A tab hears keys and pointers, and a click without one, as from a screen reader.
    if (all.includes(on)) on.click();
    // A panel that the app draws is used with the gamepad as the app has it.
    if (panels.app_on) pads_in(false);
  } else if (name === "east") {
    const why = $why();
    if (why && !why.hidden) why.querySelector("button:last-child").click();
    else { pads_in(false); panels.show(false); }
  }
  return true;
}
const $why = () => document.querySelector("#live .why");
function ask() {
  asking = 0;
  const there = [...navigator.getGamepads()].filter((p) => p?.connected && p.mapping === "standard");
  for (const [index, own] of pads) if (!app || !there.some((p) => p.index === index)) {
    app?.rise(own.device);
    pads.delete(index);
    wake();
  }
  if (!app) return;
  for (const pad of there) {
    if (!pads.has(pad.index)) {
      pads.set(pad.index, { device: app.sit("gamepad", pad.id), was: {} });
      wake();
    }
    const { device, was } = pads.get(pad.index);
    const now = [...pad.buttons.slice(0, NAMES.length).map((b, i) => [NAMES[i], b.value]),
      ...pad.axes.slice(0, 4).map((a, i) => [AXES[i], i % 2 ? -a : a])];
    for (const [name, far] of now) if ((was[name] ?? 0) !== far) {
      const goes = far > 0.5 && !((was[name] ?? 0) > 0.5);
      was[name] = far;
      // What was pressed for the app is let go there, too.
      if (goes && chooses(name)) taken_by.add(name);
      if (taken_by.has(name)) { if (far < 0.3) taken_by.delete(name); }
      else if (!padded || far < 0.3) feel(device, name, far);
    }
  }
  if (there.length) asking = requestAnimationFrame(ask);
}
for (const event of ["gamepadconnected", "gamepaddisconnected"]) addEventListener(event, () => { asking ||= requestAnimationFrame(ask); });
function rumble() {
  const all = app.rumbles();
  for (let i = 0; i < all.length; i += 4) {
    const [person, low, high, seconds] = all.slice(i, i + 4);
    for (const [index, { device }] of pads) if (app.person_of(device) === person) {
      const motor = navigator.getGamepads()[index]?.vibrationActuator;
      motor?.playEffect?.("dual-rumble", { duration: seconds * 1000, strongMagnitude: low, weakMagnitude: high })?.catch(() => {});
    }
  }
}

// The game's touch buttons prevent the default press to send a key. On
// some browsers this also prevents :active, even while the finger stays down.
for (const event of ["pointerdown", "pointerup", "pointercancel", "pointerout"]) {
  $("touch")?.addEventListener(event, (e) => e.target.closest("button")?.classList.toggle("held", event === "pointerdown"));
}

// Only the finger that took the stick moves it. Opening panels or switching
// apps may take it away before we get a pointerup.
let steering;
function releaseStick() {
  if (steering === undefined) return;
  steering = undefined;
  $("stick").firstElementChild.style.translate = "";
  feel(glass, "touch-x", 0);
  feel(glass, "touch-y", 0);
}
addEventListener("blur", releaseStick);
function stick(e) {
  if (e.type === "pointerdown" && steering === undefined) {
    $("stick").setPointerCapture(e.pointerId);
    steering = e.pointerId;
  }
  if (steering !== e.pointerId) return;
  if (e.type !== "pointerdown" && e.type !== "pointermove") return releaseStick();
  const box = $("stick").getBoundingClientRect();
  let [x, y] = [(e.clientX - box.left) / box.width * 2 - 1, 1 - (e.clientY - box.top) / box.height * 2];
  const far = Math.max(1, Math.hypot(x, y));
  [x, y] = [x / far, y / far];
  $("stick").firstElementChild.style.translate = `${x * 40}px ${-y * 40}px`;
  feel(glass, "touch-x", x);
  feel(glass, "touch-y", y);
}
for (const event of ["pointerdown", "pointermove", "pointerup", "pointercancel", "lostpointercapture"]) $("stick").addEventListener(event, stick);

// Steps are taken only while there is something to do. Then the page rests.
let next = 0;
function wake() {
  if (timer || !app) return;
  next = performance.now();
  timer = setTimeout(run);
  draw();
}
function run() {
  timer = 0;
  let changed = false;
  const now = performance.now();
  // A page that was hidden for long, or draws slowly, doesn't try to catch up with all of it.
  next = Math.max(next, now - 250);
  try {
    app.tune(tuning.between, tuning.ahead, tuning.loose, tuning.buffer);
    for (; next <= now && app.awake(); next += STEP) changed = app.step() || changed;
    gauge.history.step(performance.now() - now);
    if (gauge.open) gauge.step(performance.now() - now);
    tell();
  } catch (error) {
    return crashed(error);
  }
  if (app.wants_save()) saving?.();
  errands();
  if (!obey()) return;
  rumble();
  listen();
  show(changed);
  if (app.awake()) timer = setTimeout(run, Math.max(0, next - performance.now()));
}

// A server with rooms, if the page has one: <meta name="lohko-rooms" content="https://play.example.org">.
// An app here can ask for a room there, and goes to rooms of no other server.
const ROOMS = document.querySelector('meta[name="lohko-rooms"]')?.content;
// If this page is from that server itself, the menu of the app can do all of that: see server.js.
const server = ROOMS === location.origin && import("./server.js").then(({ tools }) => tools({
  session: () => app,
  game: () => JSON.parse(app.about()).id,
  at: () => line?.address,
  join,
  called: () => me.name,
  /** The person is signed in now, and comes in anew as who they are. */
  again() {
    if (!line) return;
    words.enter(() => beside(line), line.code, line.name, line.game);
    line.socket?.close();
  },
  /** The room has another link. Who loses the connection comes back by that one. */
  moved(socket, invite) {
    if (line) line.address = socket.split("#")[0];
    globalThis.lohkoRoom?.moved(invite);
  },
  /** There is no such room any more. */
  over() { leave(); stop(); $("running").hidden = true; dispatchEvent(new Event("lohko-closed")); },
  wake: () => { talk(); wake(); },
}));
/** Shows a page of that server beside this one, as only that one knows who the person is. */
function toRooms(person, address) {
  const page = window.open(address, "_blank");
  if (page) page.opener = null;
  else app.tell_failed(person, `Open this in your browser: ${address}`);
}
// What scripts want of this computer. Another page around this one can end the app by `lohko-quit`.
const place = () => `lohko:kept:${JSON.parse(app.about()).id}`;
function here(person) {
  let kept = "";
  // Some frames have no store of their own.
  try { kept = localStorage.getItem(place()) ?? ""; } catch {}
  app.tell_here(person, kept, !!document.fullscreenElement, document.fullscreenEnabled, !!ROOMS && !server && !line, !!server && !globalThis.lohkoRoom?.foreign, globalThis.lohkoRoom?.invitation ?? "");
}
/** False if this app is no longer here. */
function obey() {
  for (const [person, what, { List: [first, second] = [] }] of JSON.parse(app.orders())) {
    if (what === "recall") here(person);
    else if (what === "keep") try { localStorage.setItem(place(), JSON.stringify(first)); } catch {}
    else if (what === "copy") navigator.clipboard?.writeText(first?.Text ?? "").catch(() => {});
    else if (what === "full") {
      const done = first?.Flag ? document.documentElement.requestFullscreen() : document.fullscreenElement && document.exitFullscreen();
      const session = app;
      Promise.resolve(done).catch(() => {}).then(() => { if (app === session) { here(person); wake(); } });
    } else if (what === "quit") {
      if (dispatchEvent(new Event("lohko-quit", { cancelable: true }))) location.reload();
      return false;
    } else if (what === "server") {
      // A game from the computer of someone else has nothing to do with the account.
      if (server && !globalThis.lohkoRoom?.foreign) server.then((all) => all.obey(person, first?.Text, second?.Int));
    } else if (what === "join" && server && /^https:/.test(first?.Text?.trim() ?? "")) {
      server.then((all) => all.visit(person, first.Text.trim(), second?.Text?.trim()));
    } else if (what === "host") {
      if (ROOMS && !line) toRooms(person, `${ROOMS}/?${new URLSearchParams({ game: JSON.parse(app.about()).id })}`);
    } else if (what === "join" && ROOMS && first?.Text?.trim().startsWith(`${ROOMS}/play#`)) {
      toRooms(person, first.Text.trim());
    } else if (what === "join") {
      const why = barred(first?.Text?.trim() ?? "");
      if (why) { app.tell_failed(person, why); continue; }
      if (/^wss?:\/\/[^/]+.*#./.test(first?.Text?.trim() ?? "")) { join(first.Text, second?.Text ?? ""); return false; }
      app.tell_failed(person, "An invitation looks like ws://192.168.1.5:7777/#letters.");
    }
  }
  return true;
}

// The picture. It is drawn again only when something in it has changed or moves.
const START = { yaw: 0.6, pitch: 0.4, far: 2.8 };
const look = { ...START };
const calm = matchMedia("(prefers-reduced-motion: reduce)");
let cameraTick;
let frame = 0, wants = 0;
const gauge = meter(() => wake(), panels);
gauge.from(() => JSON.parse(app?.measures() ?? "null"));
addEventListener("keydown", (e) => {
  if (e.key !== "F3" || !app) return;
  e.preventDefault();
  e.stopPropagation();
  gauge.toggle();
  draw();
}, true);
/** Asks for the pictures that are missing, and not for those that were in sight for a moment only. */
function want() {
  wants = 0;
  const paths = app && picture ? picture.wanted() : [];
  if (paths.length) around.postMessage({ t: "want", paths });
}
function draw() {
  frame ||= requestAnimationFrame(paint);
}
// Where the graphics card is too slow for all pixels of a sharp screen, there are fewer of them.
const eased = easing(), trip = trips(), trip_shown = trip_bar();
const plan = new URLSearchParams(location.search).get("frameBudget") === "1" && frameBudget();
// A local camera-only comparison. F8 works while the game holds the mouse.
let route;
if (new URLSearchParams(location.search).get("frameRoute") === "1") {
  const button = document.createElement("button");
  button.style.cssText = "position:fixed;top:8px;right:8px;z-index:2147483647;padding:8px";
  button.textContent = "F8 · Run 12 s turn";
  document.body.append(button);
  let report;
  button.onclick = async () => {
    if (report) {
      try {
        await navigator.clipboard.writeText(report);
        button.textContent = "Copied · run again";
      } catch { window.prompt("Copy timings", report); button.textContent = "Run again"; }
      report = undefined;
    } else if (picture && app?.seen()) {
      button.disabled = true;
      button.textContent = "Turning…";
      const samples = [], target = tuning.target;
      let start, previous;
      route = (stamp, canvas) => {
        start ??= stamp;
        if (previous !== undefined) samples.push(stamp - previous);
        previous = stamp;
        if (stamp - start >= 12000) {
          report = routeReport(samples, target, !!plan, canvas.width, canvas.height);
          button.disabled = false;
          button.textContent = "F8 · Copy numbers";
          route = undefined;
        }
        picture.route_yaw(routeYaw(stamp - start));
      };
      draw();
    }
  };
  window.addEventListener("keydown", event => {
    if (event.code !== "F8") return;
    event.preventDefault();
    event.stopImmediatePropagation();
    if (!event.repeat) button.click();
  }, true);
}
let painted = 0, due = 0, clock;
function paint(stamp) {
  frame = 0;
  if (plan && painted && stamp < due - 1) return draw();
  tell();
  const canvas = $("picture");
  if (single && app && !picture && app.seen()) $("about").textContent = "This browser can't show the picture: it has no WebGL 2, or it is turned off.";
  if (!app || !picture) return;
  grab();
  try {
    canvas.hidden = !app.seen();
    if (canvas.hidden) return;
    // Letters stay readable, also where a point has only one pixel.
    const full = Math.min(devicePixelRatio, tuning.sharp || 2), sharp = tuning.sharp ? full : Math.max(Math.min(full, 0.8), full * eased.part);
    picture.ease(plan ? 1 : eased.detail);
    const interval = 1000 / tuning.target;
    const late = painted && performance.now() - painted > interval * 1.25;
    const times = module.picture_times();
    if (plan) {
      clock ??= gpuClock(canvas.getContext("webgl2")) ?? false;
      const history = gauge.history;
      const draw = Math.max(0, history.drawing - times[1] - times[4]);
      const budget = plan(interval, history.foreground, draw, painted ? performance.now() - painted : 0, picture.draw_units(), clock ? clock.read() : undefined);
      due = (painted && Math.abs(stamp - due) < 8 ? due : stamp) + budget.interval;
      picture.draw_budget(budget.limit);
      picture.allowance(budget.spare);
    } else picture.allowance(interval * (late ? 0.12 : 0.3));
    const [width, height] = [canvas.clientWidth, canvas.clientHeight].map((n) => Math.max(1, Math.round(n * sharp)));
    if (canvas.width !== width || canvas.height !== height) Object.assign(canvas, { width, height });
    const now = performance.now(), awake = app.awake();
    pages(now);
    if (!plan && painted) eased.adjust(now - painted, tuning.target, tuning.sharp, gauge.history.busy);
    gauge.history.begin(now, !!line, times, performance.memory?.usedJSHeapSize);
    gauge.frame(now);
    painted = now;
    const between = app.between(awake ? Math.min(1, Math.max(0, (now - next) / STEP + 1)) : 0);
    drawn_at = between;
    const began = performance.now();
    route?.(stamp, canvas);
    if (clock) clock.start();
    cameraTick?.(now, between);
    const moves = picture.draw(app, sharp, look.yaw, look.pitch, look.far, between, calm.matches ? 0 : (now / 1000) % 3600);
    if (clock) clock.end();
    if (!triedGround && picture.pending()) startGround(picture);
    groundWorker?.send();
    modelWorker?.send();
    gauge.history.draw(performance.now() - began);
    const eye = picture.eye(look.yaw, look.pitch, look.far);
    gauge.history.eye(eye, ["KeyW", "KeyA", "KeyS", "KeyD"].some(key => held.has(key)));
    trip_shown(trip(now, eye, app.waits(), picture.pending()));
    above.step(now);
    // The picture is only there until the browser shows it.
    if (photos.length) takes(canvas);
    const why = picture.trouble();
    if (why) console.warn(why);
    if (around) wants ||= setTimeout(want, 150);
    if (cameraTick || route || awake || app.stale() || (moves && !calm.matches)) draw();
    else { painted = 0; gauge.history.pause(); }
  } catch (error) {
    crashed(error);
  }
}
function turn(yaw, pitch, far = 1) {
  look.yaw += yaw;
  look.pitch = Math.min(1.5, Math.max(-0.3, look.pitch + pitch));
  look.far = Math.min(12, Math.max(1.2, look.far * far));
  listen();
  draw();
}
// What neither the 2D tree nor a camera of the app wants turns the camera around everything.
let turning = false;
function point(e, how) {
  if (!app || !e.isPrimary) return false;
  let own = app.point(e.offsetX, e.offsetY, how, e.pointerType !== "mouse");
  // Only what the 2D tree doesn't want is a button of the mouse for the app.
  if (how === 0 && !own && e.pointerType === "mouse") pressMouse(e.button);
  const { clientWidth: w, clientHeight: h } = $("picture");
  // A camera of the app is told where in the world that is.
  if (!own && picture) own = app.aim(picture, e.offsetX / w, e.offsetY / h, how);
  flat();
  return own;
}

// The mouse, for apps that name its buttons or hold it. While they do, it has no pointer. The
// browser allows that only after a click, and Escape ends it, which the app hears as that key.
const MOUSE = ["mouse-left", "mouse-middle", "mouse-right", "mouse-back", "mouse-forward"];
const pressed = new Set();
const locked = () => document.pointerLockElement === $("picture");
function pressMouse(button) {
  if (!MOUSE[button]) return;
  pressed.add(button);
  feel(mouse, MOUSE[button], 1);
}
function letGo() {
  for (const button of pressed) feel(mouse, MOUSE[button], 0);
  pressed.clear();
}
let freed = false, wanted = false, holds = false, turned = 0;
/** Holds the mouse or lets it go, as the app wants now. */
function grab() {
  // While the panels are there, it is for them.
  // It takes a while until an app on a server knows that one plays again.
  const wants = !!app?.grabs(), soon = panels.playing && performance.now() - since < 2000;
  if (!panels.shown || (panels.playing && !soon)) mouse_was = wants;
  const now = panels.shown ? panels.playing && !panels.points && (wants || (soon && mouse_was)) : wants;
  holds ||= now;
  if (locked() && !now) { freed = true; document.exitPointerLock(); }
  // It was held before, so the browser allows it without another click.
  if (now && !wanted && freed) lock();
  wanted = now;
}
function lock() {
  $("picture").requestPointerLock()?.catch?.(() => {});
}
document.addEventListener("pointerlockchange", () => {
  if (locked()) return;
  letGo();
  if (freed) return;
  // The person did that. With panels beside the game, it is for them.
  if (panels.playing && !panels.mere) return panels.use();
  if (app?.grabs() && document.hasFocus()) { feel(keys, "Escape", 1); feel(keys, "Escape", 0); }
});
document.addEventListener("mousemove", (e) => {
  if (!locked()) return;
  if (e.movementX) feel(mouse, "mouse-x", e.movementX);
  if (e.movementY) feel(mouse, "mouse-y", -e.movementY);
});
document.addEventListener("mousedown", (e) => {
  if (locked()) { e.preventDefault(); pressMouse(e.button); }
});
document.addEventListener("mouseup", (e) => {
  if (!pressed.delete(e.button)) return;
  feel(mouse, MOUSE[e.button], 0);
});
$("picture").addEventListener("contextmenu", (e) => { if (actions.some((a) => a.mouse) || app?.grabs()) e.preventDefault(); });

$("picture").onpointerdown = (e) => {
  if (locked()) return;
  // A click beside the panels goes back to a game that holds the mouse.
  if (e.pointerType === "mouse" && panels.shown && !panels.playing && holds && !panels.docks().some(([, at]) => at && e.clientX >= at[0] && e.clientX < at[0] + at[2] && e.clientY >= at[1] && e.clientY < at[1] + at[3])) {
    panels.play();
    if (mouse_was && !panels.points) { freed = true; return lock(); }
  }
  // This click only takes the mouse.
  if (e.pointerType === "mouse" && app?.grabs()) { freed = false; $("picture").focus(); return lock(); }
  $("picture").setPointerCapture(e.pointerId);
  if (e.button && e.pointerType === "mouse" && !app?.busy()) pressMouse(e.button);
  if (e.button === 0) turning = !point(e, 0);
};
$("picture").onpointermove = (e) => {
  if (locked()) return;
  if (turning && e.buttons) turn(e.movementX * -0.008, e.movementY * 0.008);
  else point(e, 1);
};
$("picture").onpointerup = (e) => { if (locked()) return; if (e.button === 0) { point(e, 2); turning = false; } };
$("picture").onpointercancel = (e) => { point(e, 2); app?.away(); draw(); };
$("picture").onpointerleave = () => { app?.away(); draw(); };
$("picture").addEventListener("wheel", (e) => {
  e.preventDefault();
  if (!app) return;
  const by = e.deltaMode ? e.deltaY * 40 : e.deltaY;
  // A wheel turns far at once, and fingers on a pad a little many times.
  const notch = () => {
    turned = Math.sign(turned) === -Math.sign(by) ? by : turned + by;
    if (Math.abs(turned) < 40) return;
    const name = turned < 0 ? "mouse-wheel-up" : "mouse-wheel-down";
    turned = 0;
    feel(mouse, name, 1);
    feel(mouse, name, 0);
  };
  if (locked()) return notch();
  if (app.wheel(e.offsetX, e.offsetY, by)) flat();
  else { notch(); turn(0, 0, Math.exp(Math.sign(e.deltaY) * 0.12)); }
}, { passive: false });

// The 2D tree. Text is written in a field of the browser that nobody sees, and the engine draws it.
const writing = $("writing");
/** Places in the text: the engine counts letters, and the browser halves of some. */
const letters = (text, at) => [...text.slice(0, at)].length;
const halves = (text, at) => [...text].slice(0, at).join("").length;
/** After anything was done in the 2D tree. */
function flat() {
  talk();
  wake();
  tell();
  draw();
}
let spoken = "", shown = "", composing = false;
/** The field as it is, to compare. */
const now = () => JSON.stringify([writing.value, writing.selectionStart, writing.selectionEnd]);
/** The browser tells late that a selection changed. What a person did there must not be undone before that. */
function take() {
  if (composing || document.activeElement !== writing || now() === shown || !app?.writing()) return;
  const { value, selectionStart, selectionEnd, selectionDirection } = writing;
  const ends = [selectionStart, selectionEnd].map((at) => letters(value, at));
  if (selectionDirection === "backward") ends.reverse();
  app.write(value, ...ends);
  shown = now();
}
function tell() {
  if (!app?.ready() || composing) return;
  take();
  const own = JSON.parse(app.writing() ?? "null"), here = document.activeElement;
  if (own) {
    const [text, from, to, many] = own;
    writing.enterKeyHint = many ? "enter" : "done";
    if (writing.value !== text) writing.value = text;
    if (here !== writing) writing.focus({ preventScroll: true });
    const [low, high] = [Math.min(from, to), Math.max(from, to)].map((at) => halves(text, at));
    if (writing.selectionStart !== low || writing.selectionEnd !== high) writing.setSelectionRange(low, high, to < from ? "backward" : "forward");
    shown = now();
  } else if (here === writing) $("picture").focus({ preventScroll: true });
  const said = app.said();
  if (said !== spoken) $("said").textContent = spoken = said;
}
writing.oninput = flat;
writing.addEventListener("compositionstart", () => { composing = true; });
for (const end of ["compositionend", "blur"]) writing.addEventListener(end, () => { if (composing) { composing = false; flat(); } });
document.addEventListener("selectionchange", () => { if (document.activeElement === writing && now() !== shown) flat(); });
/** True if a key was for the 2D tree. Then neither the app nor the browser gets it. */
function flatKey(e) {
  const from = e.target;
  const plain = from === $("picture") || from === writing;
  if (!app?.ready() || e.isComposing || e.altKey || (!plain && (from !== document.body || e.code === "Tab"))) return false;
  if (from === writing) {
    take();
    const many = JSON.parse(app.writing() ?? "[]")[3];
    const own = ["Tab", "Escape", ...(many ? [] : ["Enter", "NumpadEnter", "ArrowUp", "ArrowDown"])];
    if (!own.includes(e.code) && !(many && e.ctrlKey && e.code === "Enter")) return false;
  } else if (e.ctrlKey || e.metaKey) return false;
  if (!app.key(keys, e.code, e.shiftKey, e.ctrlKey)) {
    // Tab leaves the picture after the last one.
    if (e.code === "Tab" && from === writing) { app.key(keys, "Escape", false, false); flat(); }
    return false;
  }
  e.preventDefault();
  flat();
  return true;
}
writing.onkeydown = (e) => { flatKey(e); };
$("picture").onkeydown = (e) => {
  if (flatKey(e)) return e.stopPropagation();
  const by = { ArrowLeft: [-0.1, 0], ArrowRight: [0.1, 0], ArrowUp: [0, 0.1], ArrowDown: [0, -0.1], "+": [0, 0, 0.9], "-": [0, 0, 1.1] }[e.key];
  if (!by || app?.is_button(e.code) || actions.some((action) => action.keys.includes(e.code))) return;
  e.preventDefault();
  e.stopPropagation();
  turn(...by);
};
$("picture").addEventListener("webglcontextlost", (e) => e.preventDefault());
// All that was in the graphics card is gone.
$("picture").addEventListener("webglcontextrestored", async () => { if (app) await crashed(new Error("the graphics card was reset")); else await engine(); });
new ResizeObserver(draw).observe($("running"));
calm.onchange = draw;

function show(changed = true) {
  if (!app.ready()) return;
  gauge.here(true);
  if (changed) { lists(); draw(); }
  $("state").textContent = app.awake() ? "Awake" : "Asleep until something is pressed";
  $("log").append(...app.log().map((line) => make("code", line)));
  while ($("log").childElementCount > LINES) $("log").firstChild.remove();
  if (changed && !visit && !single && $("tree").checkVisibility()) $("tree").replaceChildren(node(JSON.parse(app.tree())));
}

function node({ kind, name, properties, blocks, down }) {
  const values = Object.entries(properties).map(([key, value]) => make("code", `${key}: ${JSON.stringify(value)}`));
  if (blocks) values.push(make("code", `blocks: ${Object.entries(blocks).map(([id, count]) => `${count} ${id}`).join(", ")}`));
  const item = make("li", "", make("b", name || kind), ...(name ? [make("small", `  ${kind}`)] : []), ...values);
  if (down.length) item.append(make("ul", "", ...down.map(node)));
  return item;
}

// In a frame of another page, such as that of a Kota space. It hands over the files of the app and
// does what the app wants of the person's own: see space.js.
let around;
function framed(booted) {
  document.documentElement.classList.add("inside");
  addEventListener("message", async ({ source, data, ports: [port] }) => {
    if (source !== parent || data?.t !== "lohko" || around) return;
    around = port;
    if (given) bring(WebAssembly.compile(data.wasm));
    await booted;
    port.onmessage = async ({ data }) => {
      if (data.t === "open") {
        const all = [data.app, ...data.kits].map((f) => ({ ...f, sounds: f.bytes.map(([path, bytes]) => [path, new Blob([bytes])]) }));
        port.able = data.able ?? [];
        await start(all[0], all.slice(1), data.saved);
        if (app) for (const name of data.allowed) app.allow(name, true);
        port.postMessage(app ? { t: "opened", about: JSON.parse(app.about()), asks: JSON.parse(app.asks()), reasons: JSON.parse(app.reasons()) } : { t: "failed", why: $("faults").querySelector("ul").innerText });
      } else if (!app) return;
      else if (data.t === "answer") { if (data.answer.said) app.spoken(data.number, new Uint8Array(data.answer.said)); else app.answer(data.number, JSON.stringify(data.answer)); }
      else if (data.t === "picture") {
        try { app.came(data.path, new Uint8Array(data.bytes)); } catch (error) { $("log").append(make("code", error.message)); }
        draw();
      }
      else if (data.t === "allow") app.allow(data.name, data.yes);
      else if (data.t === "save") return port.postMessage({ t: "saved", save: app.save() });
      else if (data.t === "close") { stop(); return port.postMessage({ t: "closed" }); }
      wake();
    };
    port.postMessage({ t: "ready" });
  });
}

const booted = engine();
if (inside) framed(booted);
await booted;
$("pick").onclick = () => $("folder").click();
$("folder").onchange = async () => {
  const all = await folders([...$("folder").files]);
  $("folder").value = "";
  const kits = all.filter((a) => a.kit), apps = all.filter((a) => !a.kit);
  $("apps").replaceChildren(...(apps.length > 1 ? apps : []).map((a) => {
    const element = make("button", a.folder);
    element.onclick = () => start(a, kits);
    return element;
  }));
  if (apps.length === 1) await start(apps[0], kits);
  else if (!apps.length) { stop(); $("running").hidden = true; faults("There is no folder with app.toml in it."); }
};
// A link can hold an invitation.
// For tests: the words of all that can be reached in the 2D tree, and the middle of each.
window.places = () => JSON.parse(app.places()).map(([words, [x, y, w, h]]) => [words, [x + w / 2, y + h / 2]]);
const invited = new URLSearchParams(location.hash.slice(1)).get("join");
if (invited ?? visit) $("link").value = invited ?? visit;
if (visit) {
  document.documentElement.classList.add("visit");
  $("about").textContent = "You hear the others from where they stand. They hear you only while you have your microphone on, and it is off until you turn it on.";
  $("join").querySelector("button").textContent = "Come in";
  $("name").focus();
}
if (!single) document.documentElement.dataset.ready = "";

// Loaded only by the camera launcher after the authenticated chat handshake.
export async function cameraView(places) {
  if (!cameraFeed) throw Error("Camera control channel unavailable");
  const {liveCamera} = await import("./camera-live.js");
  const film = Object.assign(document.createElement("div"), { id: "film" });
  document.body.append(film);
  film.append($("picture"), above.layer());
  await film.requestFullscreen();
  cameraTick = liveCamera($("picture"), app, picture, () => cameraFeed && {
    ...cameraFeed, people: cameraFeed.roster(), places
  });
  draw();
}
export const cameraReady = () => !!cameraFeed && performance.now() < cameraFeed.expires;
