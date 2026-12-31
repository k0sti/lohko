import { CameraPrivacy } from "./camera-privacy";
import { Wishes, wish } from "./camera-wishes.js";
import type { SavedChats } from "./saved-chats";
import type { Line } from "./ai-lines";
// What people of one world say to each other: text and pictures, what their microphones hear as text,
// and the letters by which their browsers find each other for calls. Calls go straight from
// browser to browser and never through here. Everyone sees who is there, with a small picture and an
// emoji for what they do. The page's side is chat.js. Used by rooms.ts, and by
// any server that has a page for a world.

// How far words carry, in metres.
const NEAR = 30;
// An AI visiting with a chat key can show one short public activity, never a transcript.
// Send with say, for example "/status fi route". These never go to other AIs or chat history.
const activities = new Map([
  ["fi route", "🗺️ Etsin reittiä"], ["en route", "🗺️ Finding the way"],
  ["fi feedback", "📝 Kirjaan palautetta"], ["en feedback", "📝 Taking feedback"],
  ["fi check", "🔎 Tarkistan asiaa"], ["en check", "🔎 Checking"],
  ["fi drive", "🚗 Ajan"], ["en drive", "🚗 Driving"],
]);
const TEXT = 500, NAME = 30, KEPT = 50, SIGNAL = 20_000, FACE = 12_000;
// What a microphone hears comes as 16-bit samples at this rate.
const RATE = 16_000, LONGEST = 30 * RATE, SHORTEST = 0.3 * RATE;

/** One connection. `send` gives false if it didn't work. */
export type Wire = { send(text: string): unknown; close(why: string): void };
/** Begins to write down one speech. `tell` gets all of its words so far, again and again, and at last with `done`. */
export type Hearing = ((language: string, tell: (text: string, done: boolean) => void) => { sound(bytes: Uint8Array): void; end(): void }) & {
  /** Whose service it is, if speech goes on to one. People are told. */
  by?: string;
};
export type Settings = {
  /** Pictures share one limit across all rooms of the server. */
  pictures?: Pictures;
  saved?: SavedChats;
  /** Writes down what is said. Without it nobody's speech is asked for. */
  hear?: Hearing;
  /** Servers that tell a browser its address outside, such as stun:stun.example.org:3478. */
  stun?: string[];
  speaker?: (line: Line) => void;
  token?: (id: number, speaker?: boolean) => { address: string; token: string };
  /** Where each player is and which game connection has their seat. Absent in games without bodies. */
  positions?: () => Map<number, { game: string; at: number[]; spectatorId?: string }> | undefined;
  /** The account that speaks without a body, only with those who ask. */
  overseer?: string;
  cameraPrivacy?: CameraPrivacy;
  kodamas?: string[];
  /** The camera films everyone: nobody is offered "Don't film me", and who asks for it is told so. */
  filmsAll?: boolean;
  // All game links must have a matching chat with working privacy controls.
  covered?: (has: (game: string, account: string) => boolean) => boolean;
  most: number;
};

/** What is said without a pause. Only `early` until there is enough for words. */
type Speech = { wordVersion?: number; before: number; listeners: { id: number; open: boolean }[]; early: Uint8Array[]; length: number; hears?: ReturnType<Hearing> };
/** `status` is an emoji or nothing, `away` is told by the page itself, and `player` is their number in the game. */
type State = { call: boolean; voice: boolean; video: boolean; status: string; away: boolean; player: number };
/** Who is `quiet` is only seen by the others: they neither write nor hear, and have no picture. */
type Person = {
  camera?: boolean; spectatorId?: string; controls?: boolean;
  /** A change of audience or seat invalidates unfinished transcripts. */
  wordVersion: number;
  videoState?: boolean;
  /** Only a camera keeps the speakers whose bubbles it may need to remove. */
  bubbles?: Set<number>;
  /** Watches the live stream. They are only in the list of people, and take no place in the world. */
  watches?: boolean;
  pictureToken?: string;
  /** The word shared with the game connection. */
  game?: string; old: boolean; overseer: boolean; keyed: boolean;
  /** The account for ticks and past lines. Only those allowed to use the AI speaker also have `account`. */
  history?: string; account?: string; signedIn: boolean;
  id: number; name: string; quiet: boolean; face: string; wire: Wire; state: State;
  answers: number; language: string; speech?: Speech; words: Allowance; sound: Allowance;
};

