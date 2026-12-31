export let cameraFeed;
let expiry;
function loseCamera() {
  clearTimeout(expiry);
  if (cameraFeed) {
    document.getElementById("picture").style.visibility = "hidden";
    cameraFeed.clear();
  }
  cameraFeed = undefined;
}
// The chat over a game: text, voices and pictures of those in the same world, and what they say as
// text. Enter opens it and P is the microphone, and so are F2 and F4 where a keyboard has them. A bar on top shows who is there and what they do, and F1
// opens the list of them. The chat and the list are tabs of tabs.js. The server's side is chat.ts, and voices and pictures of cameras go straight
// from browser to browser. Of a person nothing but their name, their avatar's face and what they do is
// sent before they press for it.
/** Spread retries after a host goes away. A working connection starts again at the first delay. */
export function retryDelay(failures, random = Math.random()) {
  return 1000 * 2 ** Math.min(failures, 3) * (0.75 + random / 2);
}

// Only format names for display. Camera controls and voice routing still use the original names.
const tag = / \(AI\)(?= 🔴$|$)/u;
const display = name => name.replace(tag, "");
const typeOfPlayer = (name, overseer) => overseer || tag.test(name) ? "AI player" : "Human player";
const symbol = (name, overseer) => typeOfPlayer(name, overseer) === "AI player" ? "🤖" : "👤";
export const playerText = (name, overseer = false) => symbol(name, overseer) + " " + display(name);

// Keep the icon out of the name even when copying chat or selecting text.
let decorated = false;
function badge(name, overseer) {
  if (!decorated) {
    const style = document.createElement("style");
    style.textContent = "i.player-type::before { content: attr(data-symbol); font-style: normal; margin-inline-end: .25em; }";
    document.head.append(style);
    decorated = true;
  }
  const mark = document.createElement("i");
  mark.className = "player-type";
  mark.setAttribute("role", "img");
  mark.setAttribute("aria-label", mark.title = typeOfPlayer(name, overseer));
  mark.dataset.symbol = symbol(name, overseer);
  return mark;
}
export function playerLabel(name, overseer = false, kodama) {
  // A camera has the server's answer, even if somebody put (AI) in their name.
  return [badge(kodama === undefined ? name : "", overseer || kodama), display(name)];
}

