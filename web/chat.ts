// What people of one world say to each other: text, what their microphones hear as text, and the
// letters by which their browsers find each other for voice and picture. Those go straight from
// browser to browser and never through here. The page's side is chat.js. Used by rooms.ts, and by
// any server that has a page for a world.
const TEXT = 500, NAME = 30, KEPT = 50, SIGNAL = 20_000;
// What a microphone hears comes as 16-bit samples at this rate.
const RATE = 16_000, LONGEST = 15 * RATE, SHORTEST = 0.3 * RATE, AGAIN = 1.2 * RATE;

/** One connection. `send` gives false if it didn't work. */
export type Wire = { send(text: string): unknown; close(why: string): void };
export type Hearing = ((wav: Uint8Array, language: string) => Promise<string>) & {
  /** Somebody will speak soon, so it can get ready. */
  wake?(): void;
};
export type Settings = {
  /** Writes down what is said. Without it nobody's speech is asked for. */
  hear?: Hearing;
  /** Servers that tell a browser its address outside, such as stun:stun.example.org:3478. */
  stun?: string[];
  most: number;
};

type Speech = { number: number; parts: Uint8Array[]; length: number; written: number; ended: boolean; waits: boolean };
type State = { call: boolean; voice: boolean; video: boolean };
type Person = { id: number; name: string; wire: Wire; state: State; language: string; speech?: Speech; words: Allowance; sound: Allowance };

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

/** Asks a whisper-server (of whisper.cpp) at this address. One at a time, as it has one graphics card. */
export function whisper(address: string): Hearing {
  let last: Promise<unknown> = Promise.resolve();
  const hear: Hearing = (wav, language) => {
    const own = last.then(async () => {
      const form = new FormData();
      form.set("file", new Blob([wav as BlobPart], { type: "audio/wav" }), "speech.wav");
      form.set("response_format", "json");
      form.set("language", language);
      const answer = await fetch(address, { method: "POST", body: form, signal: AbortSignal.timeout(20_000) });
      if (!answer.ok) throw Error(`It answers ${answer.status}`);
      const { text } = await answer.json() as { text?: unknown };
      return typeof text === "string" ? text : "";
    });
    last = own.catch(() => {});
    return own;
  };
  // It may only start when somebody asks, and is slow the first time.
  let woken = -Infinity;
  hear.wake = () => {
    if (performance.now() - woken < 60_000) return;
    woken = performance.now();
    hear(wav([], RATE), "en").catch(() => {});
  };
  return hear;
}

function wav(parts: Uint8Array[], length: number) {
  // Without parts it is silence.
  const bytes = new Uint8Array(44 + length), view = new DataView(bytes.buffer);
  const word = (at: number, text: string) => { for (let i = 0; i < 4; i++) bytes[at + i] = text.charCodeAt(i); };
  word(0, "RIFF"); view.setUint32(4, 36 + length, true); word(8, "WAVE"); word(12, "fmt ");
  view.setUint32(16, 16, true); view.setUint16(20, 1, true); view.setUint16(22, 1, true);
  view.setUint32(24, RATE, true); view.setUint32(28, RATE * 2, true); view.setUint16(32, 2, true); view.setUint16(34, 16, true);
  word(36, "data"); view.setUint32(40, length, true);
  let at = 44;
  for (const part of parts) { bytes.set(part, at); at += part.length; }
  return bytes;
}
/** What is left of the words without what isn't speech, such as [music] or (coughs). */
const plain = (text: string) => text.replace(/\[[^\]]*\]|\([^)]*\)|[♪*]/g, " ").replace(/\s+/g, " ").trim().slice(0, 2 * TEXT);
const line = (text: unknown, most: number) =>
  typeof text === "string" ? text.replace(/[\p{Cc}\p{Zl}\p{Zp}\p{Bidi_Control}]+/gu, " ").trim().slice(0, most) : "";

export class Chat {
  private people = new Map<number, Person>();
  private past: object[] = [];
  private next = 1;
  private spoken = 1;
  constructor(private settings: Settings) {}

  get size() { return this.people.size; }