// Only a signed-in account can be recognised the next time.
type Key = string | number;
const key = (p: Person): Key => p.history ?? p.id;
type Said = { from: number; name: string; text: string; picture?: string };

export const PICTURE = 500_000;
/** Check the file's own mark against the type it came with. */
export function matches(type: string, bytes: Uint8Array) {
  const starts = (...mark: number[]) => mark.every((n, i) => bytes[i] === n);
  switch (type) {
    case "image/png": return starts(137, 80, 78, 71, 13, 10, 26, 10);
    case "image/jpeg": return starts(255, 216, 255);
    case "image/webp": return starts(82, 73, 70, 70) && bytes[8] === 87 && bytes[9] === 69 && bytes[10] === 66 && bytes[11] === 80;
    default: return false;
  }
}

/** Until its line comes, only the connection that put a picture here can use it. */
export class Pictures {
  private all = new Map<string, { bytes: Uint8Array; type: string; owner?: string }>();
  private size = 0;
  private recent = new Map<string, number>();

  add(owner: string, account: string | undefined, type: string, bytes: Uint8Array) {
    const who = account ? "account/" + account : owner, count = this.recent.get(who) ?? 0;
    if (count >= 6) return;
    this.recent.set(who, count + 1);
    const id = crypto.randomUUID();
    this.all.set(id, { bytes, type, owner });
    this.size += bytes.length;
    while (this.size > 60_000_000) this.forget(this.all.keys().next().value!);
    // Each upload counts for a full minute. Give an unsent picture that long too.
    setTimeout(() => {
      const left = this.recent.get(who)! - 1;
      if (left) this.recent.set(who, left); else this.recent.delete(who);
      if (this.all.get(id)?.owner) this.forget(id);
    }, 60_000).unref();
    return id;
  }

  get(id: string) { return this.all.get(id); }

  forget(id: string) {
    const picture = this.all.get(id);
    if (picture) this.size -= picture.bytes.length;
    this.all.delete(id);
  }

  left(owner: string) {
    for (const [id, picture] of this.all) if (picture.owner === owner) this.forget(id);
  }
}

/** So much in a second, and so much at once. */
class Allowance {
  private left: number;
  private at = performance.now();
  constructor(private each: number, private most: number) { this.left = most; }
  take(size = 1) {
    const now = performance.now();
    this.left = Math.min(this.most, this.left + (now - this.at) / 1000 * this.each);
    this.at = now;
    if (size > this.left) return false;
    this.left -= size;
    return true;
  }
}

export type Soniox = { key: string; languages?: string[]; address?: string };
/** Speech as text by Soniox. `languages` are those that are likely if a person chose none. */
export function soniox({ key, languages = [], address = "wss://stt-rt.eu.soniox.com/transcribe-websocket" }: Soniox): Hearing {
  let told = "";
  const hear: Hearing = (language, tell) => {
    // Bun can send a header with it, which its type of the browser's class doesn't say.
    const socket = new (WebSocket as any)(address, { headers: { Authorization: `Bearer ${key}` } }) as WebSocket;
    const waits: Array<string | Uint8Array> = [JSON.stringify({
      model: "stt-rt-v6", audio_format: "pcm_s16le", sample_rate: RATE, num_channels: 1,
      language_hints: language === "auto" ? languages : [language], enable_language_identification: true,
    })];
    let sure = "", all = "", over = false, late: Timer | undefined;
    const send = (what: string | Uint8Array) => {
      if (socket.readyState === WebSocket.OPEN) socket.send(what as any);
      else if (!over) waits.push(what);
    };
    const finish = (why = "") => {
      if (over) return;
      over = true;
      clearTimeout(late);
      // Once for each reason, or a wrong key would fill the log.
      if (why && why !== told) console.error(`Soniox: ${told = why}`);
      socket.close();
      tell(all, true);
    };
    socket.onopen = () => { for (const what of waits.splice(0)) socket.send(what as any); };
    socket.onmessage = ({ data }) => {
      if (over) return;
      let part: any;
      try { part = JSON.parse(data); } catch { return finish("Its answer is odd"); }
      if (part.error_code) return finish("Transcription rejected");
      let guess = "";
      for (const { text, is_final } of part.tokens ?? []) {
        // Those in brackets are marks, such as <end>.
        if (typeof text !== "string" || text.startsWith("<")) continue;
        if (is_final) sure += text; else guess += text;
      }
      const old = all;
      all = sure + guess;
      if (part.finished) finish();
      else if (all !== old) tell(all, false);
    };
    socket.onclose = ({ code }) => finish(`It has closed too early (${code})`);
    return {
      sound: send,
      end() {
        // An empty text says that there is no more.
        send("");
        late ??= setTimeout(() => finish("It takes too long"), 10_000);
      },
    };
  };
  hear.by = "Soniox";
  return hear;
}