const RATE = 16000, FADES = 9000, LINES = 100, KEPT = "lohko:chat";
// Without a key or the mouse for so long, one is away.
const AWAY = 3 * 60_000, PLAYS = "🎮", SLEEPS = "💤", FACES = 6;
const DOES = [["", PLAYS, "Playing"], [SLEEPS, SLEEPS, "Away"], ["🤔", "🤔", "Puzzled"], ["🔨", "🔨", "Building"], ["👋", "👋", "Hello"], ["🎉", "🎉", "Hooray"], ["❤️", "❤️", "Love"], ["🆘", "🆘", "Needs help"]];
const SIGNS = {
  photo: '<rect x="3" y="4" width="18" height="16" rx="2"/><circle cx="9" cy="10" r="2"/><path d="m4 18 5-4 3 2 4-5 5 6"/>',
  chat: '<path d="M4 5h16v11H10l-5 4v-4H4z"/>',
  voice: '<path d="M12 3a3 3 0 0 0-3 3v5a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3zM5 11a7 7 0 0 0 14 0M12 18v3"/>',
  video: '<path d="M3 7h12v10H3zM15 11l6-4v10l-6-4z"/>',
  writes: '<path d="M3 5h18v14H3zM10.5 10.5a2 2 0 1 0 0 3M17 10.5a2 2 0 1 0 0 3"/>',
  all: '<path d="M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z"/>',
  people: '<path d="M9 11a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7zM2.5 20a6.5 6.5 0 0 1 13 0M16 4.5a3.5 3.5 0 0 1 0 6M18 14a6.5 6.5 0 0 1 3.5 6"/>',
};
// Panels and switches without a sign here show the first letters of their name.
Object.assign(SIGNS, {
  speed: '<path d="M4 18a9 9 0 1 1 16 0M12 14l4-5"/>',
  map: '<path d="M3 6l6-2 6 2 6-2v14l-6 2-6-2-6 2zM9 4v14M15 6v14"/>',
  quests: '<path d="M6 21V4M6 5h12l-3 4 3 4H6"/>',
  keys: '<path d="M3 7h18v11H3zM7 11h.01M11 11h.01M15 11h.01M8 15h8"/>',
  bag: '<path d="M5 9h14l1 11H4zM8.5 9a3.5 3.5 0 0 1 7 0"/>',
  build: '<path d="M12 3l8 4.5v9L12 21l-8-4.5v-9zM4 7.5l8 4.5 8-4.5M12 12v9"/>',
  look: '<path d="M4 7h10M18 7h2M4 17h2M10 17h10M14 7a2 2 0 1 0 4 0 2 2 0 1 0-4 0M6 17a2 2 0 1 0 4 0 2 2 0 1 0-4 0"/>',
  sound: '<path d="M4 9h4l5-4v14l-5-4H4zM16.5 8.5a5 5 0 0 1 0 7"/>',
});
const LIKE = [[/^speed/, "speed"], [/map|places|travel/, "map"], [/quest|job|deliver/, "quests"], [/key|control|help/, "keys"], [/bag|things|inventory|items/, "bag"], [/build|block|library|editor/, "build"], [/^sound/, "sound"], [/^look|setting|option/, "look"]];
/** The sign for a panel by its name, or its first two letters. */
export const sign_of = (name) => LIKE.find(([like]) => like.test(name.toLowerCase()))?.[1] ?? [...name].slice(0, 2).join("");
/** How little room the bar needs: all of it, without names, or without keys too. `fits` tries one. */
export const tightness = (fits) => ["", "tight", "tighter"].find(fits) ?? "tighter";
const sign = (name, off) => `<svg viewBox="0 0 24 24" aria-hidden="true">${SIGNS[name]}${off ? '<path d="M4 4l16 16"/>' : ""}</svg>`;
const LANGUAGES = [["auto", "Any language"], ["en", "English"], ["fi", "Suomi"], ["sv", "Svenska"], ["de", "Deutsch"], ["fr", "Français"], ["es", "Español"], ["et", "Eesti"]];
const STYLE = `
#chat { position: fixed; left: calc(12px + var(--beside, 0px)); bottom: 12px; z-index: 40; width: min(340px, calc(100vw - 24px)); display: flex; flex-direction: column; gap: 6px; pointer-events: none; color: #eef2f8; font: 14px/1.4 system-ui, sans-serif; text-align: left; }
#chat [hidden] { display: none !important; }
#chat * { box-sizing: border-box; }
#chat :is(button, input, select) { all: unset; box-sizing: border-box; pointer-events: auto; cursor: pointer; padding: 6px 10px; border-radius: 6px; background: #1a2130e6; color: inherit; font: inherit; font-size: 13px; white-space: nowrap; }
#chat :is(button, input, select):focus-visible { outline: 2px solid #8ec5ff; outline-offset: 1px; }
#chat button:hover { background: #2b3650; }
#chat button[aria-pressed="true"] { background: #2f7d4f; }
#chat .row { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; }
#chat .lines { display: flex; flex-direction: column; gap: 3px; overflow: hidden; max-height: 40vh; justify-content: flex-end; }
#chat .lines p { margin: 0; padding: 3px 8px; border-radius: 6px; background: #10141cb8; color: inherit; overflow-wrap: anywhere; max-width: 100%; align-self: flex-start; transition: opacity .6s; }
#chat .lines p.old { opacity: 0; }
#chat .lines p b { color: #9fd0ff; font-weight: 600; } #chat .lines p.heard { font-style: italic; } #chat .lines p.note { color: #c3cbd8; }
#chat .lines p.begun { opacity: .75; }
#chat.open { position: static; width: 100%; height: 100%; pointer-events: auto; }
#chat.open .lines { overflow: auto; flex: 1; min-height: 60px; max-height: none; display: block; } #chat.open .lines p { background: none; padding: 2px 0; opacity: 1; }
#chat input { grid-column: 2; cursor: text; width: 100%; background: #0e1614e6; white-space: normal; }
#chat input::placeholder { color: #b3b9ae; opacity: 1; }
#chat form { display: grid; grid-template-columns: auto minmax(0, 1fr) auto; gap: 6px; }
#chat form .row { grid-column: 1 / -1; margin: 0; }
#chat form img { max-width: 120px; max-height: 72px; border-radius: 6px; }
#chat form button { text-align: center; background: #2a3a34; font-weight: 600; }
#chat form button:hover { background: #35483f; }
#chat form button:disabled { opacity: .6; }
#chat form svg { display: block; width: 19px; height: 19px; fill: none; stroke: currentColor; stroke-width: 2; stroke-linejoin: round; }
#chat .lines button { display: block; padding: 2px; margin: 3px 0; max-width: 100%; }
#chat .lines img { display: block; max-width: min(100%, 168px); max-height: 112px; border-radius: 5px; }
#chat:not(.open) .old button { visibility: hidden; }
#chat-large { border: 0; padding: 0; background: transparent; max-width: 96vw; max-height: 96vh; cursor: zoom-out; }
#chat-large::backdrop { background: #080e0cec; }
#chat-large img { display: block; width: 96vw; height: 96vh; object-fit: contain; }
#chat-large button { position: absolute; top: 4px; right: 4px; min-width: 44px; min-height: 44px; border: 1px solid #3c4b45; border-radius: 8px; background: #16211ef2; color: #eef2f8; font: 600 14px system-ui; }
#chat select { background: #ffffff1c; } #chat option { color: #111; background: #fff; }
#chat details { overflow: auto; overflow-wrap: anywhere; }
#chat summary { cursor: pointer; color: #b6d7fd; padding: 3px 0; }
#chat details[open] { flex: 1; min-height: 90px; }
#chat details[open] ~ .lines { display: none; }
#chat details button { display: block; margin: 4px 0; white-space: normal; }
#chat details div { white-space: pre-wrap; user-select: text; }
#chat details img { display: block; max-width: 100%; max-height: 280px; border-radius: 6px; }
#chat small { color: #c3cbd8; font-size: 12px; }
#live { position: fixed; right: 12px; top: 12px; z-index: 41; display: flex; flex-direction: column; align-items: flex-end; gap: 6px; max-width: calc(100vw - 24px); pointer-events: none; color: #e2dfd4; font: 14px/1.35 system-ui, sans-serif; text-align: left; }
#live [hidden], #people [hidden] { display: none !important; } #live *, #people * { box-sizing: border-box; }
#live .bar { display: flex; align-items: center; gap: 6px; padding: 5px; border-radius: 24px; background: #16211ed9; pointer-events: auto; }
:is(#live, #people) :is(button, input) { all: unset; box-sizing: border-box; pointer-events: auto; cursor: pointer; font: inherit; color: inherit; border-radius: 8px; }
:is(#live, #people) :is(button, input):focus-visible { outline: 3px solid #ffb347; outline-offset: 1px; }
#live .tool { display: flex; align-items: center; gap: 4px; height: 34px; padding: 0 9px; border-radius: 17px; font-size: 12px; white-space: nowrap; }
#live .why { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; justify-content: flex-end; max-width: 380px; padding: 10px 12px; border-radius: 14px; background: #16211ef2; pointer-events: auto; font-size: 15px; box-shadow: 0 0 0 1px #3c4b45; }
#live .why p { margin: 0; flex: 1 1 200px; } #live .why button { padding: 9px 14px; background: #2a3a34; font-weight: 600; } #live .why button.act { background: #7fa632; color: #10170a; }
#live .tool.barred { opacity: .6; }
#live .bar { max-width: 100%; overflow-x: auto; scrollbar-width: none; } #live .bar > *, #live .more > * { flex: none; }
#live .bar.whole { background: #16211ef2; }
#live .bar:is(.tight, .tighter) .tool em, #live .bar.tighter .tool span { display: none; }
#live .bar.tighter .tool { padding: 0 8px; } #live .bar > .me { position: sticky; right: 0; z-index: 1; border-radius: 50%; background: #16211e; box-shadow: 0 0 0 5px #16211e; }
#live .tool b { font-size: 12px; font-weight: 700; }
#live .tool em { font-style: normal; font-size: 14px; font-weight: 600; } #live .bar:not(.whole) .tool em { display: none; } #live .tool span:empty { display: none; }
#live .whole .tool { background: #2a3a34; height: 38px; padding: 0 12px; } #live .whole .tool span { opacity: .7; }
#live .more { display: contents; } #live .tool[aria-expanded="true"] { box-shadow: inset 0 0 0 2px #7fa632; }
body.padded :is(#live, #tabs) :focus { outline: 3px solid #ffb347 !important; outline-offset: 1px; }
#live .tool:hover, #people .row button:hover { background: #35483f; } #live .tool[aria-pressed="true"] { background: #7fa632; color: #10170a; }
:is(#live, #people) svg { width: 19px; height: 19px; fill: none; stroke: currentColor; stroke-width: 2; stroke-linecap: round; stroke-linejoin: round; flex: none; }
:is(#live, #people) .face { position: relative; display: block; width: 34px; height: 34px; flex: none; border-radius: 50%; }
:is(#live, #people) .face :is(img, b) { display: grid; place-items: center; width: 100%; height: 100%; border-radius: 50%; object-fit: cover; font-weight: 700; color: #10170a; }
:is(#live, #people) .face.loud { box-shadow: 0 0 0 3px #a4d64a; } :is(#live, #people) .face.away :is(img, b) { opacity: .45; }
:is(#live, #people) .face i { position: absolute; font: 13px/1 system-ui, sans-serif; right: -4px; bottom: -3px; }
#live .face i.activity { top: -3px; bottom: auto; }
:is(#live, #people) .face svg { position: absolute; left: -4px; bottom: -3px; width: 15px; height: 15px; padding: 2px; border-radius: 50%; background: #7fa632; color: #10170a; stroke-width: 3; }
#video-settings label { display: flex; align-items: center; gap: 10px; min-height: 44px; cursor: pointer; font-weight: 600; }
#video-settings input { appearance: none; flex: none; margin: 0; width: 38px; height: 22px; background: #61716b; border-radius: 12px; cursor: inherit; }
#video-settings input::before { content: ""; display: block; margin: 3px; width: 16px; height: 16px; border-radius: 50%; background: white; }
#video-settings input:checked { background: #7fa632; }
#video-settings input:checked::before { transform: translateX(16px); }
#video-settings p { margin: 4px 0; color: #c3cbd8; }
#people { display: grid; gap: 4px; }
#people p { margin: 0; color: #b3b9ae; font-size: 13px; }
#people .row { display: flex; align-items: center; gap: 12px; min-height: 46px; } #people .row div { flex: 1; min-width: 0; } #people .row strong { display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; } #people .row small { color: #b3b9ae; font-size: 12px; }
#people .row label { display: flex; align-items: center; gap: 5px; font-size: 13px; cursor: pointer; }
#people .row input[type=checkbox] { all: revert; margin: 0; cursor: inherit; accent-color: #a4d64a; }
#people .row button { padding: 8px 12px; background: #2a3a34; font-weight: 600; white-space: nowrap; }
#people .does { display: flex; flex-wrap: wrap; gap: 4px; padding: 4px 0 10px; border-bottom: 1px solid #3c4b45; }
#people .does button { width: 38px; height: 38px; text-align: center; font-size: 20px; } #people .does button:hover { background: #35483f; } #people .does button[aria-pressed="true"] { background: #3c4b45; box-shadow: inset 0 0 0 2px #7fa632; }
#people .does input { flex: 1 1 90px; height: 38px; padding: 0 10px; background: #0e1614; border: 1px solid #3c4b45; cursor: text; }
@media (max-width: 620px) { #live .bar { gap: 3px; } #live .tool span { display: none; } }
:is(#live, #people) .face video { display: block; width: 100%; height: 100%; border-radius: 50%; object-fit: cover; background: #000; } :is(#live, #people) .face.own video { transform: scaleX(-1); }
#live .face.seen { width: 64px; height: 64px; } #people .face.seen { width: 128px; height: 128px; } #people .face.seen video { border-radius: 14px; } #people .face.seen.loud { border-radius: 14px; }
@media (max-width: 620px) { #live .face.seen { width: 48px; height: 48px; } }
@media not ((hover: hover) and (pointer: fine)) { #chat { bottom: auto; top: calc(var(--under, 52px) + 12px); } #chat .lines { max-height: 25vh; } }
#live:has(.why:not([hidden])) { z-index: 44; }
#live .tool[aria-busy=true] { outline: 2px dashed #ffb347; outline-offset: -2px; }
@media (pointer: coarse) {
  #live button, #people button, #chat :is(button, input, select) { min-width: 44px; min-height: 44px; touch-action: manipulation; }
  #live .tool, #live .me { justify-content: center; display: flex; align-items: center; }
  #people input, #chat :is(input, select) { font-size: 16px; min-height: 44px; }
  #live .bar { overscroll-behavior: contain; }
  #live .bar:empty { display: none; }
  #chat.open .lines { min-height: 36px; }
}
@media (pointer: coarse) and (max-width: 420px) {
  #live .bar { gap: 1px; padding: 3px; }
  #live .bar > .me { box-shadow: 0 0 0 1px #16211e; }
  #live .bar .tool.call { width: 60px; padding: 0 2px; text-align: center; white-space: normal; line-height: 1.15; }
}
`;

/** Draw only the pixels. Nothing else from the file, such as where it was taken, goes with them. */
async function smaller(file) {
  const image = await createImageBitmap(file), canvas = document.createElement("canvas");
  const encode = (type, quality) => new Promise(resolve => canvas.toBlob(resolve, type, quality));
  try {
    const side = Math.max(image.width, image.height);
    for (let limit = Math.min(1600, side); limit >= 1; limit *= .75) {
      canvas.width = Math.max(1, Math.round(image.width * limit / side));
      canvas.height = Math.max(1, Math.round(image.height * limit / side));
      canvas.getContext("2d").drawImage(image, 0, 0, canvas.width, canvas.height);
      for (const quality of [.86, .65]) {
        let blob = await encode("image/webp", quality);
        // A browser that can't write WebP gives PNG instead.
        if (blob?.type !== "image/webp") blob = await encode("image/jpeg", quality);
        if (!blob || !["image/webp", "image/jpeg"].includes(blob.type)) throw Error();
        if (blob.size <= 400_000) return blob;
      }
    }
    throw Error();
  } finally { image.close(); }
}

// Before the game's own shortcuts, including Tab and the function keys.
for (const event of ["keydown", "keyup"]) globalThis.addEventListener?.(event, e => {
  const dialog = e.target.closest?.("#chat-large");
  if (!dialog) return;
  e.stopImmediatePropagation();
  if (e.key === "Tab" || e.key === "Escape") e.preventDefault();
  if (event === "keydown" && e.key === "Escape") dialog.close();
}, true);

/** `tabs` are of tabs.js, and `bubbles` of bubbles.js. `player` is the number that one has in the game, `face` a small picture of one's avatar, if there is
    one, and `goes()` gives what brings one to another player, if the game can do that. `me()` gives { name, open }
    if the page has a panel about oneself: one's own picture is then a button that opens it, also without a chat.
    `way()` tells who can't talk why, and what helps, as { text, name, act }: `act` is done by a button with that name,
    if there is one. `taken(code)` tells whether the game has
    a use of its own for a key now. `free()` lets the mouse go, and `back(had)` gives it back.
    The bar has a button for everything: then it shows each panel and switch by its name and key. `switches()` gives more
    of those, as [{ name, on, act }]. */
