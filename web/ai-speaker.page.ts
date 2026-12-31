// Private room, no game accounts or service credentials. The visitor uses
// the game's chat STT path and hears both LiveKit publishers.
import { mkdtempSync, rmSync } from "node:fs";
import { Chat, soniox } from "./chat";
import { fixture, tone } from "./soniox-fixture";
import { local, stop } from "./rehearsal";
import { stage, synthesis } from "./kodama";
import { liveKit } from "./livekit";
import { forward } from "./ai-lines";
import { listen, publisher } from "./ai-speaker";

const dir = mkdtempSync("/tmp/ai-speaker-"), path = dir + "/lines.sock";
const grant = liveKit(await local(18100)).room();
const service = fixture(dir);
const publish = await stage();
const heard = new Set<number>(), transcript: string[] = [], said: string[] = [];
const visitor = await stage({ report() {}, samples(_id: number, from: number, data: string) {
  if (!data) heard.add(from);
} });
const requests: string[] = [];
const say = synthesis(service.speak);
const server = listen(path, publisher(publish, () => ({ enabled: true, accounts: { a: "first", b: "second" } }),
  (voice, lang, text) => {
    requests.push(voice + "/" + lang);
    return say(service.speak.voices.indexOf(voice), lang, text);
  }));
const chat = new Chat({ most: 3, token: grant, speaker: forward(path),
  hear: soniox({ key: "fixture", address: service.hear.address, languages: ["fi", "en"] }) });
function enter(name: string, account?: string) {
  const who = chat.enter({ close() {}, send(raw) {
    const msg = JSON.parse(raw);
    if (account === "a" && msg.heard?.done) transcript.push(msg.heard.text);
    if (!account && msg.said) said.push(msg.said.text);
  } }, name, { signedIn: true, account })!;
  return (data: object) => who.hear(data instanceof Uint8Array ? data : JSON.stringify(data));
}
async function wait(until: () => boolean) {
  for (let i=0; i<150; i++) {
    if (until()) return;
    await Bun.sleep(100);
  }
  throw Error("missing speech or transcript");
}
let ok = false;
try {
  const person = enter("Visitor"), a = enter("Kuusi (AI)", "a"), b = enter("Koivu (AI)", "b");
  await visitor.join(1, grant(1), "world");
  a({ state: { status: "🤖", player: 12 } });
  b({ state: { status: "🤖", player: 13 } });
  for (const language of ["fi", "en"]) {
    person({ state: { call: true, voice: true, language } });
    person(tone().subarray(0, 16000));
    person({ end: true });
    await wait(() => transcript.length === (language === "fi" ? 1 : 2));
  }
  person({ say: "Hello" });
  a({ say: "Hei, tervetuloa torille!" });
  b({ say: "Hello, welcome to the square!" });
  await wait(() => heard.has(2) && heard.has(3));
  // One that leaves while it speaks doesn't hold up the next words of the others.
  const long = Buffer.alloc(48000 * 2 * 20), cut = publish.play(3, long).catch(() => {});
  await Bun.sleep(300);
  await publish.leave(3);
  const ended = await Promise.race([cut.then(() => true), Bun.sleep(3000).then(() => false)]);
  if (!ended) throw Error("a sound that was cut off never ends");
  ok = requests.join() === "first/fi,second/en" && said.length === 3 &&
    transcript.join() === "Kuka sinä olet?,What is your name?";
  console.log("Visitor received publishers", [...heard], "Soniox calls", requests, "AI heard", transcript);
} finally {
  chat.end();
  await server.stop(true);
  await visitor.close();
  await publish.close();
  rmSync(dir, { recursive: true, force: true });
  await stop(ok ? 0 : 1);
}