const line = (text: unknown, most: number) =>
  typeof text === "string" ? text.replace(/[\p{Cc}\p{Zl}\p{Zp}\p{Bidi_Control}]+/gu, " ").trim().slice(0, most) : "";

/** Only small pictures that a page has drawn, and never an address. */
const picture = (face: unknown) =>
  typeof face === "string" && face.length <= FACE && /^data:image\/(webp|jpeg|png);base64,[A-Za-z0-9+/]+=*$/.test(face) ? face : "";
const emoji = (status: unknown) => typeof status === "string" && status.length <= 32 && /^\p{RGI_Emoji}$/v.test(status) ? status : "";

export class Chat {
  private people = new Map<number, Person>();
  private open = new Map<Key, Set<Key>>();
  private overseer?: Person;
  private past: { said: Said; listeners: Set<Key> }[] = [];
  private next = 1;
  private spoken = 1;
  private world = crypto.randomUUID();

  private ai(p: Person) {
    return p.overseer || p.name.endsWith(" (AI)") && p.state.status === "🤖";
  }

  private voice(p: Person, text?: string) {
    if (!p.account || !p.signedIn || !this.settings.speaker || !this.settings.token) return;
    try {
      this.settings.speaker({ world: this.world, id: p.id, account: p.account, text,
        grant: text ? this.settings.token(p.id, true) : undefined });
    } catch { /* Optional speech cannot interrupt the chat. */ }
  }
  private wishes = new Wishes();
  private request?: { owner: string; before: number };
  private privacy: CameraPrivacy;
  constructor(private settings: Settings) {
    this.privacy = settings.cameraPrivacy ?? new CameraPrivacy();
  }

  private hidden() {
    const people = [...this.people.values()];
    if (this.settings.filmsAll) return false;
    const missing = people.some(p => !p.camera && !p.overseer && !p.watches && (p.quiet || !p.spectatorId));
    const covered = this.settings.covered?.((game, account) => people.some(p =>
      p.controls && !p.quiet && p.game === game && p.spectatorId === account));
    return this.privacy.blocked || missing || covered === false;
  }

  private lens(camera: Person, hidden = this.hidden()) {
    // Don't replay an earlier direction to a camera that just joined.
    const request = !hidden && this.request && camera.id < this.request.before ? this.wishes.current : null;
    return { hidden, request: request ?? null };
  }

  refreshCamera() {
    const cameras = [...this.people.values()].filter(p => p.camera);
    if (!cameras.length) return;
    const hidden = this.hidden();
    for (const camera of cameras) {
      if (hidden) camera.bubbles?.clear();
      camera.wire.send(JSON.stringify({ lens: this.lens(camera, hidden) }));
    }
  }

  private preference(p: Person) {
    return p.spectatorId ? this.privacy.refuses(p.spectatorId) : true;
  }

  private wordSetting(p: Person) {
    if (p.quiet || p.overseer || !p.signedIn || !p.spectatorId) return;
    return this.settings.cameraPrivacy?.showsWords(p.spectatorId);
  }