export function chat({ tabs, player = () => 0, face = () => "", goes = () => undefined, me = () => undefined, bubbles, way = () => ({ text: "There is nobody to talk to here." }), taken = () => false, free = () => false, back = () => {}, switches = () => [] }) {
  const make = (tag, text = "", more = {}) => Object.assign(document.createElement(tag), { textContent: text }, more);
  let kept = {};
  try { kept = JSON.parse(localStorage.getItem(KEPT) ?? "{}"); } catch {}
  const keep = () => { try { localStorage.setItem(KEPT, JSON.stringify(kept)); } catch {} };
  let box, live, parts, own, people_tab, open = false, listed = false, unread = 0, brief = false;
  let draft;

  function build() {
    if (box) return;
    document.head.append(make("style", STYLE));
    box = make("div", "", { id: "chat" });
    box.setAttribute("role", "region");
    box.ariaLabel = "Chat";
    live = make("div", "", { id: "live" });
    live.setAttribute("role", "region");
    live.ariaLabel = "Who is here";
    parts = {
      saved: make("details", "", { hidden: true }),
      lines: make("div", "", { className: "lines" }),
      form: make("form"), field: make("input", "", { maxLength: 500, placeholder: "Write to people nearby", autocomplete: "off" }),
      preview: make("div", "", { className: "row", hidden: true }),
      file: make("input", "", { type: "file", accept: "image/*", hidden: true }),
      choose: make("button", "", { type: "button", title: "Add picture", ariaLabel: "Add picture" }),
      send: make("button", "Send", { type: "submit" }),
      large: make("dialog", "", { id: "chat-large" }),
      toggle: make("button", "", { type: "button", className: "tool" }), voice: make("button", "", { type: "button" }), video: make("button", "", { type: "button" }),
      call: make("button", "", { type: "button" }), more: make("div", "", { className: "row" }),
      writes: make("button", "", { type: "button" }), written: make("button", "", { type: "button", className: "tool" }), language: make("select"), about: make("small"),
      bar: make("div", "", { className: "bar" }), others: make("button", "", { type: "button", className: "tool" }), all: make("div", "", { className: "bar" }), me: make("button", "", { type: "button" }),
      settings: make("div", "", { id: "video-settings" }),
      words: make("input", "", { type: "checkbox", role: "switch" }),
      film: make("button", "Don't film me", { type: "button", hidden: true }),
      list: make("div", "", { id: "people" }), mine: make("div", "", { className: "row" }), does: make("div", "", { className: "does" }), rows: make("div"), hint: make("p"),
      everything: make("button", "", { type: "button", className: "tool" }), rest: make("div", "", { className: "more" }),
      why: make("div", "", { className: "why", hidden: true }),
      emoji: make("input", "", { maxLength: 32, placeholder: "Any emoji", autocomplete: "off" }),
    };
    parts.me.className = "me";
    parts.voice.className = parts.video.className = "tool";
    parts.call.className = "tool call";
    parts.all.style.cssText = "padding: 0; background: none;";
    parts.emoji.ariaLabel = "Any emoji for what you do";
    for (const [value, text, name] of DOES) {
      const button = make("button", text, { type: "button", title: name, ariaLabel: name, value });
      button.onclick = () => own?.does(value);
      parts.does.append(button);
    }
    parts.does.append(parts.emoji);
    parts.emoji.oninput = () => {
      const one = [...new Intl.Segmenter().segment(parts.emoji.value.trim())].map((s) => s.segment).find((s) => /^\p{Extended_Pictographic}|^\p{Regional_Indicator}{2}/u.test(s));
      if (one) { own?.does(one); parts.emoji.value = ""; }
    };
    parts.others.onclick = parts.all.onclick = () => list(!listed);
    const sharing = make("label");
    sharing.append(parts.words, " Show my words in the video");
    parts.settings.append(sharing, make("p", "When this is on, viewers outside the game can read your nearby chat and transcribed speech. Your choice is saved for your account."));
    parts.words.onchange = () => {
      own?.showWords(parts.words.checked);
      parts.words.checked = !!own?.videoWords;
    };
    parts.film.onclick = () => own?.refuseFilm(!own.refusesFilm);
    parts.list.append(parts.mine, parts.film, parts.does, parts.rows, parts.hint);
    parts.bar.append(parts.everything, parts.call, parts.video, parts.voice, parts.written, parts.toggle, parts.others, parts.rest, parts.all, parts.me);
    parts.everything.onclick = () => tabs.everything();
    addEventListener("resize", fit);
    // What is below the bar stands under it.
    new ResizeObserver(() => {
      fit();
      document.body.style.setProperty("--under", `${parts.bar.offsetHeight ? live.offsetTop + parts.bar.offsetTop + parts.bar.offsetHeight - 4 : 52}px`);
      tabs.pushed();
    }).observe(parts.bar);
    parts.me.onclick = () => me()?.open();
    parts.why.setAttribute("role", "alertdialog");
    live.append(parts.bar, parts.why);
    people_tab = { id: "people", title: "People", number: 1, next: "speed", element: parts.list, changed(on) { listed = on; draw(); }, focus: () => parts.does.querySelector("button").focus() };
    parts.lines.setAttribute("role", "log");
    parts.field.ariaLabel = "Message";
    parts.language.ariaLabel = "What language you speak";
    for (const [value, name] of LANGUAGES) parts.language.append(make("option", name, { value }));
    parts.language.value = kept.language ?? "auto";
    parts.choose.innerHTML = sign("photo");
    parts.choose.onclick = () => parts.file.click();
    parts.file.onchange = () => { attach(parts.file.files[0]); parts.file.value = ""; };
    parts.field.onpaste = e => {
      const file = [...e.clipboardData.files].find(f => f.type.startsWith("image/"));
      if (file && own?.pictureToken) { e.preventDefault(); attach(file); }
    };
    box.ondragover = box.ondrop = e => {
      if (!open || !e.dataTransfer.types.includes("Files")) return;
      e.preventDefault();
      if (e.type === "drop") attach([...e.dataTransfer.files].find(f => f.type.startsWith("image/")));
    };
    parts.large.onclick = () => parts.large.close();
    parts.large.onclose = () => parts.large.replaceChildren();
    parts.form.append(parts.preview, parts.choose, parts.field, parts.send);
    parts.ai = make("button", "", { type: "button" });
    parts.ai.onclick = () => { kept.ai = kept.ai === false; keep(); own?.mix(); draw(); };
    parts.more.append(parts.writes, parts.language, parts.ai);
    parts.saved.append(make("summary", "Saved chats"), make("div"));
    parts.saved.ontoggle = () => {
      if (parts.saved.open) savedChats();
      else parts.saved.lastChild.replaceChildren();
    };
    box.append(parts.saved, parts.lines, parts.form, parts.more, parts.about);
    document.body.append(live, box, parts.large, parts.file);
    parts.toggle.onclick = () => press("chat");
    for (const what of ["voice", "video"]) parts[what].onclick = (e) => {
      // A pointer press shouldn't swallow the next P, Enter or movement key.
      if (e.detail) e.currentTarget.blur();
      press(what);
    };
    parts.call.onclick = () => own?.call(!own.state.call);
    parts.writes.onclick = parts.written.onclick = () => { own?.toggles(); kept.writes = kept.writes === false; keep(); own?.tell(); draw(); };
    parts.language.onchange = () => { kept.language = parts.language.value; keep(); own?.tell(); };
    parts.form.onsubmit = async (e) => {
      e.preventDefault();
      const text = parts.field.value.trim(), sending = draft;
      if (sending) {
        if (!sending.blob || parts.send.disabled) return;
        const token = own.pictureToken;
        parts.send.disabled = parts.choose.disabled = parts.field.readOnly = true;
        let why = "The picture couldn't be sent. Try again.";
        try {
          const response = await own.picture("", sending.blob);
          if (response.status === 429) why = "Only six pictures a minute. Try again soon.";
          if (!response.ok) throw Error();
          const { id } = await response.json();
          if (sending !== draft) return;
          if (!id || token !== own.pictureToken || !own.say(text, id)) throw Error();
          remove();
        } catch {
          if (sending !== draft) return;
          parts.send.disabled = parts.choose.disabled = parts.field.readOnly = false;
          return note(why);
        }
      } else if (text && !own?.say(text)) return note("The chat has no connection now. Try again in a moment.");
      parts.field.value = "";
      // Opened by its key, it is for one message, and the game goes on.
      if (!text && !sending || brief) show(false);
      else parts.field.focus();
    };
    // What is done in here is not for the game.
    for (const part of [box, live]) for (const event of ["keydown", "keyup", "pointerdown", "mousedown", "wheel"]) part.addEventListener(event, (e) => {
      if (event === "keydown" && e.key === "Escape") { e.preventDefault(); if (parts.why.hidden) tabs.show(false); else silent(); }
      e.stopPropagation();
    });
  }

  function remove() {
    if (draft?.url) URL.revokeObjectURL(draft.url);
    draft = undefined;
    parts.preview.replaceChildren();
    parts.preview.hidden = true;
    parts.send.disabled = parts.choose.disabled = parts.field.readOnly = false;
  }

  async function attach(file) {
    if (!file || !own?.pictureToken || parts.field.readOnly) return;
    remove();
    const current = draft = {};
    parts.field.focus();
    parts.send.disabled = true;
    parts.preview.hidden = false;
    const wait = make("small", "Preparing picture…");
    parts.preview.append(wait, make("button", "Remove", { type: "button", ariaLabel: "Remove picture", onclick() { remove(); parts.field.focus(); } }));
    try {
      const blob = await smaller(file);
      if (current !== draft) return;
      current.blob = blob;
      current.url = URL.createObjectURL(blob);
      wait.replaceWith(make("img", "", { src: current.url, alt: "Picture to send" }));
      parts.send.disabled = false;
      if (open) parts.field.scrollIntoView({ block: "nearest" });
    } catch {
      if (current !== draft) return;
      remove();
      note("This picture couldn't be opened.");
    }
  }

  /** The bar is always one row: without room, names go first, then keys. */
  function fit() {
    const { bar } = parts;
    tightness((how) => {
      for (const one of ["tight", "tighter"]) bar.classList.toggle(one, one === how);
      return bar.scrollWidth <= bar.clientWidth;
    });
  }

  /** The chat, the microphone or the camera, by a button or by a key. Who can't use it is told why, and what helps. */
  function press(what, key = false) {
    if (!own || own.quiet) return explain();
    if (what === "chat") show(!tabs.is_on("chat"), key);
    else {
      const button = parts[what];
      button.ariaBusy = "true";
      own.turn(what).finally(() => { button.ariaBusy = null; });
    }
  }
  // `fault`: what is told is no hint for who only visits, and stays until it is closed.
  let had = false, fault = false;
  function explain() {
    if (!parts.why.hidden) return silent();
    if (own && !own.known) return tells("The chat is not connected yet. Try again in a moment.");
    const how = way();
    tells(how.text, how);
  }
  /** Says it under the bar, until one presses something there. */
  function tells(text, how) {
    const close = make("button", "Close", { type: "button", onclick: silent });
    parts.why.ariaLabel = text;
    parts.why.replaceChildren(make("p", text));
    if (how?.act) parts.why.append(make("button", how.name, { type: "button", className: "act", async onclick() {
      // It may open another window, so the mouse stays free.
      had = false;
      silent();
      try { await how.act(); } catch (error) { tells(error.message); }
    } }));
    parts.why.append(close);
    if (parts.why.hidden) had = free();
    parts.why.hidden = false;
    parts.why.querySelector("button").focus();
  }
  function silent() {
    fault = false;
    if (!parts || parts.why.hidden) return;
    parts.why.hidden = true;
    back(had);
    had = false;
  }

  /** The list of who is here, open or not. */
  const list = (yes) => tabs.turn("people", yes, yes);

  function show(yes, key = false) {
    brief = key;
    tabs.turn("chat", yes, yes);
  }
  const chat_tab = { id: "chat", title: "Chat", number: 2, key: "Enter", next: "speed", changed: opened, focus: () => parts.field.focus() };
  /** Closed, the last lines are at the corner of the game. */
  function opened(on) {
    open = on;
    unread = 0;
    if (!on) document.body.append(box);
    draw();
    if (on) parts.lines.scrollTop = parts.lines.scrollHeight;
  }

  const icon = (p) => p.watches ? "📺" : p.away ? SLEEPS : p.status || PLAYS;
  const doing = (p) => p.watches ? "Watching the stream" : p.overseer ? "AI overseer" : p.away ? "Away" : p.status === "🤖" ? "" : DOES.find(([value]) => value === p.status)?.[2] ?? p.status;
  /** The face of someone's avatar, or their first letter, with what they do and whether one can hear them. */
  function portrait(p, place = "bar") {
    // Whose camera is on is seen by it, in the same place.
    const seen = p.shows?.[place];
    const all = make("span", "", { className: `face${p.loud ? " loud" : ""}${p.away ? " away" : ""}${seen ? " seen" : ""}${p.own ? " own" : ""}` });
    all.dataset.who = p.own ? "" : p.id;
    const letter = make("b", [...p.name][0]?.toUpperCase() ?? "?");
    letter.style.background = `hsl(${[...p.name].reduce((n, c) => (n * 31 + c.codePointAt(0)) % 360, 7)} 45% 68%)`;
    all.append(seen ? seen : p.face ? make("img", "", { src: p.face, alt: "" }) : letter);
    // In the list the icon precedes the name. The compact bar has only faces.
    if (place === "bar") {
      all.append(badge(p.name, p.overseer));
      const status = icon(p);
      if (status !== "🤖" && status !== PLAYS) all.append(make("i", status, { className: "activity" }));
    }
    if (p.call) all.insertAdjacentHTML("beforeend", sign("voice", !p.voice));
    return all;
  }
  const voices = (p) => p.voice ? "microphone on" : p.call ? "listens, microphone off" : "";
  /** Oneself, as a button. */
  function myself(mine, title) {
    parts.me.replaceChildren(portrait(mine));
    parts.me.title = parts.me.ariaLabel = title;
  }
  let drawn = "", counted = 1;
  function gathered() {
    const mine = { ...own.state, name: own.name, face: own.face, away: own.away, shows: own.shows, own: true }, go = goes();
    // Whose camera is on comes first, so that they are seen in the bar.
    // Those who only watch the stream are last in the list, and not in the bar.
    const others = [...own.people.values()].sort((a, b) => !!a.watches - !!b.watches || !!b.shows - !!a.shows), inside = others.filter((p) => !p.watches);
    const what = (p) => [p.id, p.name, p.face?.slice(-24), p.status, p.away, p.call, p.voice, p.player, p.quiet, p.overseer, p.sending, p.receiving, p.shows?.stream.id];
    // Only what has changed is made anew, or a press could miss its button.
    const apart = !!me(), now = JSON.stringify([what(mine), others.map(what), !!go, listed, own.quiet, apart]);
    // Who speaks changes all the time, and a picture that is made anew would flicker.
    for (const p of others) for (const root of [parts.all, parts.rows]) for (const one of root.querySelectorAll(".face")) if (one.dataset.who === String(p.id)) one.classList.toggle("loud", !!p.loud);
    if (now === drawn) return;
    drawn = now;
    const title = (p) => [display(p.name), typeOfPlayer(p.name, p.overseer), doing(p), voices(p)].filter(Boolean).join(", ");
    parts.all.replaceChildren(...inside.slice(0, FACES).map((p) => Object.assign(portrait(p), { title: title(p) })),
      ...(inside.length > FACES ? [make("span", `+${inside.length - FACES}`)] : []), ...(apart ? [] : [Object.assign(portrait(mine), { title: `You: ${title(mine)}` })]));
    if (apart) myself(mine, `You: ${title(mine)}`);
    parts.others.innerHTML = `${sign("people")}<em>People</em><span></span>`;
    counted = inside.length + 1;
    parts.others.ariaLabel = `Who is here: ${counted}` + (others.length > inside.length ? `, and ${others.length - inside.length} watching the stream` : "");
    parts.others.ariaExpanded = listed;
    going();
    if (!listed) return;
    const words = (p) => {
      const all = make("div"), name = make("strong");
      name.append(...playerLabel(p.name, p.overseer), p.own ? " (you)" : "");
      const activity = icon(p) === "🤖" || doing(p) === icon(p) ? doing(p) : `${icon(p)} ${doing(p)}`;
      all.append(name, make("small", [activity, voices(p), p.quiet && !p.watches ? "visitor" : ""].filter(Boolean).join(" · ")));
      return all;
    };
    parts.mine.replaceChildren(portrait(mine, "list"), words({ ...mine, quiet: own.quiet }));
    for (const button of parts.does.querySelectorAll("button")) button.ariaPressed = button.value === own.state.status;
    parts.rows.replaceChildren(...others.map((p) => {
      const row = make("div", "", { className: "row" });
      const info = words(p);
      row.append(portrait(p, "list"), info);
      if (p.receiving) info.append(make("p", "Sends you all messages"));
      if (!own.quiet && !p.quiet && !own.overseer) {
        const title = `Send written and transcribed messages to ${display(p.name)} at any distance.` + (p.overseer ? " You'll also hear its replies." : "");
        const label = make("label", "", { title }), tick = make("input", "", { type: "checkbox", checked: !!p.sending, title });
        tick.onchange = () => own.open(p.id, tick.checked);
        label.append(tick, "Send all my messages");
        info.append(label);
      }
      if (go && p.player && !p.overseer) {
        const button = make("button", "Go to", { type: "button", ariaLabel: `Go to ${display(p.name)}` });
        button.onclick = () => { list(false); go(p.player); };
        row.append(button);
      }
      return row;
    }));
    parts.hint.textContent = own.quiet ? "Sign in to write and talk with the others." : others.length ? "" : "Nobody else is here now.";
    parts.hint.hidden = !parts.hint.textContent;
    going();
  }
  /** A picture stops when it is moved. */
  function going() {
    for (const root of [live, parts.list]) for (const video of root.querySelectorAll("video")) if (video.paused) video.play().catch(() => {});
  }

  function draw() {
    const mine = me();
    if (mine) build();
    if (!box) return;
    live.hidden = !own && !mine;
    // What it says is about what was before.
    if (live.hidden || (own && !own.quiet && !fault)) silent();
    for (const part of [parts.call, parts.others, parts.all]) part.hidden = !own;
    const barred = !own || own.quiet, state = own?.state ?? {};
    const tool = (part, html, name, pressed) => { if (part.ariaLabel !== name || part.html !== html) { part.innerHTML = part.html = html; part.ariaLabel = part.title = name; } part.ariaPressed = pressed; };
    for (const part of [parts.video, parts.voice, parts.toggle]) part.classList.toggle("barred", barred);
    const whole = tabs.whole;
    parts.bar.classList.toggle("whole", whole);
    tool(parts.everything, `${sign("all")}<em>Everything</em><span>Tab</span>`, "Everything (Tab)", null);
    parts.everything.ariaExpanded = whole;
    rest(whole);
    requestAnimationFrame(fit);
    tool(parts.voice, `${sign("voice", !state.voice)}<em>${state.voice ? "Microphone on" : "Microphone"}</em><span>P</span>`, state.voice ? "Microphone ON (P)" : "Microphone off (P)", !!state.voice);
    tool(parts.video, `${sign("video", !state.video)}<em>${state.video ? "Camera on" : "Camera"}</em>`, state.video ? "Camera ON" : "Camera off", !!state.video);
    parts.written.hidden = barred || !own.hears;
    tool(parts.written, `${sign("writes", !own?.writes)}<em>${own?.writes ? "Transcription on" : "Transcription"}</em>`, own?.writes ? "Transcription ON: my speech is written in the chat" : "Transcription off", !!own?.writes);
    tool(parts.toggle, `${sign("chat")}<em>Chat</em><span>${unread || ""} Enter</span>`, unread ? `Chat (Enter), ${unread} new` : "Chat (Enter)", null);
    parts.toggle.ariaExpanded = open;
    parts.me.hidden = !mine;
    box.hidden = !own || own.quiet;
    parts.choose.hidden = !own?.pictureToken;
    parts.saved.hidden = !open || !own?.saved;
    if (parts.saved.hidden) parts.saved.open = false;
    if (typeof own?.videoWords === "boolean") {
      parts.words.checked = own.videoWords;
      tabs.add({ id: "video-settings", title: "Video settings", next: "speed", element: parts.settings, focus: () => parts.words.focus() });
    } else tabs.remove("video-settings");
    if (box.hidden) tabs.remove("chat");
    else tabs.add({ ...chat_tab, element: box });
    if (!own) {
      drawn = "";
      if (mine) myself({ name: mine.name, face: face() }, `You: ${display(mine.name)}, ${typeOfPlayer(mine.name)}`);
      return;
    }
    parts.film.hidden = typeof own.refusesFilm !== "boolean";
    parts.film.ariaPressed = !!own.refusesFilm;
    parts.film.disabled = own.quiet;
    parts.film.textContent = own.quiet ? "Visitors block filming" :
      own.refusesFilm ? "Filming blocked · Allow filming again" : "Don't film me";
    gathered();
    // Its place, and so its key, changes when tabs are dragged.
    const key = tabs.all.find(({ id }) => id === "people")?.key || "F1", label = `${counted} ${key}`;
    if (parts.others.lastChild.textContent !== label) parts.others.lastChild.textContent = label;
    parts.others.title = parts.all.title = `Who is here (${key})`;
    const { people, hears } = own, calling = [...people.values()].filter((p) => p.call);
    box.classList.toggle("open", open);
    for (const part of [parts.form, parts.more, parts.about]) part.hidden = !open;
    const call = state.call ? "Leave the call" : calling.length ? `Join the call (${calling.length})` : "Join the call";
    tool(parts.call, call, call, null);
    parts.call.hidden = own.quiet || (!state.call && !calling.length && ![...people.values()].some(p => p.status === "🤖"));
    parts.more.hidden = !open;
    parts.writes.hidden = !hears;
    parts.ai.textContent = kept.ai === false ? "AI voices off" : "AI voices on";
    parts.ai.ariaPressed = kept.ai !== false;
    parts.writes.textContent = own.writes ? "My speech is written here" : "My speech is not written";
    parts.writes.ariaPressed = own.writes;
    parts.language.hidden = !hears || !own.writes;
    const saves = own.saved ? "Chat, pictures and transcribed speech are saved for the speaker and signed-in people and AIs who heard them nearby. " +
      "Distant recipients and the overseer each share a separate copy with the speaker. Whoever runs the server can read all saved chats." : is_saved();
    parts.about.textContent = "In a call your voice and picture go straight to the others, whose computers then see your internet address." +
      (hears ? ` To be written down, your speech goes through the server of this game${typeof hears === "string" ? ` to ${hears}, a service that turns it into text` : ""}. ${saves ? "The sound is not kept." : "The server keeps none of it."}` : "") + (saves ? ` ${saves}` : "");
  }

  /** The panels that have no place of their own in the bar, and the switches of the page. */
  let resting = "";
  function rest(whole) {
    const more = whole ? tabs.all.filter(({ id }) => !["chat", "people", "you"].includes(id)) : [], turns = whole ? switches() : [];
    const now = JSON.stringify([more, turns]);
    if (now === resting) return;
    resting = now;
    // Who is on one of them with keys stays there.
    const focused = parts.rest.contains(document.activeElement) && document.activeElement.dataset.of;
    const one = (of, name, key, act, more) => {
      const button = make("button", "", { type: "button", className: "tool", onclick: act, ariaLabel: key ? `${name} (${key})` : name, ...more });
      button.dataset.of = of;
      const like = sign_of(name);
      if (SIGNS[like]) button.innerHTML = sign(like); else button.append(make("b", like));
      button.title = button.ariaLabel;
      button.append(make("em", name), make("span", key));
      return button;
    };
    parts.rest.replaceChildren(...more.map(({ id, title, key, on }) => one(id, title, key, () => tabs.turn(id, !tabs.is_on(id)), { ariaExpanded: on })),
      ...turns.map(({ name, on, act }) => one(name, name, "", () => { act(); draw(); }, { ariaPressed: on })));
    if (focused) [...parts.rest.children].find((b) => b.dataset.of === focused)?.focus();
  }

  /** Replace the view on every request. A late reply can only change its own view. */
  async function savedChats(file, before = "") {
    const view = make("div", "Loading…"), base = "/rooms/the-shared-world/saved";
    parts.saved.lastChild.replaceWith(view);
    parts.saved.scrollTop = 0;
    try {
      const url = file ? base + "/" + file.id + "/" + file.day + ".md" : base + (before ? "?before=" + before : "");
      const response = await fetch(url, { cache: "no-store", redirect: "error" });
      if (!response.ok) throw Error();
      const label = (tag, { day, names }, more) => {
        const part = make(tag, day + " · ", more);
        names.forEach((name, i) => part.append(i ? ", " : "", ...playerLabel(name)));
        if (tag === "button") part.ariaLabel = day + " · " + names.map(n => typeOfPlayer(n) + " " + display(n)).join(", ");
        return part;
      };
      if (!file) {
        const files = await response.json();
        view.textContent = files.length ? "" : before ? "No earlier chats." : "No saved chats yet.";
        if (before) view.append(make("button", "Newest chats", { onclick: () => savedChats() }));
        for (const one of files) view.append(label("button", one, { onclick: () => savedChats(one, before) }));
        const last = files.at(-1);
        if (files.length === 100) view.append(make("button", "Earlier chats", { onclick: () => savedChats(null, last.day + last.id) }));
        return;
      }
      const text = await response.text();
      view.replaceChildren(make("button", "Back to list", { onclick: () => savedChats(null, before) }), label("strong", file), "\n");
      // Only a literal, server-written suffix can load a picture. Unescape the rest afterwards, as text.
      const image = / !\[picture\]\((pictures\/[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}\.(?:webp|jpg|png))\)$/gm;
      const plain = words => words.replace(/\\(.)/g, "$1");
      // Only a speaker at the start of a timestamped line gets an icon. Names can contain
      // colons (e.g. "Kosti: Codex"), and text in a message can contain the same names.
      const names = [...file.names].sort((a, b) => b.length - a.length);
      function add(chunk) {
        const lines = plain(chunk).split("\n");
        lines.forEach((line, i) => {
          if (i) view.append("\n");
          const rest = line.slice(6);
          // A picture with no caption leaves the colon at the end of this chunk.
          const matches = n => rest.startsWith(n + ": ") || rest === n + ":";
          const sender = /^\d\d:\d\d /.test(line) && (names.find(matches) || names.find(n => matches(display(n))));
          if (!sender) return view.append(line);
          const length = matches(sender) ? sender.length : display(sender).length;
          view.append(line.slice(0, 6), ...playerLabel(sender), rest.slice(length));
        });
      }
      let start = 0;
      for (const match of text.matchAll(image)) {
        add(text.slice(start, match.index));
        view.append(make("img", "", {
          src: new URL(match[1], response.url).href, loading: "lazy", alt: "Saved picture",
        }));
        start = match.index + match[0].length;
      }
      add(text.slice(start));
    } catch { view.textContent = "Couldn’t open saved chats. Close and try again."; }
  }

  /** Fetch with the chat's own token. The address of the picture alone is no use. */
  async function thumbnail(line, name, id) {
    const alt = "Picture from " + display(name);
    const button = make("button", "Loading picture…", { type: "button", disabled: true });
    line.append(button);
    try {
      const response = await own.picture(id);
      if (!response.ok) throw Error();
      const blob = await response.blob();
      if (!parts.lines.contains(line)) return;
      line.url = URL.createObjectURL(blob);
      const img = make("img", "", { alt, src: line.url });
      await img.decode();
      const near = parts.lines.scrollHeight - parts.lines.scrollTop - parts.lines.clientHeight < 40;
      button.replaceChildren(img);
      button.disabled = false;
      if (open && near) parts.lines.scrollTop = parts.lines.scrollHeight;
      button.onclick = () => {
        parts.large.ariaLabel = alt;
        parts.large.replaceChildren(img.cloneNode(), make("button", "Close", { type: "button" }));
        parts.large.showModal();
      };
    } catch { button.replaceWith(" ", make("small", "The picture is no longer here")); }
  }

  function discard(line) {
    clearTimeout(line.fades);
    if (line.url) URL.revokeObjectURL(line.url);
    line.remove();
  }
  function clear() {
    remove();
    parts.large.close();
    for (const line of [...parts.lines.children]) discard(line);
    speeches.clear();
  }

  /** Adds a line, or changes the one of the same speech. */
  const speeches = new Map();
  function put(name, text, kind = "", key, picture, from) {
    let line = key && speeches.get(key);
    if (key && !text) { line?.remove(); speeches.delete(key); return; }
    const near = parts.lines.scrollHeight - parts.lines.scrollTop - parts.lines.clientHeight < 40;
    if (!line) {
      line = make("p");
      if (key) speeches.set(key, line);
      parts.lines.append(line);
      if (parts.lines.childElementCount > LINES) discard(parts.lines.firstChild);
      if (!open && !kind.includes("note") && !kind.includes("own")) { unread++; draw(); }
    }
    line.className = kind;
    line.replaceChildren();
    if (name) {
      const sender = make("b");
      if (from === 0) sender.textContent = name;
      else sender.append(...playerLabel(name, own?.people.get(from)?.overseer));
      sender.append(": ");
      line.append(sender);
    }
    line.append(text);
    if (picture) thumbnail(line, name, picture);
    clearTimeout(line.fades);
    line.fades = setTimeout(() => line.classList.add("old"), FADES);
    if (open && near) parts.lines.scrollTop = parts.lines.scrollHeight;
  }
  const note = (text) => put("", text, "note");
  /** What someone waits for and doesn't get: also under the bar, as the chat may be closed. */
  const alarm = (text) => { note(text); if (parts) { tells(text); fault = true; } };

  const KEYS = { F1: "people", F2: "chat", F4: "voice" }, LETTERS = { Enter: "chat", KeyP: "voice" };
  addEventListener("keydown", (e) => {
    if (!live || live.hidden || e.repeat || e.isComposing || e.altKey || e.ctrlKey || e.metaKey) return;
    // Letters are only for this while one plays: not where one writes, nor on a button that has the focus.
    const plays = e.target === document.body || e.target.id === "picture";
    const what = KEYS[e.key] ?? (plays && !e.shiftKey && !taken(e.code) ? LETTERS[e.code] : undefined);
    if (!what || (what === "people" && !own)) return;
    e.preventDefault();
    e.stopPropagation();
    if (what === "people") list(!tabs.is_on("people"));
    else press(what, true);
  }, true);
  // Who does nothing for long, or looks at another page, is away. A gamepad counts as a key.
  let last = Date.now();
  for (const event of ["keydown", "pointerdown", "pointermove", "wheel", "gamepadconnected"]) addEventListener(event, () => { last = Date.now(); }, { capture: true, passive: true });
  const held_pad = () => [...navigator.getGamepads?.() ?? []].some((pad) => pad?.buttons.some((b) => b.pressed) || pad?.axes.some((a) => Math.abs(a) > 0.5));
  setInterval(() => {
    if (!own) return;
    if (held_pad()) last = Date.now();
    own.look(document.hidden || Date.now() - last > AWAY);
  }, 1000);

  return {
    draw,
    /** One has another name or picture now. */
    called(name) { own?.called(name, face()); draw(); },
    /** Goes to the chat of a world. `address` gives where it is now, `code` is its invitation. */
    enter(address, code, name, game) {
      own?.leave();
      build();
      tabs.add(people_tab);
      clear();
      unread = 0;
      drawn = "";
      own = connect({ address, code, name, game, kept, keep, make, draw, put, note, alarm, player, bubbles, face: face() });
      draw();
    },
    leave() {
      if (!own) return;
      own.leave();
      own = undefined;
      clear();
      bubbles?.clear();
      tabs.remove("people");
      draw();
    },
  };
}

