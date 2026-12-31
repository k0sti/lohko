// What the menu of an app can do on the server with rooms that its page is from: signing in, and
// a room of one's own. Scripts say `machine.server person, what, number`, and get `on_machine` with
// `about` 'server'. The account stays here: a script gets only what the person is called, how many
// places are free, and what the owner of a room sees.
import { minutes, readLink, request, signIn, whoami, words } from "./room-ui.js";

import { playerText } from "./chat.js";

/** As the engine writes values. What is undefined is left out. */
function value(v) {
  if (typeof v === "string") return { Text: v };
  if (typeof v === "boolean") return { Flag: v };
  if (typeof v === "number") return { Int: Math.round(v) };
  if (Array.isArray(v)) return { List: v.map(value) };
  return { Map: Object.fromEntries(Object.entries(v).filter(([, w]) => w !== undefined).map(([k, w]) => [k, value(w)])) };
}

export function tools({ session, game, at, join, called, again, moved, over, wake }) {
  let person, known = false, games, note = "", busy = false;
  const read = (link) => readLink(link, location.origin);
  /** Is this the room where one is now? */
  const here = (room) => !!at() && !!room.invite && read(room.invite)?.socket.split("#")[0] === at();
  /** The world that is always open, if this server has one. */
  const world = () => request("/world").catch((error) => { if (error.status === 404) return undefined; throw error; });

  async function state() {
    games ??= await request("/games");
    if (!known) { person = await whoami(); known = true; }
    const rooms = person ? await request("/rooms").catch((error) => {
      if (error.status !== 401) throw error;
      person = undefined;
      return [];
    }) : [];
    const [{ free, all }, open] = await Promise.all([request("/places"), world()]), room = rooms[0];
    const [least, most] = games.find((g) => g.id === game())?.people ?? [0, 0];
    return {
      room, told: {
        known: true, busy, note, signed: !!person, name: person?.name || "Player", free, all, least, most,
        world: open && { name: open.name, here: here(open), players: open.here, places: open.places, left: open.left, link: open.invite },
        room: room && {
          name: room.name, here: here(room), places: room.places, taken: room.places - room.left, link: room.invite,
          ends: room.ends === undefined ? undefined : minutes(room.ends),
          players: room.players.map((p) => `${playerText(p.name || `Player ${p.id}`)}${p.away ? " (lost the connection)" : ""}`),
        },
      },
    };
  }
  /** Tells the app of this person, unless another has begun meanwhile. */
  async function tell(who, app = session()) {
    let told;
    try { ({ told } = await state()); } catch (error) { told = { known: true, failed: true, note: words(error) }; }
    if (!app || session() !== app) return;
    app.tell_server(who, JSON.stringify(value(told)));
    wake();
  }
  function enter(invite, name) {
    if (globalThis.lohkoRoom) return globalThis.lohkoRoom.go(invite);
    join(read(invite).socket, name || called() || person?.name || "");
  }

  const work = {
    async login(who) { person = await signIn((text) => { note = text; tell(who); }) ?? person; known = true; if (!person) return; note = ""; const open = await world(); if (open && here(open)) again(); },
    async logout() { await request("/auth/logout", {}); person = undefined; note = "You are signed out."; },
    async create(who, places) { enter((await request("/rooms", { game: game(), places })).invite); },
    async world() {
      const open = await world();
      if (!open?.invite) note = "The world opens in a moment. Try again.";
      else if (!open.left) note = "The world is full now. Try again in a while.";
      else enter(open.invite);
    },
    async go() { const { room } = await state(); if (room) enter(room.invite); },
    async link() {
      const { room } = await state(), own = room && here(room);
      if (!room) return;
      const now = await request(`/rooms/${room.id}/link`, {});
      if (own) moved(read(now.invite).socket, now.invite);
      note = "The old link no longer works. Send the new one.";
    },
    async out() {
      const { room } = await state(), own = room && here(room);
      if (!room) return;
      const now = await request(`/rooms/${room.id}/link`, { out: true });
      note = "Everyone was sent out. There is a new link.";
      if (!own) return;
      moved(read(now.invite).socket, now.invite);
      join(read(now.invite).socket, called() || person?.name || "");
    },
    async close() { const { room } = await state(); if (room) await request(`/rooms/${room.id}/stop`, {}); note = "The room is closed."; },
  };

  return {
    /** The address of the room that a link of this server leads to. */
    socket: (link) => read(link)?.socket,
    async obey(who, what, number) {
      globalThis.lohkoRoom?.inside();
      if (what === "look") return tell(who);
      if (!Object.hasOwn(work, what) || busy) return;
      busy = true;
      note = "";
      const app = session();
      try { await work[what](who, number); }
      catch (error) {
        if (error.status === 401) person = undefined;
        note = words(error);
      } finally { busy = false; }
      await tell(who, app);
    },
    /** Goes to a room by its link. The world here is only left if there is a place in that one. */
    async visit(who, link, name) {
      const app = session(), to = read(link);
      const no = (why) => { if (session() === app) { app.tell_failed(who, why); wake(); } };
      if (!to) return no(`A link looks like ${location.origin}/play#letters.`);
      try {
        const about = await request(`/rooms/${to.room}/about`);
        if (!about.left) return no("That room is full.");
        if (about.requiresLogin && !(person ??= await whoami())) return no("Sign in with Kota first.");
        if (session() === app) enter(link, name);
      } catch (error) { no(error.status === 404 ? "That room is closed, or its link was changed." : words(error)); }
    },
    /** The connection is gone. It is tried again, unless there is nothing to go back to. */
    async lost() {
      const room = /\/rooms\/([\w-]+)\/socket$/.exec(at() ?? "")?.[1], own = at();
      // What is being done with the room may be why.
      if (room && !busy) await request(`/rooms/${room}/about`).catch((error) => { if (error.status === 404 && at() === own) over(); });
    },
  };
}