  private showWords(p: Person, on: boolean) {
    if (!p.spectatorId || this.wordSetting(p) === undefined) return;
    this.privacy.showWords(p.spectatorId, on);
    if (!on && this.request?.owner === p.spectatorId) this.request = undefined;
    for (const other of this.people.values()) {
      if (other.spectatorId !== p.spectatorId) continue;
      const videoWords = this.wordSetting(other);
      if (videoWords === undefined) continue;
      other.wire.send(JSON.stringify({ videoWords }));
      if (!videoWords) {
        other.wordVersion++;
        for (const camera of this.people.values()) if (camera.bubbles?.delete(other.id))
          camera.wire.send(JSON.stringify({ clearBubble: other.id }));
      }
    }
  }

  // A name, a robot emoji and even a native login alone prove nothing.
  private kodama(p: Person) {
    return p.keyed || !!(p.signedIn && p.account && p.account === p.spectatorId && this.settings.kodamas?.includes(p.account));
  }

  // The overseer only answers those who ticked it. Keep all selected conversations off camera.
  private publicSeat(p: Person, spoken: boolean) {
    if (p.quiet || p.overseer || !p.videoState || !p.game || !p.state.player || this.open.has(key(p))) return false;
    if (!this.wordSetting(p) && (spoken || !this.kodama(p))) return false;
    const seat = this.settings.positions?.()?.get(p.state.player);
    return seat?.game === p.game && seat.spectatorId === p.spectatorId && !this.hidden();
  }

  private bubble(p: Person, text: string, spoken = false, before = this.next) {
    if (!text || /^[\/@]/.test(text) || !this.publicSeat(p, spoken)) return;
    const message = JSON.stringify({ bubble: { from: p.id, player: p.state.player, text, kodama: this.kodama(p) } });
    for (const camera of this.people.values()) if (camera.bubbles && camera.id < before) {
      camera.bubbles.add(p.id);
      camera.wire.send(message);
    }
  }

  private cameraWords(p: Person, text: string, spoken = false, onlyHide = false, before = this.next) {
    if (p.camera || p.overseer) return false;
    if (!this.settings.cameraPrivacy && !p.spectatorId) return false;
    const camera = [...this.people.values()].find(x => x.camera);
    const action = wish(text)?.action;
    if (!action || onlyHide && action !== "hide") return false;
    // A delayed or misheard transcript must never lift a refusal.
    if (spoken && action === "show") return true;
    const privacy = action === "hide" || action === "show";
    if (!privacy && (!camera || p.quiet || !p.spectatorId || this.open.has(key(p)))) return false;
    // In a filmed world even a direction can carry private words in its target.
    if (!privacy && this.settings.cameraPrivacy && !this.publicSeat(p, spoken)) return false;
    if (privacy && this.settings.filmsAll) {
      // Never let anybody believe that they aren't filmed.
      if (action === "hide" && !p.quiet) p.wire.send(JSON.stringify({ said: { from: camera?.id ?? p.id, name: camera?.name ?? "Camera (AI)",
        text: wish(text)?.fi ? "Kuvauksesta ei voi nyt kieltäytyä. Kun nimessäni on 🔴, kaikki täällä voivat näkyä lähetyksessä."
          : "Refusing isn't possible now. While my name has 🔴, everyone here can be seen in the stream." } }));
      return true;
    }
    if (privacy && p.spectatorId) {
      this.privacy.set(p.spectatorId, action === "hide");
      for (const other of this.people.values()) if (other.spectatorId === p.spectatorId)
        other.wire.send(JSON.stringify({ refusesFilm: this.preference(other) }));
    }
    const answer = p.spectatorId && this.wishes.take(p.spectatorId, this.kodama(p), text, Date.now()/1000);
    if (answer && p.spectatorId) this.request = { owner: p.spectatorId, before };
    if (privacy || answer) this.refreshCamera();
    if (camera && answer && !p.quiet && !(action === "show" && this.preference(p)))
      p.wire.send(JSON.stringify({ said: { from: camera.id, name: camera.name, text: answer } }));
    return privacy;
  }

  get size() { return this.people.size; }