// What helps when a browser gives no microphone or camera, by the name of its error.
const WHY = {
  NotAllowedError: (name) => `the browser or the computer doesn't allow it. Allow the ${name} for this page beside its address, and for the browser in the settings of the computer.`,
  NotFoundError: (name) => `the browser finds none. Plug a ${name} in, or choose one in the settings of the browser.`,
  NotReadableError: (name) => `the browser is allowed to, but the ${name} doesn't start. Another program may be using it, or another one is chosen in the browser.`,
};
/** So long may it take until a microphone is listened to, in milliseconds. */
const READY = 10_000;

/** What a page tells of its chat if that is saved, by a meta of the name chat-saved. */
function is_saved() { return document.querySelector('meta[name="chat-saved"]')?.content ?? ""; }

function connect({ address, code, name, game, kept, keep, make, draw, put, note, alarm, player, bubbles, face }) {
  const state = { call: false, voice: false, video: false, status: "", player: player() ?? 0 }, people = new Map(), local = {};
  const me = { state, people, name, face, away: false, quiet: true, known: false, hears: false, get writes() { return kept.writes !== false; } };
  let socket, over = false, again = 0, failures = 0, you = 0, stun = [], greeted = false, ear, busy = Promise.resolve();
  const send = (what) => socket?.readyState === WebSocket.OPEN && (socket.send(what instanceof Uint8Array ? what : JSON.stringify(what)), true);
  me.tell = () => { send({ state: { ...state, away: me.away, language: kept.language ?? "auto" } }); listen(); };
  me.toggles = () => tells("switched by hand");
  me.does = (status) => { state.status = status; me.tell(); draw(); };
  /** Every second: is one away, and who is one in the game by now? */
  me.look = (away) => {
    const number = player() ?? 0;
    if (me.away === away && state.player === number) return;
    me.away = away;
    state.player = number;
    me.tell();
    draw();
  };
  me.open = (to, on) => send({ open: { to, on } });
  me.showWords = videoWords => send({ videoWords });
  me.refuseFilm = refuseFilm => send({ refuseFilm });
  me.say = (text, picture) => send({ say: text, picture });
  me.picture = (id, body) => fetch(new URL("pictures" + (id ? "/" + id : ""), address().replace(/^ws/, "http")), {
    method: body ? "POST" : "GET", headers: { Authorization: "Bearer " + me.pictureToken }, body,
    mode: "same-origin", redirect: "error",
  });
  me.called = (now, picture) => {
    if (name === now && face === picture) return;
    me.name = name = now;
    me.face = face = picture;
    send({ called: { name, face } });
  };

  let livekit, relay, generation = 0, published;
  const speakers = new Map();
  let scene;
  /** How loud a microphone must be for its sound to be written down. An AI's lines are in the chat already, so while one is
      heard here, what is left of its voice in the microphone, out of loudspeakers, is not sent. Who speaks is louder. */
  let sounded = -Infinity, reading;
  // A visiting AI with a chat key has no server voice. Use an installed voice only,
  // in the call and in range. Never send these words to a browser's cloud service.
  function readHere(person, text) {
    if (!state.call || kept.ai === false || !person?.player || !text || reading) return;
    try {
      const synth = globalThis.speechSynthesis;
      if (!synth || synth.speaking || synth.pending) return;
      const at = bubbles?.position?.(person.player);
      if (at?.length !== 5) return;
      const volume = Math.min(1, (30 - Math.hypot(at[2], at[3], at[4])) / 24);
      if (!(volume > 0)) return;
      const lang = /[äö]|\b(moi|hei|olen|olet|joo|kyllä|ei|kiitos|tule|voin|torilla|nyt|ja|suoraan|terve|sinulle)\b/i.test(text) ? "fi" : "en";
      const voice = synth.getVoices().find(v => v.localService && v.lang.toLowerCase().split(/[-_]/)[0] === lang);
      if (!voice) return;
      const line = new SpeechSynthesisUtterance(text);
      Object.assign(line, { lang: voice.lang, voice, volume });
      line.onend = line.onerror = () => {
        if (reading?.line === line) { reading = undefined; sounded = performance.now(); }
      };
      reading = { line, person };
      synth.speak(line);
    } catch { reading = undefined; }
  }
  function stopReading() {
    if (!reading) return;
    reading = undefined;
    sounded = performance.now();
    try { speechSynthesis.cancel(); } catch {}
  }
  const wave = new Float32Array(2048);
  function least() {
    for (const { mix } of speakers.values()) {
      if (!mix) continue;
      mix.ear.getFloatTimeDomainData(wave);
      if (Math.hypot(...wave) / Math.sqrt(wave.length) > 0.002) sounded = performance.now();
    }
    return reading || performance.now() - sounded < 500 ? 0.03 : 0;
  }
  me.mix = () => {
    if (reading) {
      const at = bubbles?.position?.(reading.person.player);
      if (kept.ai === false || at?.length !== 5 || Math.hypot(at[2], at[3], at[4]) >= 30) stopReading();
    }
    for (const [id, sound] of speakers) {
      const person = people.get(id);
      if (person?.status !== "🤖" || !person.name.endsWith(" (AI)")) continue;
      const at = person.player && bubbles?.position?.(person.player);
      const distance = at?.length === 5 ? Math.hypot(at[2], at[3], at[4]) : 0;
      const volume = kept.ai === false ? 0 : Math.max(0, Math.min(1, (30 - distance) / 24));
      // Keep people's existing audio elements independent of the spatial mix.
      if (scene?.state === "running" && !sound.mix) {
        try {
          const source = scene.createMediaStreamSource(sound.srcObject);
          const pan = scene.createStereoPanner(), gain = scene.createGain();
          source.connect(pan).connect(gain).connect(scene.destination);
          sound.mix = { source, pan, gain, ear: scene.createAnalyser() };
          gain.connect(sound.mix.ear);
        } catch { /* Some browsers only support element volume. */ }
      }
      sound.muted = !!sound.mix || !volume;
      if (sound.mix) {
        sound.mix.gain.gain.value = volume;
        sound.mix.pan.pan.value = distance ? Math.max(-1, Math.min(1, at[2] / distance)) : 0;
      } else sound.volume = volume;
    }
  };
  function silence(id) {
    const sound = speakers.get(id);
    if (sound?.mix) {
      sound.mix.source.disconnect();
      sound.mix.gain.disconnect();
    }
    if (sound) sound.srcObject = null;
    speakers.delete(id);
  }
  function disconnect() {
    generation++;
    stopReading();
    relay?.leave();
    relay = published = undefined;
    for (const id of speakers.keys()) silence(id);
  }
  function failed() {
    const names = [...people.values()].filter(p => p.call).map(p => playerText(p.name, p.overseer));
    me.call(false);
    alarm("Voice disconnected" + (names.length ? " with " + names.join(", ") : "") + ". Join the call again.");
  }
  let sending = Promise.resolve();
  function publish() {
    const current = generation;
    sending = sending.then(async () => {
      if (!relay || current !== generation || published === local.voice) return;
      const room = relay, track = local.voice;
      if (published) await room.hush(published);
      if (current !== generation) return;
      published = track;
      if (track) { await room.speak(track); settles(); }
    }).catch(() => { if (current === generation) failed(); });
  }
  // For trying the relay out: `/play?relay=only`.
  const relayed = new URLSearchParams(location.search).get("relay") === "only";
  async function joinLive(credentials) {
    if (!state.call) return;
    disconnect();
    const current = generation;
    try {
      const { enter } = await import("./pkg/voice.js");
      if (current !== generation) return;
      const room = await enter({
        ...credentials, relayed,
        came(id, track) {
          if (current !== generation) return;
          silence(id);
          const sound = new Audio();
          speakers.set(id, sound);
          sound.srcObject = new MediaStream([track]);
          me.mix();
          sound.play().catch(() => note("Click on the game to hear " + (people.has(id) ? playerText(people.get(id).name) : "the call") + "."));
        },
        gone(id) { if (current === generation) silence(id); },
        over() { if (current === generation) failed(); },
      });
      if (current !== generation) return room.leave();
      relay = room;
      if (relayed) note("Voices go only through the relay.");
      publish();
    } catch { if (current === generation) failed(); }
  }

  function open() {
    const own = socket = new WebSocket(address());
    own.onopen = () => { if (socket === own) send({ hello: name, code, face, game, filmControl: true }); };
    own.onmessage = ({ data }) => { if (!over && socket === own) heard(JSON.parse(data)); };
    own.onclose = () => {
      if (socket === own) loseCamera();
      if (over || socket !== own) return;
      me.videoWords = undefined;
      me.pictureToken = undefined;
      me.saved = false;
      disconnect();
      for (const id of [...people.keys()]) gone(id);
      draw();
      again = setTimeout(open, retryDelay(failures++));
    };
  }
  /** Whose words those are, for a bubble. */
  const who = (id) => id === you ? { id, own: true, get player() { return state.player; } } : people.get(id);
  function heard(what) {
    if (what.lens) {
      clearTimeout(expiry);
      expiry = setTimeout(loseCamera, 3000);
      cameraFeed = { ...what.lens, expires: performance.now() + 3000 };
      cameraFeed.roster = () => [...people.values()];
      cameraFeed.clear = () => bubbles?.clear();
      if (what.lens.hidden !== false) {
        document.getElementById("picture").style.visibility = "hidden";
        cameraFeed.clear();
      }
      if (!what.you) return;
    }
    if (what.bubble || what.clearBubble) {
      if (cameraFeed?.hidden !== false) return;
      const person = people.get(what.clearBubble ?? what.bubble.from);
      if (!person) return;
      if (what.clearBubble) {
        person.speaking = 0;
        bubbles?.say(person, "");
      } else if (person.player === what.bubble.player) {
        person.speaking = performance.now() + 4000;
        bubbles?.say({ ...person, kodama: what.bubble.kodama }, what.bubble.text);
      }
      return;
    }
    if (what.you || typeof what.videoWords === "boolean") me.videoWords = what.videoWords;
    if (typeof what.refusesFilm === "boolean") me.refusesFilm = what.refusesFilm;
    if (what.you) {
      me.refusesFilm = what.refusesFilm;
      failures = 0;
      you = what.you;
      me.pictureToken = what.pictureToken;
      me.saved = what.saved;
      me.overseer = what.overseer;
      me.hears = what.hears;
      // Who only visits is seen, and no more.
      me.quiet = !!what.quiet;
      me.known = true;
      if (me.quiet && state.call) me.call(false);
      livekit = what.livekit;
      stun = what.stun;
      for (const person of what.people) people.set(person.id, person);
      if (!greeted) for (const { name, text, picture, from } of what.past) put(name, text, "", undefined, picture, from);
      // Told once to everyone who comes, before they write.
      if (is_saved() && kept.saved !== is_saved()) { note(is_saved()); kept.saved = is_saved(); keep(); }
      greeted = true;
      me.tell();
      meet();
    } else if (what.live) joinLive(what.live);
    else if (what.activity) bubbles?.say(who(what.from), what.activity, true, true);
    else if (what.said) {
      put(what.said.name, what.said.text, what.said.from === you ? "own" : "", undefined, what.said.picture, what.said.from);
      const person = who(what.said.from);
      if (what.localVoice) readHere(person, what.said.text);
      if (person && what.said.text) bubbles?.say(person, what.said.text);
    }
    else if (what.heard) {
      const { number, from, name, text, done } = what.heard;
      if (from === you && text && ear) { ear.answered = true; deaf = 0; }
      put(name, text, `heard${done ? "" : " begun"}${from === you ? " own" : ""}`, `${you}/${number}`, undefined, from);
      bubbles?.say(who(from), text, done);
    } else if (what.person) {
      const old = people.get(what.person.id);
      if (!old) note(`${playerText(what.person.name, what.person.overseer)} ${what.person.watches ? "watches the stream" : "is here"}.`);
      else if (old.name !== what.person.name) note(`${playerText(old.name, old.overseer)} is now ${playerText(what.person.name, what.person.overseer)}.`);
      else if (!old.call && what.person.call && !state.call) note(`${playerText(what.person.name, what.person.overseer)} is in the call. Press “Join the call” to hear them.`);
      if (cameraFeed && old && old.player !== what.person.player) bubbles?.say(old, "");
      people.set(what.person.id, Object.assign(old ?? {}, what.person));
      meet();
    } else if (what.left) {
      const old = people.get(what.left);
      if (old && !old.watches) note(`${playerText(old.name, old.overseer)} left.`);
      gone(what.left);
      if (cameraFeed) bubbles?.say(old, ""); else bubbles?.leaves(what.left);
    } else if (what.from) signal(what.from, what.signal).catch((error) => console.warn("A call:", error));
    draw();
  }

  // One way to each other person in the call. The one with the lower number begins it.
  function meet() {
    for (const person of people.values()) {
      if (state.call && person.call && (!livekit || state.video || person.video)) { if (!person.way && you < person.id) begin(person); }
      else end(person);
      if (livekit && state.call && person.voice) {
        person.waiting ??= setTimeout(() => {
          if (!speakers.has(person.id)) note("No voice from " + playerText(person.name, person.overseer) + ". Try rejoining the call.");
        }, 12000);
      } else {
        clearTimeout(person.waiting);
        person.waiting = undefined;
      }
      picture(person);
    }
  }
  function way(person) {
    const link = person.way = new RTCPeerConnection({ iceServers: stun.length ? [{ urls: stun }] : [] });
    const to = (signal) => { if (person.way === link) send({ to: person.id, signal }); };
    person.early = [];
    person.stream = new MediaStream();
    person.sound = new Audio();
    link.onicecandidate = ({ candidate }) => { if (candidate) to({ candidate }); };
    link.ontrack = ({ track }) => {
      if (track.kind === "audio") {
        if (livekit) return;
        person.sound.srcObject = new MediaStream([track]);
        person.sound.play().catch(() => note(`Click on the game to hear ${playerText(person.name, person.overseer)}.`));
      } else { person.stream.addTrack(track); picture(person); }
    };
    link.onconnectionstatechange = () => {
      if (person.way !== link) return;
      if (link.connectionState === "connected") person.tried = 0;
      if (link.connectionState !== "failed") return;
      person.tried = (person.tried ?? 0) + 1;
      if (person.tried === 2) note(`There is no direct way to ${playerText(person.name, person.overseer)}, so you can't hear each other. Another network may help. Text works.`);
      end(person);
      // Whoever begins it tries again, and the other one waits for that.
      setTimeout(() => { if (!over) meet(); }, 3000 * person.tried);
    };
    return { link, to };
  }
  async function begin(person) {
    const { link, to } = way(person);
    for (const kind of livekit ? ["video"] : ["audio", "video"]) link.addTransceiver(kind, { direction: "sendrecv" });
    await give(person);
    await link.setLocalDescription();
    to({ description: link.localDescription });
  }
  async function signal(from, { description, candidate }) {
    const person = people.get(from);
    if (!person || !state.call) return;
    if (description?.type === "offer") {
      end(person);
      const { link, to } = way(person);
      await link.setRemoteDescription(description);
      for (const each of link.getTransceivers()) each.direction = "sendrecv";
      await give(person);
      await link.setLocalDescription();
      to({ description: link.localDescription });
      await late(person, link);
    } else if (description) {
      const link = person.way;
      await link?.setRemoteDescription(description);
      if (link) await late(person, link);
    } else if (candidate && person.way) {
      if (person.way.remoteDescription) await person.way.addIceCandidate(candidate);
      else person.early.push(candidate);
    }
  }
  async function late(person, link) {
    for (const candidate of person.early.splice(0)) await link.addIceCandidate(candidate).catch(() => {});
  }
  /** Sends what the person has turned on, and nothing else. */
  async function give(person) {
    for (const each of person.way?.getTransceivers() ?? []) {
      const kind = each.receiver.track.kind;
      await each.sender.replaceTrack(kind === "audio" ? (livekit ? null : local.voice ?? null) : local.video ?? null);
      if (kind !== "video" || !local.video) continue;
      const how = each.sender.getParameters();
      if (how.encodings?.length) { how.encodings[0].maxBitrate = 500_000; await each.sender.setParameters(how).catch(() => {}); }
    }
  }
  function end(person) {
    if (!person.way) return;
    person.way.close();
    person.sound.srcObject = null;
    person.way = person.stream = person.sound = undefined;
    person.loud = false;
    picture(person);
  }
  function gone(id) {
    if (reading?.person.id === id) stopReading();
    const person = people.get(id);
    clearTimeout(person?.waiting);
    silence(id);
    people.delete(id);
    if (person) { person.video = false; end(person); picture(person); }
  }

  /** What a camera gives, for the bar and for the list of people. */
  function shows(stream) {
    const one = () => { const video = make("video", "", { muted: true, autoplay: true, playsInline: true, srcObject: stream }); video.play().catch(() => {}); return video; };
    return { stream, bar: one(), list: one() };
  }
  function picture(person) {
    const stream = person.video && person.stream?.getTracks().length ? person.stream : undefined;
    if (person.shows?.stream === stream) return;
    person.shows = stream && shows(stream);
    draw();
  }

  me.call = (yes) => {
    if (yes && livekit === "login") return note("Sign in to join the call.");
    if (state.call === yes) return;
    state.call = yes;
    if (yes && livekit && typeof AudioContext !== "undefined") {
      try {
        scene ??= new AudioContext();
        void scene.resume().catch(() => {});
      } catch { /* Element volume still works. */ }
    } else if (!yes && scene) { void scene.close(); scene = undefined; }
    if (!yes) { disconnect(); drop("voice"); drop("video"); }
    me.tell();
    meet();
    draw();
  };
  function drop(kind) {
    local[kind]?.stop();
    local[kind] = undefined;
    state[kind] = false;
    if (kind === "video") me.shows = undefined;
  }
  /** Turns the microphone or the camera on or off. One after the other, as a browser may ask first. */
  me.turn = (kind) => busy = busy.then(async () => {
    if (over) return;
    if (livekit === "login") return note("Sign in to join the call.");
    if (state[kind]) drop(kind);
    else {
      const what = kind === "voice" ? { audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true } }
        : { video: { width: { ideal: 640 }, height: { ideal: 480 }, frameRate: { ideal: 24, max: 30 } } };
      let track;
      const name = kind === "voice" ? "microphone" : "camera";
      // A browser asks without end, and its question is easily missed.
      const slow = setTimeout(() => alarm(`The browser hasn't given the ${name} yet. Answer its question, near the address of the page. If there is none, another program may be using the ${name}.`), 6000);
      try {
        if (!navigator.mediaDevices) throw new Error("the page must be open by https");
        [track] = (await navigator.mediaDevices.getUserMedia(what)).getTracks();
      } catch (error) { return alarm(`The ${name} can't be used: ${WHY[error.name]?.(name) ?? error.message}`); }
      finally { clearTimeout(slow); }
      if (over) return track.stop();
      local[kind] = track;
      state[kind] = true;
      if (kind === "voice") deaf = 0;
      // The person may pull it out, or take the permission back.
      track.onended = () => { if (local[kind] === track) me.turn(kind); };
      // Before any of it goes there.
      if (kind === "voice" && me.writes && typeof me.hears === "string" && kept.told !== me.hears) {
        note(`What you say is written here by ${me.hears}. Your speech goes to ${me.hears} to be turned into text. You can turn this off in chat.`);
        kept.told = me.hears;
        keep();
      }
      if (kind === "video") me.shows = shows(new MediaStream([track]));
      me.call(true);
    }
    me.tell();
    draw();
    if (livekit) { publish(); meet(); }
    for (const person of people.values()) await give(person).catch(() => {});
  }).catch((error) => {
    // Never on without a way to turn it off.
    drop(kind);
    me.tell();
    draw();
    alarm(`The ${kind === "voice" ? "microphone" : "camera"} is off, as something went wrong: ${error.message}`);
  });

  /** Sends one's speech to be written down, while the microphone is on and the person wants that. */
  function listen() {
    const track = state.voice && me.hears && me.writes ? local.voice : undefined;
    if (ear?.track === track) return;
    ear?.close();
    ear = undefined;
    if (!track) return;
    const audio = new AudioContext();
    // `came` is when the last sound came, to tell whether this has got stuck. A busy page takes a while to begin.
    const own = ear = { track, ready: false, speaks: false, came: performance.now() + READY, began: performance.now(), peak: 0, pieces: 0, said: 0, answered: false,
      state: () => audio.state, wake() { if (audio.state !== "running") void audio.resume().catch(() => {}); },
      close() { over = true; void audio.close(); send({ end: true }); } };
    let over = false;
    audio.audioWorklet.addModule("speaker.js").then(() => {
      if (over) return;
      const node = new AudioWorkletNode(audio, "ear", { numberOfOutputs: 0 }), cut = speech(audio.sampleRate);
      node.port.onmessage = ({ data }) => {
        if (ear !== own) return;
        if (data.some((x) => x)) { own.came = performance.now(); stuck = 0; }
        own.peak = Math.max(own.peak, Math.hypot(...data) / Math.sqrt(data.length));
        const parts = cut(data, least());
        own.speaks = parts.length > 0 && !parts.at(-1).end;
        if (own.speaks) own.said ||= performance.now();
        if (parts.at(-1)?.end) own.pieces++;
        for (const what of parts) send(what);
      };
      audio.createMediaStreamSource(new MediaStream([track])).connect(node);
      own.came = performance.now();
      own.ready = true;
      void audio.resume();
    }).catch((error) => {
      // One that is closed while it loads fails too, but another has taken its place.
      if (!over) note(`Speech can't be written down: ${error.message}`);
    });
  }

  /** A browser may leave the first one asleep, or give it nothing, such as when headphones change as the microphone
      goes on. Then another one is made. Not without end, as a microphone may also be muted. */
  let stuck = 0, deaf = 0;
  function wake() {
    if (!ear) return;
    const now = performance.now();
    if (now - ear.came < 2500) {
      // It gets sound, and still no text has come of it: nothing that is loud enough for speech since it began, or
      // speech without an answer. What the browser gives then can be of no use, and only a new one hears.
      if (ear.answered || deaf >= 4 || !ear.ready) return;
      if (ear.said ? now - ear.said < 6000 : now - ear.began < 8000 || !document.hasFocus()) return;
      deaf++;
      tells("no text");
      return anew();
    }
    if (stuck >= 5) return;
    stuck++;
    tells("no sound");
    anew();
  }
  /** For the log of the server: how the one that is given up was. Only numbers and states, nothing of what was said. */
  function tells(why) {
    if (!ear) return;
    const now = performance.now(), ago = (then) => Math.round((now - then) / 100) / 10;
    send({ ear: `${why}, ${ear.state()}, ready ${ear.ready}, age ${ago(ear.began)}, sound ${ago(ear.came)} ago, peak ${ear.peak.toFixed(4)}, pieces ${ear.pieces}, answered ${ear.answered}, track ${ear.track.readyState} ${ear.track.muted ? "muted" : "open"}, relay ${!!relay}` });
  }
  function anew() {
    ear?.close();
    ear = undefined;
    listen();
  }
  /** The call and new headphones can change how the browser hears, and what listened before then may hear nothing
      of use. It is made anew once that has settled, but not in the middle of a speech. */
  let settling;
  function settles(tries = 10) {
    clearTimeout(settling);
    settling = setTimeout(() => {
      if (!ear) return;
      if ((ear.speaks || !ear.ready) && tries) settles(tries - 1);
      else anew();
    }, 1000);
  }
  navigator.mediaDevices?.addEventListener?.("devicechange", changes);
  function changes() { settles(); }
  const touched = () => { stuck = 0; ear?.wake(); };
  for (const what of ["pointerdown", "keydown"]) addEventListener(what, touched, true);

  const loud = setInterval(() => {
    let changed = false;
    wake();
    me.mix();
    for (const person of state.call ? people.values() : []) {
      const level = person.voice && person.way?.getReceivers().find((r) => r.track.kind === "audio")?.getSynchronizationSources()[0]?.audioLevel || 0;
      if (person.loud !== level > 0.02) { person.loud = level > 0.02; changed = true; }
    }
    if (changed) draw();
  }, 250);

  me.leave = () => {
    loseCamera();
    over = true;
    disconnect();
    clearTimeout(again);
    clearInterval(loud);
    clearTimeout(settling);
    navigator.mediaDevices?.removeEventListener?.("devicechange", changes);
    for (const what of ["pointerdown", "keydown"]) removeEventListener(what, touched, true);
    if (scene) void scene.close();
    state.call = false;
    drop("voice");
    drop("video");
    listen();
    for (const id of [...people.keys()]) gone(id);
    socket?.close();
  };
  open();
  return me;
}

