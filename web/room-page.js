// The page of a link to a room: https://play.example.org/play#ROOM.INVITATION. It tells who invites
// and what is free, waits for a place if there is none, and then app.js plays. The owner has the
// room behind the icon in the corner.
import { button, face, make, ownRoom, readLink, request, signIn, whoami, words } from "./room-ui.js";

const $ = (id) => document.getElementById(id);
const link = readLink(location.href, location.origin);
let person, about, playing = false, waits = 0;

// app.js asks this for what a page without rooms doesn't know.
globalThis.lohkoRoom = {
  // Without a room there is still the page, to say so.
  visit: link?.socket ?? "none",
  invitation: link && location.href,
  /** Is the game from the computer of whoever invites, and not one of this server? */
  foreign: false,
  /** The game has all of this in its own menu, so the page has no icon for it. */
  inside() { corner.hidden = true; document.querySelector("main").style.paddingTop = ""; },
  /** The room has a new link. This page goes on with it, also after it was loaded again. */
  moved(invite) {
    history.replaceState(null, "", invite);
    Object.assign(link, readLink(invite, location.origin));
    globalThis.lohkoRoom.invitation = invite;
  },
  /** Another room is another page. */
  go(invite) { location.href = invite; location.reload(); },
  /** The host said no. True if that is told here. */
  refused(why) {
    if (!/full/.test(why)) return false;
    playing = false;
    wait();
    return true;
  },
  /** The connection is gone. It is tried again, unless there is nothing to go back to. */
  async lost() {
    if (playing && await look() === null) { leave(); stop(); over(); }
  },
};
const { join, leave, stop } = await import("./app.js");

const form = $("join"), name = $("name"), come = form.querySelector("button");
const tell = (text) => { $("about").textContent = text; };
const places = (n) => n === 1 ? "1 place is" : `${n} places are`;

/** What everybody with the link may know, null if there is no such room any more, or undefined if nobody answers. */
async function look() {
  try {
    about = await request(`/rooms/${link.room}/about`);
    globalThis.lohkoRoom.foreign = !!about.own;
    return about;
  } catch (error) {
    return error.status === 404 ? null : undefined;
  }
}
function over() {
  playing = false;
  clearTimeout(waits);
  $("running").hidden = form.hidden = true;
  document.title = "Lohko";
  tell("This room is closed, or its link was changed. Ask whoever invited you for a new one.");
  if (!$("home")) {
    const home = make("a", "To the games");
    home.id = "home";
    home.href = "/";
    $("about").after(home);
  }
}
function invite() {
  document.title = `${about.name} · Lohko`;
  const who = about.by || "Somebody";
  if (about.world) {
    tell(`${about.name} is open to everybody. ${about.left ? `${places(about.left)} free of ${about.places}.` : `All ${about.places} places are taken now.`}`);
    come.textContent = about.left ? "Join the world" : "Wait for a place";
    return;
  }
  tell(`${who} invites you to play ${about.name}${about.own ? ", which runs on their own computer" : ""}. ${about.left ? `${places(about.left)} free of ${about.places}.` : `All ${about.places} places are taken now.`}`);
  come.textContent = !about.left ? "Wait for a place" : about.requiresLogin && !person ? "Sign in with Kota and play" : "Play";
}

function enter() {
  clearTimeout(waits);
  waits = 0;
  playing = true;
  come.disabled = false;
  tell("");
  join(link.socket, name.value);
}
/** Comes in as soon as somebody has left. */
async function wait() {
  clearTimeout(waits);
  $("running").hidden = true;
  form.hidden = false;
  come.textContent = "Stop waiting";
  waits = setTimeout(async () => {
    const now = await look();
    if (!waits) return;
    if (now === null) return over();
    if (now?.left) return enter();
    wait();
  }, 3000);
  tell(`${about?.name ?? "The room"} is full. You come in as soon as there is a place. Keep this page open.`);
}

form.onsubmit = async (e) => {
  e.preventDefault();
  if (waits) {
    clearTimeout(waits);
    waits = 0;
    return invite();
  }
  come.disabled = true;
  try {
    if (await look() === null) return over();
    if (about?.requiresLogin && !person && !(person = await signIn(tell))) return;
    icon();
    if (about?.left === 0) wait();
    else enter();
  } catch (error) {
    tell(words(error));
  } finally {
    come.disabled = false;
  }
};

