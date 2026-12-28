// What the start page of a server with rooms and the page of a link share: asking the server,
// signing in with Kota, and what the owner of a room can do. A game never sees any of it.

/** The room and the invitation that a link has, as `https://play.example.org/play#ROOM.INVITATION`. */
export function readLink(link, origin) {
  try {
    const url = new URL(link);
    const [, room, invitation] = /^#([\w-]{16,64})\.([a-z0-9-]{20})$/.exec(url.hash) ?? [];
    if (!room || url.origin !== origin || url.pathname !== "/play") return;
    return { room, invitation, socket: `${origin.replace(/^http/, "ws")}/rooms/${room}/socket#${invitation}` };
  } catch { return; }
}

/** What the server answers, or null if it isn't ready. An error has its `status` and `why`. */
export async function request(path, data) {
  const response = await fetch(path, {
    method: data === undefined ? "GET" : "POST", credentials: "same-origin", redirect: "error", cache: "no-store",
    headers: data === undefined ? {} : { "Content-Type": "application/json" },
    body: JSON.stringify(data),
  });
  if (response.status === 202) return null;
  const answer = await response.json().catch(() => ({}));
  if (!response.ok) throw Object.assign(new Error("Room request failed"), { ...answer, status: response.status });
  return answer;
}

/** Words for what went wrong. */
export function words(error) {
  if (error.why === "gone") return "That game doesn't wait any more. Open it to others again in its menu.";
  if (error.why === "owners") return "Your account can't reserve places on this server.";
  if (error.why === "yours") return "You have a room already. Close it first.";
  if (error.why === "rooms") return "All rooms are in use now. Try again later.";
  if (error.why === "places" && error.status === 409) return `Only ${error.free} places are free now.`;
  return { 401: "Sign in with Kota first.", 403: "Only the owner of the room can do that.", 404: "This room is closed.",
    429: "That was too often. Wait for a moment." }[error.status] ?? "The server doesn't answer. Try again.";
}

export function make(tag, text = "", ...inner) {
  const element = document.createElement(tag);
  element.textContent = text;
  element.append(...inner);
  return element;
}

/** A button that can't be pressed again before `work` is done. What goes wrong goes to `tell`. */
export function button(text, work, tell) {
  const element = make("button", text);
  element.type = "button";
  element.onclick = async () => {
    element.disabled = true;
    try { await work(element); } catch (error) { tell(words(error)); } finally { element.disabled = false; }
  };
  return element;
}

const EVERY = 1500;
/** Signs in with Kota in a window of its own. Gives the person, or nothing if they gave up. */
export async function signIn(tell) {
  // It must be opened at once, or the browser takes it for an advertisement.
  const popup = window.open("about:blank", "_blank");
  if (!popup) return void tell("Your browser stopped the window of Kota. Allow it, and try again.");
  try {
    popup.opener = null;
    const { claim, url } = await request("/auth/start", {});
    if (new URL(url).protocol !== "https:") throw new Error("Not a safe address");
    popup.location.replace(url);
    tell("Sign in with Kota in the other window, and come back here.");
    for (const until = Date.now() + 300_000; Date.now() < until;) {
      await new Promise((done) => setTimeout(done, EVERY));
      const answer = await request("/auth/finish", { claim }).catch((error) => { if (error.status === 403) return {}; throw error; });
      if (!answer) continue;
      tell(answer.person ? "" : "You were not signed in.");
      return answer.person;
    }
    tell("Signing in took too long. Try again.");
  } catch (error) {
    popup.close();
    throw error;
  }
}
/** Signs in with Kota in place of this page, which comes back afterwards: see `signedIn`. */
export async function goSignIn() {
  const { claim, url } = await request("/auth/start", { back: location.pathname });
  if (new URL(url).protocol !== "https:") throw new Error("Not a safe address");
  sessionStorage.setItem("lohko:claim", claim);
  location.replace(url);
}
/** The person who comes back from Kota by `goSignIn`, or nothing if nobody does or they gave up. */
export async function signedIn() {
  const claim = sessionStorage.getItem("lohko:claim");
  sessionStorage.removeItem("lohko:claim");
  if (!claim) return;
  return (await request("/auth/finish", { claim }).catch((error) => { if (error.status === 403) return; throw error; }))?.person;
}

export const whoami = () => request("/auth/me").catch((error) => { if (error.status === 401) return undefined; throw error; });

/** The picture of a person, or their first letter. */
export function face(person) {
  const element = make("span", [...(person.name || "K")][0]);
  element.className = "face";
  if (person.picture?.startsWith("https://")) {
    const picture = new Image();
    picture.alt = "";
    picture.referrerPolicy = "no-referrer";
    picture.onload = () => element.replaceChildren(picture);
    picture.src = person.picture;
  }
  return element;
}

/** A link, and a button that copies it. */
export function linkBox(link) {
  const field = make("input");
  field.readOnly = true;
  field.value = link;
  field.ariaLabel = "Link for others";
  field.onfocus = () => field.select();
  const copy = make("button", "Copy the link");
  copy.type = "button";
  copy.onclick = async () => {
    field.select();
    try { await navigator.clipboard.writeText(link); copy.textContent = "Copied"; } catch { copy.textContent = "Copy what is selected"; }
    setTimeout(() => { copy.textContent = "Copy the link"; }, 2000);
  };
  const box = make("div", "", field, copy);
  box.className = "row link";
  return box;
}

export const minutes = (seconds) => seconds < 90 ? "a minute" : `${Math.round(seconds / 60)} minutes`;

/** All that the owner of a room sees and can do. `changed` gets the room after that, or nothing if it is closed. */
export function ownRoom(room, changed, tell, ...first) {
  const box = make("div");
  const taken = room.places - room.left;
  box.append(make("p", `${taken} of ${room.places} places are taken.`));
  if (room.ends !== undefined) {
    const words = room.came ? "Nobody is here." : "Nobody has come yet.";
    box.append(make("p", `${words} The places are given back in ${minutes(room.ends)}.`));
  }
  box.append(linkBox(room.invite));
  if (room.players.length) box.append(make("ul", "", ...room.players.map((p) => make("li", `${p.name || `Player ${p.id}`}${p.away ? " (lost the connection)" : ""}`))));
  else if (room.rosterAvailable === false) box.append(make("p", "This game doesn't tell who is there."));
  const row = make("div", "", ...first,
    button("Make a new link", async () => {
      if (!confirm("The old link stops working. Those who play now can go on. Make a new link?")) return;
      changed(await request(`/rooms/${room.id}/link`, {}));
    }, tell),
    button("Send everyone out", async () => {
      if (!confirm("Everyone is sent out, and the old link stops working. Send the new one to those who may come back. Go on?")) return;
      changed(await request(`/rooms/${room.id}/link`, { out: true }));
    }, tell),
    button("Close the room", async () => {
      if (!confirm("The game ends for everyone. Close the room?")) return;
      await request(`/rooms/${room.id}/stop`, {});
      changed();
    }, tell));
  row.className = "row";
  box.append(row);
  return box;
}