  /** The token goes only to this connection, in its greeting. A new connection can see
      old pictures only by the same account that got the line. */
  pictures(token: string) {
    const pictures = this.settings.pictures;
    const p = [...this.people.values()].find(p => p.pictureToken === token);
    if (!pictures || !p || p.quiet) return;
    return {
      add: (type: string, bytes: Uint8Array) => {
        // The connection may have closed while the bytes came in.
        if (this.people.has(p.id)) return pictures.add(token, p.history, type, bytes);
      },
      get: (id: string) => {
        if (this.people.has(p.id) && this.past.some(({ said, listeners }) => said.picture === id && listeners.has(key(p))))
          return pictures.get(id);
      },
    };
  }

  /** Somebody comes in, or nothing if there are too many. */
  enter(wire: Wire, name: unknown, how: {
    camera?: boolean; watches?: boolean; spectatorId?: string; controls?: boolean;
    page?: boolean; keyed?: boolean; game?: string; history?: string; account?: string; signedIn?: boolean; quiet?: boolean; face?: unknown;
  } = {}) {
    const { face, game, account, history = account, signedIn = false } = how;
    // Camera connections never join the audience for speech, messages or activities.
    const quiet = !!how.camera || !!how.watches || !!how.quiet;
    const overseer = !how.watches && signedIn && !!history && history === this.settings.overseer;
    if (overseer && this.overseer) {
      const old = this.overseer;
      this.leave(old);
      old.wire.close("Replaced");
    }
    const inside = [...this.people.values()].filter(p => !p.watches).length;
    if (!overseer && !how.watches && inside >= this.settings.most + (this.overseer ? 1 : 0)) return;
    const person: Person = {
      bubbles: how.camera ? new Set() : undefined, wordVersion: 0,
      camera: how.camera, watches: how.watches, spectatorId: how.spectatorId, controls: how.controls,
      pictureToken: !quiet && this.settings.pictures ? crypto.randomUUID() : undefined,
      overseer, keyed: !!how.keyed, old: !!how.page && !game && !overseer && !quiet, game,
      history: signedIn ? history : undefined, answers: 0, account, signedIn,
      id: this.next++, name: line(name, NAME) || "Player", quiet, face: quiet ? "" : picture(face), wire, language: "auto",
      state: { call: false, voice: false, video: false, status: overseer ? "🤖" : "", away: false, player: 0 },
      words: new Allowance(8, 60), sound: new Allowance(RATE * 2 * 1.5, RATE * 2 * 6),
    };
    if (overseer) this.overseer = person;
    // A chat outside of rooms has always shown its last lines to newcomers.
    const past = quiet ? [] : this.past.filter(({ said, listeners }) =>
      !said.picture && !this.settings.positions && !this.settings.overseer || listeners.has(key(person))).map(({ said }) => said);
    wire.send(JSON.stringify({
      videoWords: this.wordSetting(person),
      lens: person.camera ? this.lens(person) : undefined,
      refusesFilm: this.settings.cameraPrivacy && !this.settings.filmsAll && !person.camera && !person.watches && !overseer ? this.preference(person) : undefined,
      pictureToken: person.pictureToken, saved: this.settings.saved && !!person.history,
      livekit: this.settings.token ? signedIn ? "ready" : "login" : undefined, you: person.id, overseer: overseer || undefined,
      people: [...this.people.values()].map(p => this.listed(p, person)), past, quiet,
      hears: this.settings.hear && !quiet ? this.settings.hear.by ?? true : false, stun: this.settings.stun ?? [],
    }));
    for (const p of this.people.values()) p.wire.send(JSON.stringify({ person: this.listed(person, p) }));
    this.people.set(person.id, person);
    if (!person.camera) this.refreshCamera();
    if (person.old && this.settings.positions?.()) this.reload(person);
    return {
      hear: (data: string | Uint8Array) => {
        if (!this.people.has(person.id) || person.watches) return;
        if (!(typeof data === "string" ? this.said(person, data) : this.sounds(person, data))) {
          this.leave(person);
          wire.close("Not understood");
        }
      },
      leave: () => this.leave(person),
    };
  }

  /** The world is closed, or everyone is sent out. */
  end() {
    for (const person of [...this.people.values()]) {
      this.people.delete(person.id);
      if (person.pictureToken) this.settings.pictures!.left(person.pictureToken);
      this.voice(person); this.ended(person); person.wire.close("Closed");
    }
    this.overseer = undefined;
    this.open.clear();
    for (const { said } of this.past) if (said.picture) this.settings.pictures!.forget(said.picture);
    this.past = [];
  }