// The account belongs to the page and not to the game. Whatever is written here isn't for the game either.
const corner = make("div");
corner.id = "lohko-account";
const root = corner.attachShadow({ mode: "open" });
const style = make("style", `
  :host { position: fixed; left: 12px; top: 12px; z-index: 5; font: 15px/1.45 Saira, system-ui, sans-serif; color: var(--ink); }
  button, input { font: inherit; color: inherit; background: var(--panel); border: 1px solid var(--line); border-radius: 4px; padding: 8px 12px; min-width: 0; }
  button { cursor: pointer; } button:hover { border-color: var(--ink); } :focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  #icon { padding: 0; width: 44px; height: 44px; border-radius: 50%; overflow: hidden; display: grid; place-items: center; }
  .face { display: grid; place-items: center; width: 100%; height: 100%; background: var(--accent); color: var(--bg); } img { width: 100%; height: 100%; object-fit: cover; }
  aside { margin-top: 6px; width: min(320px, calc(100vw - 24px)); max-height: calc(100dvh - 80px); overflow: auto; padding: 14px; background: var(--panel); border: 1px solid var(--line); border-radius: 4px; overflow-wrap: anywhere; }
  [hidden] { display: none; } p { margin: 0 0 10px; } ul { margin: 0 0 10px; padding-left: 20px; }
  .row { display: flex; flex-wrap: wrap; gap: 8px; margin-bottom: 10px; } .link input { flex: 1; }`);
const face0 = make("button"), menu = make("aside");
face0.id = "icon";
menu.hidden = true;
root.append(style, face0, menu);
document.body.append(corner);
document.querySelector("main").style.paddingTop = "76px";
for (const event of ["keydown", "keyup"]) root.addEventListener(event, (e) => {
  if (e.key === "Escape" && !menu.hidden) { shut(); face0.focus(); }
  e.stopPropagation();
});
const shut = () => { menu.hidden = true; face0.ariaExpanded = false; };
function icon() {
  face0.ariaLabel = person ? "Your account and room" : "Sign in with Kota";
  face0.title = person?.name ?? "Sign in with Kota";
  face0.replaceChildren(person ? face(person) : make("span", "☺"));
}
async function open(note = "") {
  face0.ariaExpanded = true;
  menu.hidden = false;
  const said = make("p", note), put = (...all) => menu.replaceChildren(said, ...all);
  const say = (text) => { said.textContent = text; };
  said.setAttribute("role", "status");
  if (!person) return put(button("Sign in with Kota", async () => {
    person = await signIn(say) ?? person;
    icon();
    if (person) await open();
  }, say));
  put();
  const parts = [make("p", person.name)];
  try {
    const own = link && (await request("/rooms")).find((r) => r.id === link.room);
    if (own) parts.push(ownRoom(own, (now) => {
      if (!now) { leave(); stop(); shut(); return over(); }
      globalThis.lohkoRoom.moved(now.invite);
      if (playing) { leave(); join(link.socket, name.value); }
      open("This is the new link.");
    }, say, button("Refresh", () => open(), say)));
  } catch (error) {
    if (error.status === 401) { person = undefined; icon(); return open("Sign in again."); }
    say(words(error));
  }
  const home = make("button", "All games");
  home.onclick = () => { location.href = "/"; };
  const row = make("div", "", home, button("Log out", async () => { await request("/auth/logout", {}); person = undefined; icon(); shut(); }, say));
  row.className = "row";
  put(...parts, row);
}
face0.onclick = () => { if (menu.hidden) open(); else shut(); };

icon();
if (!link || await look() === null) over();
else if (!about) tell("The server doesn't answer. Load the page again in a moment.");
else invite();
whoami().then((who) => {
  person = who;
  icon();
  if (person && !name.value) name.value = person.name.slice(0, 30);
  if (about && !playing && !waits && !form.hidden) invite();
}).catch(() => {});
document.documentElement.dataset.ready = "";
