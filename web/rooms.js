// The start page of a server with rooms: what is free, reserving places, and one's own room.
import { button, face, make, minutes, ownRoom, request, signIn, whoami, words } from "./room-ui.js";

const $ = (id) => document.getElementById(id);
const tell = (text) => { $("said").textContent = text; };
// A game that asked for a room says which game it is, and which program waits for the link.
const asked = new URLSearchParams(location.search);
const waits = /^\d{4}-[\w-]+$/.exec(asked.get("for") ?? "")?.[0];
$("waits").hidden = !waits;
$("mine").required = !!waits;
$("code").textContent = waits?.slice(0, 4) ?? "";
/** Games with a page of their own have rooms in their menu. This page is for the others, and for
    games outside of a browser. */
const here = () => waits ? games : games.filter((g) => !g.page);
/** The game runs on the computer of its owner, and is opened to others from there. */
const opens = !!waits && asked.has("own");
$("not").href = opens ? "/" : "/?" + new URLSearchParams({ game: asked.get("game") ?? "" });
$("opens").hidden = !opens;
$("reserve").querySelector("h2").textContent = opens ? "Open your game to friends" : "Reserve places";
$("what").hidden = opens;
if (opens) $("waits").firstChild.textContent = "Go on only if it is your own game, and it shows the code ";
let person, own = [], games = [], free = 0;

const game = () => games.find((g) => g.id === $("game").value);
function limits() {
  const [least, most] = game()?.people ?? [1, 1];
  Object.assign($("places"), { min: least, max: most });
  const now = Number($("places").value);
  // Most often friends come, so not the least.
  $("places").value = Math.max(least, Math.min(most, now || Math.max(1, Math.min(4, free))));
}
$("game").onchange = limits;

function show() {
  const needed = here().length > 0;
  $("who").hidden = $("one").hidden = !needed && !own.length;
  $("who").replaceChildren(...person
    ? [face(person), make("span", person.name), button("Log out", async () => { await request("/auth/logout", {}); person = undefined; own = []; show(); }, tell)]
    : [button("Sign in with Kota", login, tell)]);
  $("own").replaceChildren(...own.filter((room) => room.own || waits || here().some((g) => g.id === room.game)).map((room) => {
    if (room.own) {
      const now = (after) => { own = own.flatMap((r) => r !== room ? r : after ?? []); show(); look(); };
      return make("section", "", make("h2", `Your open game: ${room.name}`), ownRoom(room, now, tell));
    }
    const play = make("button", "Play");
    play.className = "main";
    play.onclick = () => { location.href = room.invite; };
    const changed = (now) => {
      own = own.flatMap((r) => r !== room ? r : now ?? []);
      show();
      look();
    };
    return make("section", "", make("h2", `Your room: ${room.name}`), ownRoom(room, changed, tell, play));
  }));
  $("reserve").hidden = !needed || own.length > 0;
  if (opens) $("reserve").querySelector("button.main").textContent = person ? "Open it and get a link" : "Sign in with Kota and open it";
}

async function login() {
  person = await signIn(tell) ?? person;
  show();
  await look();
}

let looking = 0;
/** Asks again now and then, but not for what someone is just writing. */
async function look() {
  clearTimeout(looking);
  try {
    const [places, rooms] = await Promise.all([request("/places"), person ? request("/rooms") : []]);
    free = places.free;
    const more = places.more === undefined ? "" : ` More may be free in ${minutes(places.more)}.`;
    $("free").textContent = free ? `${free} of ${places.all} places are free now.` : `All places are taken now.${more}`;
    const same = JSON.stringify(rooms.map(({ ends, ...r }) => r)) === JSON.stringify(own.map(({ ends, ...r }) => r));
    const late = rooms.some((r, i) => r.ends !== own[i]?.ends);
    own = rooms;
    // Not under the finger of someone who copies the link.
    if (!same || (late && !$("own").contains(document.activeElement))) show();
  } catch (error) {
    if (error.status === 401) { person = undefined; own = []; show(); }
    else tell(words(error));
  }
  if (!document.hidden) looking = setTimeout(look, 10_000);
}
document.addEventListener("visibilitychange", () => { if (!document.hidden) look(); });

$("reserve").querySelector("form").onsubmit = async (e) => {
  e.preventDefault();
  const press = e.target.querySelector("button");
  press.disabled = true;
  try {
    if (!person && !(person = await signIn(tell))) return;
    tell("Opening the room …");
    const room = await request("/rooms", { game: game().id, places: Number($("places").value), waits, own: opens || undefined });
    own = [room];
    tell(opens ? "Your game is open. Send the link to your friends, and go on playing. It closes with the game." : room.told ? "Your game goes there now. Send the link to your friends." : "The room is yours. Send the link to your friends.");
  } catch (error) {
    tell(words(error));
  } finally {
    press.disabled = false;
    show();
    look();
  }
};

try {
  [games, person] = await Promise.all([opens ? request(`/own?for=${waits}`).then((game) => [game]).catch((error) => {
    if (error.status !== 404) throw error;
    tell("That game doesn't wait any more. Open it to others again in its menu.");
    return [];
  }) : request("/games"), whoami()]);
  $("list").replaceChildren(...(waits ? [] : games.filter((g) => g.page)).map((g) => {
    const link = make("a", g.name);
    link.href = g.page;
    return link;
  }));
  $("games").hidden = !$("list").children.length;
  $("game").replaceChildren(...here().map((g) => {
    const element = make("option", g.name);
    element.value = g.id;
    return element;
  }));
  if (games.some((g) => g.id === asked.get("game"))) $("game").value = asked.get("game");
  else if (asked.get("game")) tell("That game isn't on this server. Here are those that are.");
  if (!games.length && !opens) tell("This server has no games now.");
  show();
  await look();
  limits();
} catch (error) {
  tell(words(error));
}
document.documentElement.dataset.ready = "";