  private leave(person: Person) {
    if (!this.people.delete(person.id)) return;
    if (person.pictureToken) this.settings.pictures!.left(person.pictureToken);
    if (person.overseer) this.overseer = undefined;
    if (!person.history) {
      this.open.delete(person.id);
      for (const [from, to] of this.open) if (to.delete(person.id) && !to.size) this.open.delete(from);
    }
    this.voice(person);
    this.ended(person);
    for (const p of this.people.values()) p.bubbles?.delete(person.id);
    this.tell({ left: person.id });
    this.refreshCamera();
  }

  private tell(what: object, but?: Person) {
    const text = JSON.stringify(what);
    for (const person of this.people.values()) if (person !== but) person.wire.send(text);
  }

  private reload(p: Person) {
    p.old = false;
    p.wire.send(JSON.stringify({ said: { from: 0, name: "Server", text: "Reload this page to hear people nearby in chat." } }));
  }

  private sends(from: Person, to: Person) {
    return this.open.get(key(from))?.has(key(to)) ?? false;
  }

  /** Only the two concerned see a tick, also when either comes back. */
  private listed(p: Person, viewer: Person) {
    return { ...whole(p), sending: this.sends(viewer, p) || undefined, receiving: this.sends(p, viewer) || undefined };
  }

  /** A room has at most 64 players and an overseer. Forget the oldest absent account. */
  private limit(choices: Set<Key> | Map<Key, Set<Key>>, most: number) {
    if (choices.size <= most) return;
    const here = new Set([...this.people.values()].map(key));
    for (const k of choices.keys()) if (!here.has(k)) {
      choices.delete(k);
      return;
    }
  }

  private choose(person: Person, other: Person, on: boolean) {
    if (person === other || person.quiet || other.quiet || person.overseer) return;
    const from = key(person), to = key(other), all = this.open.get(from) ?? new Set<Key>();
    if (on) {
      for (const p of this.people.values()) if (key(p) === from) p.wordVersion++;
      all.add(to);
      this.open.set(from, all);
      this.limit(all, 64);
      this.limit(this.open, 1024);
    } else {
      all.delete(to);
      if (!all.size) this.open.delete(from);
    }
    // A person may have more than one page open.
    for (const a of this.people.values()) {
      if (key(a) !== from) continue;
      for (const b of this.people.values()) {
        if (a === b || key(b) !== to) continue;
        a.wire.send(JSON.stringify({ person: { ...shown(b), sending: on } }));
        b.wire.send(JSON.stringify({ person: { ...shown(a), receiving: on } }));
      }
    }
  }

  /** Check the seat each time. The number can be given to somebody else. */
  private listeners(speaker: Person) {
    const places = this.settings.positions?.();
    const at = (p: Person) => {
      if (!p.game || !p.state.player) return;
      const place = places?.get(p.state.player);
      if (place?.game === p.game) return place.at;
    };
    const from = at(speaker), all: Speech["listeners"] = [];
    for (const p of this.people.values()) {
      if (p.quiet) continue;
      if (places && p.old) this.reload(p);
      const to = at(p);
      const near = !p.overseer && !speaker.overseer && (p === speaker || !places ||
        from && to && Math.hypot(from[0] - to[0], from[1] - to[1], from[2] - to[2]) <= NEAR);
      const open = speaker.overseer ? this.sends(p, speaker) : this.sends(speaker, p);
      // For those who hear only by a tick, check that it is still on when the words come.
      if (near || open) all.push({ id: p.id, open: !near });
    }
    return all;
  }

  /** Use only deliveries that went through. If two pages heard it, being near takes precedence. */
  private save(speaker: Person, said: Said, heard: { p: Person; open: boolean }[]) {
    const saved = this.settings.saved;
    if (!saved || !speaker.history) return;
    const member = (p: Person) => ({ key: p.history!, name: p.name, ai: this.ai(p) });
    const from = member(speaker), near = new Map<string, Person>(), far = new Map<string, Person>();
    for (const { p, open } of heard) {
      if (!p.history || p.history === from.key) continue;
      (open ? far : near).set(p.history, p);
    }
    const picture = said.picture && this.settings.pictures?.get(said.picture);
    const image = picture ? { id: said.picture!, ...picture } : undefined;
    if (near.size) saved.append([from, ...Array.from(near.values(), member)], said.text, image);
    for (const [key, other] of far) if (!near.has(key)) saved.append([from, member(other)], said.text, image);
  }

