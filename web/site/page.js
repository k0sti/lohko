// The page around the app of lohko.app. The app asks for files in a folder `Page`, and gets from
// here what only a page has: its address and size, the clipboard, and other pages.
import { openSpace } from "/space.js";

const root = document.documentElement;
const { titles, plays } = JSON.parse(document.getElementById("pages").textContent);
const engine = new URL("/app.html", location.href).href;

const files = (folder) => ({
  list: async () => (await fetch(`${folder}/files.json`)).json(),
  read: async (path) => {
    const answer = await fetch(`${folder}/${path}`);
    if (!answer.ok) throw new Error(`${path}: ${answer.status}`);
    return answer.arrayBuffer();
  },
});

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
  stage.querySelector("h2").textContent = example.title;
  keys.textContent = "Opening …";
  root.classList.add("playing");
  world = Object.assign(document.createElement("iframe"), { title: example.title });
  stage.append(world);
  const own = world;
  try {
    await openSpace(own, { engine, files: files(`/apps/${id}`), kits: async () => [], allow: async () => [] });
    if (own !== world) return;
    own.focus();
    keys.replaceChildren(...example.keys.map(([key, hint]) => {
      const one = document.createElement("span"), name = document.createElement("kbd");
      name.textContent = key;
      one.append(name, hint);
      return one;
    }));
  } catch (error) {
    if (own === world) keys.textContent = `It can't be opened: ${error.message}`;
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
  try {
    await openSpace(frame, { engine, files: files("/app"), kits: async () => [], allow: async () => ["Page"], docs });
    frame.focus();
  } catch (error) {
    // The same pages are here as text.
    console.error(error);
    root.classList.remove("app");
  }
}