  /** Somebody comes in, or nothing if there are too many. */
  enter(wire: Wire, name: unknown) {
    if (this.people.size >= this.settings.most) return;
    const person: Person = {
      id: this.next++, name: line(name, NAME) || "Player", wire, language: "auto",
      state: { call: false, voice: false, video: false },
      words: new Allowance(8, 60), sound: new Allowance(RATE * 2 * 1.5, RATE * 2 * 6),
    };
    wire.send(JSON.stringify({
      you: person.id, people: [...this.people.values()].map(shown), past: this.past,
      hears: !!this.settings.hear, stun: this.settings.stun ?? [],
    }));
    this.people.set(person.id, person);
    this.tell({ person: shown(person) }, person);
    return {
      hear: (data: string | Uint8Array) => {
        if (!this.people.has(person.id)) return;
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
    for (const person of [...this.people.values()]) { this.people.delete(person.id); person.wire.close("Closed"); }
    this.past = [];
  }

  private leave(person: Person) {
    if (!this.people.delete(person.id)) return;
    person.speech = undefined;
    this.tell({ left: person.id });
  }

  private tell(what: object, but?: Person) {
    const text = JSON.stringify(what);
    for (const person of this.people.values()) if (person !== but) person.wire.send(text);
  }

  /** False if this isn't from a page of ours. */
  private said(person: Person, text: string) {
    if (text.length > SIGNAL) return false;
    // Who sends too much is not heard, and still belongs to it.
    if (!person.words.take()) return true;
    let what: any;
    try { what = JSON.parse(text); } catch { return false; }
    if (!what || typeof what !== "object") return false;
    if ("say" in what) {
      const words = line(what.say, TEXT);
      if (!words) return true;
      const said = { from: person.id, name: person.name, text: words };
      this.past.push(said);
      if (this.past.length > KEPT) this.past.shift();
      this.tell({ said });
    } else if ("state" in what) {
      const { call, voice, video, language } = what.state ?? {};
      person.state = { call: call === true, voice: call === true && voice === true, video: call === true && video === true };
      if (typeof language === "string" && /^(auto|[a-z]{2})$/.test(language)) person.language = language;
      if (person.state.voice) this.settings.hear?.wake?.();
      else this.ended(person);
      this.tell({ person: shown(person) }, person);
    } else if ("to" in what) {
      const other = this.people.get(what.to);
      // Browsers only learn of each other when both have come to the call.
      if (other && other !== person && other.state.call && person.state.call)
        other.wire.send(JSON.stringify({ from: person.id, signal: what.signal }));
    } else if (what.end === true) this.ended(person);
    else return false;
    return true;
  }

  private sounds(person: Person, bytes: Uint8Array) {
    if (bytes.length % 2 || bytes.length > RATE) return false;
    if (!this.settings.hear || !person.state.voice || !person.sound.take(bytes.length)) return true;
    const speech = person.speech ??= { number: this.spoken++, parts: [], length: 0, written: 0, ended: false, waits: false };
    speech.parts.push(Uint8Array.from(bytes));
    speech.length += bytes.length;
    if (speech.length / 2 >= LONGEST) this.ended(person);
    else if ((speech.length - speech.written) / 2 >= AGAIN) void this.write(person, speech);
    return true;
  }

  private ended(person: Person) {
    const { speech } = person;
    if (!speech) return;
    person.speech = undefined;
    speech.ended = true;
    if (speech.length / 2 >= SHORTEST) void this.write(person, speech);
  }

  /** Writes down what there is by now. While that takes, more may come, which is then written, too. */
  private async write(person: Person, speech: Speech): Promise<void> {
    if (speech.waits) return;
    speech.waits = true;
    const { ended } = speech;
    speech.written = speech.length;
    let text = "";
    try { text = plain(await this.settings.hear!(wav(speech.parts, speech.length), person.language)); } catch { /* It goes on without. */ }
    speech.waits = false;
    // Whoever left isn't written down any further.
    if (!this.people.has(person.id)) return;
    if (text || ended) this.tell({ heard: { number: speech.number, from: person.id, name: person.name, text, done: ended } });
    if (speech.ended && !ended) return this.write(person, speech);
  }
}

const shown = ({ id, name, state }: Person) => ({ id, name, ...state });