  private remember(said: Said, listeners: Set<Key>) {
    this.past.push({ said, listeners });
    if (this.past.length > KEPT) {
      const old = this.past.shift()!.said.picture;
      if (old) this.settings.pictures!.forget(old);
    }
  }

  /** False if this isn't from a page of ours. */
  private said(person: Person, text: string) {
    if (text.length > SIGNAL) return false;
    // Who sends too much is not heard, and still belongs to it.
    const allowed = person.words.take();
    let what: any;
    try { what = JSON.parse(text); } catch { return false; }
    if (!what || typeof what !== "object") return false;
    if ("videoWords" in what) {
      if (Object.keys(what).length === 1 && typeof what.videoWords === "boolean" && (allowed || !what.videoWords))
        this.showWords(person, what.videoWords);
      return true;
    }
    // The privacy button is separate from chat history. Always accept refusals.
    if (typeof what.refuseFilm === "boolean" && (allowed || what.refuseFilm)) {
      this.cameraWords(person, what.refuseFilm ? "don't film me" : "you can film me");
      return true;
    }
    if (!allowed) {
      if (typeof what.say === "string") this.cameraWords(person, line(what.say, TEXT), false, true);
      return true;
    }
    if ("open" in what) {
      const other = this.people.get(what.open?.to);
      if (other && typeof what.open.on === "boolean") this.choose(person, other, what.open.on);
    } else if ("say" in what) {
      const words = Array.from(line(what.say, TEXT * 2)).slice(0, TEXT).join("");
      const plain = Object.keys(what).length === 1;
      if (words && this.cameraWords(person, words, false, !plain)) return true;
      if (person.quiet || !words && !what.picture) return true;
      const ai = this.ai(person);
      const localVoice = person.keyed && ai && person.state.player && !person.state.call;
      if (localVoice && words.startsWith("/status ")) {
        const activity = activities.get(words.slice(8));
        if (activity) for (const { id, open } of this.listeners(person)) {
          const p = this.people.get(id)!;
          if (!open && p !== person && !this.ai(p)) p.wire.send(JSON.stringify({ activity, from: person.id }));
        }
        return true;
      }
      // An answer continues the speaker's run, and counts for each listener too.
      // Even where two groups meet, the third cannot prompt another AI.
      if (ai && person.answers >= 3) return true;
      const answer = ai ? person.answers + 1 : 0;
      const said: Said = { from: person.id, name: person.name, text: words };
      if ("picture" in what) {
        const picture = this.settings.pictures?.get(what.picture);
        if (!picture?.owner || picture.owner !== person.pictureToken) return true;
        delete picture.owner;
        said.picture = what.picture;
      }
      const message = JSON.stringify(localVoice ? { said, localVoice: true } : { said }), listeners = new Set<Key>();
      const heard = [];
      for (const { id, open } of this.listeners(person)) {
        const p = this.people.get(id)!;
        // The overseer has no place of its own. Each conversation keeps its own count.
        if (p.overseer) {
          if (answer >= 3) continue;
        } else {
          if (ai && p.answers >= 3) continue;
          p.answers = ai ? Math.max(answer, p.answers + 1) : 0;
          if (p !== person && p.answers === 3 && this.ai(p)) continue;
        }
        if (p.wire.send(message) !== false) {
          listeners.add(key(p));
          heard.push({ p, open });
        }
      }
      if (plain) this.bubble(person, words);
      this.save(person, said, heard);
      this.remember(said, listeners);
      if (words && ai && person.state.player && !person.state.call) this.voice(person, words);
    } else if ("state" in what) {
      if (person.overseer) return true;
      if (person.old && this.settings.positions?.()) this.reload(person);
      const { voice, video, language, status, away, player } = what.state ?? {}, call = what.state?.call === true && !person.quiet && (!this.settings.token || person.signedIn);
      if (call && !person.state.call && person.signedIn && this.settings.token)
        person.wire.send(JSON.stringify({ live: this.settings.token(person.id) }));
      // Don't assume an unfamiliar client is speaking openly.
      person.videoState = Object.keys(what).length === 1 && Object.keys(what.state ?? {}).every(k =>
        ["call", "voice", "video", "language", "status", "away", "player"].includes(k));
      if (!person.videoState || person.state.player !== player) person.wordVersion++;
      person.state = {
        call, voice: call && voice === true, video: call && video === true,
        status: emoji(status), away: away === true, player: Number.isInteger(player) && player > 0 && player < 1e6 ? player : 0,
      };
      if (typeof language === "string" && /^(auto|[a-z]{2})$/.test(language)) person.language = language;
      if (!person.state.voice) this.ended(person);
      this.tell({ person: shown(person) }, person);
    } else if ("called" in what) {
      if (person.camera) return true;
      // Another name or avatar, in the middle of it.
      person.name = line(what.called?.name, NAME) || person.name;
      person.face = person.quiet ? "" : picture(what.called?.face);
      this.tell({ person: whole(person) }, person);
    } else if ("to" in what) {
      const other = this.people.get(what.to);
      // Browsers only learn of each other when both have come to the call.
      if (other && other !== person && other.state.call && person.state.call)
        other.wire.send(JSON.stringify({ from: person.id, signal: what.signal }));
    } else if (what.end === true) this.ended(person);
    // Why a page gave up what listened to its microphone. No words and no names.
    else if (typeof what.ear === "string") console.log(`Microphone: ${what.ear.replace(/[^\w ,.-]/g, "").slice(0, 240)}`);
    else return false;
    return true;
  }