/** Cuts what a microphone gives into pieces of speech: samples for the server, and `end` after each.
    What is only the noise of a room is never sent. With `least` nothing quieter than that is, as there is a sound that is not to be heard. */
export function speech(rate) {
  let floor = 0.004, speaks = false, quiet = 0, rest = 0, sum = 0, many = 0, before = [];
  const step = rate / RATE;
  /** Whole samples at the lower rate, each the mean of those it stands for. */
  function lower(samples) {
    const out = [];
    for (const sample of samples) {
      sum += sample; many++; rest++;
      if (rest >= step) { rest -= step; out.push(Math.max(-1, Math.min(1, sum / many)) * 32767); sum = many = 0; }
    }
    return new Uint8Array(Int16Array.from(out).buffer);
  }
  return (samples, least = 0) => {
    const seconds = samples.length / rate;
    let part = lower(samples);
    const level = Math.hypot(...samples) / Math.sqrt(samples.length);
    const now = level > Math.max(0.008, floor * 3, least);
    if (least && !now) part = new Uint8Array(part.length);
    // The noise of the room is learned slowly upwards and at once downwards.
    // What is not to be heard is no noise of the room.
    if (!least) floor = level < floor ? level * 0.2 + floor * 0.8 : floor + (Math.min(level, 0.05) - floor) * seconds * (speaks ? 0.02 : 0.3);
    if (!speaks) {
      before.push(part);
      if (before.length * seconds > 0.35) before.shift();
      if (!now) return [];
      speaks = true;
      quiet = 0;
      return before.splice(0);
    }
    quiet = now ? 0 : quiet + seconds;
    if (quiet < 0.7) return [part];
    speaks = false;
    return [part, { end: true }];
  };
}