  private sounds(person: Person, bytes: Uint8Array) {
    if (bytes.length % 2 || bytes.length > RATE) return false;
    if (!this.settings.hear || !person.state.voice || !person.sound.take(bytes.length)) return true;
    // Check consent both when speech starts and when the final words arrive.
    const speech = person.speech ??= {
      wordVersion: this.publicSeat(person, true) ? person.wordVersion : undefined, before: this.next,
      listeners: this.listeners(person), early: [], length: 0,
    };
    // It is only lent.
    const own = Uint8Array.from(bytes);
    speech.length += own.length;
    if (speech.hears) speech.hears.sound(own);
    else {
      speech.early.push(own);
      if (speech.length / 2 < SHORTEST) return true;
      const number = this.spoken++;
      speech.hears = this.settings.hear(person.language, (words, done) => {
        // Whoever left isn't written down any further.
        if (!this.people.has(person.id)) return;
        const text = line(words, 2 * TEXT);
        if (!text && !done) return;
        if (done && text) {
          const share = speech.wordVersion === person.wordVersion;
          if (!this.cameraWords(person, text, true, !share, speech.before) && share) this.bubble(person, text, true, speech.before);
        }
        const said = { from: person.id, name: person.name, text }, accounts = new Set<string>();
        const message = JSON.stringify({ heard: { number, ...said, done } });
        const heard = [];
        for (const { id, open } of speech.listeners) {
          const p = this.people.get(id);
          if (!p || open && !this.sends(person, p)) continue;
          if (open && done && text && p.history) accounts.add(p.history);
          if (done && text && !this.ai(person)) p.answers = 0;
          if (p.wire.send(message) !== false && done && text) heard.push({ p, open });
        }
        if (done && text) this.save(person, said, heard);
        if (accounts.size) this.remember(said, accounts);
      });
      for (const part of speech.early.splice(0)) speech.hears.sound(part);
    }
    if (speech.length / 2 >= LONGEST) this.ended(person);
    return true;
  }

  private ended(person: Person) {
    person.speech?.hears?.end();
    person.speech = undefined;
  }
}

const shown = ({ id, name, quiet, state, overseer, watches }: Person) => ({ id, name, quiet, ...state, overseer: overseer || undefined, watches: watches || undefined });
/** With the picture, which goes to each only once. */
const whole = (person: Person) => ({ ...shown(person), face: person.face });
