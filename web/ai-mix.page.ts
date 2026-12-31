// The actual in-game chat controls with a synthetic microphone and two
// synthetic remote tracks. ai-speaker.page.ts covers the real transport.
import { chromium } from "playwright-core";
import { mkdtempSync, rmSync } from "node:fs";
import { Chat } from "./chat";

const home = mkdtempSync("/tmp/ai-mix-");
let sent = 0;
const hearing = Object.assign(() => ({ sound(part: Uint8Array) { if (part.some((byte) => byte)) sent++; }, end() {} }), { by: "Soniox" });
const chat = new Chat({ most: 4, hear: hearing, token: () => ({ address: "", token: "" }) });
const wire = { send() {}, close() {} };
chat.enter(wire, "Kuusi (AI)")!.hear(JSON.stringify({ state: { status: "🤖", player: 4 } }));
chat.enter(wire, "Other");
const guide = chat.enter(wire, "Guide (AI)", { keyed: true })!;
guide.hear(JSON.stringify({ state: { status: "🤖", player: 5 } }));
const say = (say: string) => guide.hear(JSON.stringify({ say }));
let visitor: ReturnType<Chat["enter"]>;
const server = Bun.serve({ hostname: "127.0.0.1", port: 0,
  fetch(req, server) {
    if (server.upgrade(req)) return;
    const path = new URL(req.url).pathname;
    if (path === "/chat.js" || path === "/speaker.js") return new Response(Bun.file(import.meta.dir + path));
    if (path === "/pkg/voice.js") return new Response(`
      export async function enter({came}) {
        const ctx = new AudioContext();
        for (const id of [1,2]) {
          const out = ctx.createMediaStreamDestination(), tone = ctx.createOscillator();
          tone.connect(out);
          tone.start();
          came(id, out.stream.getAudioTracks()[0]);
        }
        return {leave(){ctx.close()}, speak(){}, hush(){}};
      }`, { headers: { "content-type": "text/javascript" } });
    return new Response(`<!doctype html><meta name="chat-saved" content="This chat is saved."><body><script type=module>
      import {chat} from "/chat.js";
      const AudioElement = window.Audio;
      window.sounds = [];
      navigator.mediaDevices.getUserMedia = async () => {
        const ctx = new AudioContext(), out = ctx.createMediaStreamDestination(), tone = ctx.createOscillator(), quiet = ctx.createGain();
        quiet.gain.value = 0.03; tone.connect(quiet).connect(out); tone.start();
        return out.stream;
      };
      window.Audio = class extends AudioElement { constructor(){super();sounds.push(this)} };
      window.distance = 2;
      window.spoken = [];
      window.statuses = [];
      Object.defineProperty(window, "speechSynthesis", { value: {
        getVoices: () => [{lang:"fi-FI", localService:false}, {lang:"fi-FI", localService:true}],
        speak: line => spoken.push(line), cancel: () => window.cancelled = true
      }});
      window.SpeechSynthesisUtterance = class { constructor(text){this.text=text} };
      const tabs = {all:[],add(t){this[t.id]=t},remove(){},pushed(){},is_on(){return false},
        turn(id,on){this[id].changed(on)}};
      chat({tabs,bubbles:{position(){return [0,0,distance,0,0]},say(_,text,done,activity){if(activity) statuses.push(text)}}})
        .enter(()=>"ws://"+location.host+"/chat","test","Visitor");
    </script>`, { headers: { "content-type": "text/html" } });
  },
  websocket: {
    message(socket, bytes) {
      if (!visitor) visitor = chat.enter({ send: text => socket.send(text), close: () => socket.close() }, "Visitor", { signedIn: true });
      else visitor.hear(bytes);
    },
  },
});
const browser = await chromium.launch({ executablePath: Bun.which("chromium")!,
  env: { PATH: process.env.PATH, HOME: home, XDG_CONFIG_HOME: home, FONTCONFIG_FILE: process.env.FONTCONFIG_FILE },
  args: ["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream", "--autoplay-policy=no-user-gesture-required"] });
try {
  const page = await browser.newPage();
  page.setDefaultTimeout(5000);
  page.on("pageerror", e => console.error(e.message));
  await page.goto(server.url.href);
  await page.locator("#chat .lines").getByText("This chat is saved.").waitFor();
  await page.getByRole("button", { name: /Join the call/ }).click();
  await page.waitForFunction("sounds[0]?.mix?.gain.gain.value === 1 && sounds[0].mix.pan.pan.value === 1");
  await page.evaluate("distance=18");
  await page.waitForFunction("sounds[0].mix.gain.gain.value === 0.5");
  await page.getByRole("button", { name: "Microphone off (P)" }).click();
  await page.getByText(/Your speech goes to Soniox/).waitFor();
  // The microphone gives the AI's voice as loudspeakers leave it there. It isn't sent, until the AI is still.
  await page.waitForTimeout(3000);
  if (sent) throw Error("the voice of an AI was sent to be written down");
  await page.evaluate("distance=99");
  for (let n = 0; !sent && n < 50; n++) await page.waitForTimeout(100);
  if (!sent) throw Error("who speaks after an AI is not written down");
  await page.evaluate("distance=18");
  await page.getByRole("button", { name: "Chat (Enter)" }).click();
  await page.getByText(/The sound is not kept. This chat is saved.$/).waitFor();
  say("/status fi route");
  await page.waitForFunction('statuses[0] === "🗺️ Etsin reittiä" && !spoken.length');
  say("Moi!");
  await page.waitForFunction('spoken[0]?.voice.localService && spoken[0].volume === 0.5 && spoken[0].text === "Moi!"');
  await page.getByText("AI voices on", { exact: true }).click();
  await page.waitForFunction("sounds[0].mix.gain.gain.value === 0 && !sounds[1].muted");
  await page.waitForFunction("window.cancelled");
  say("Kiitos!");
  await page.getByText("Guide (AI): Kiitos!", { exact: true }).waitFor();
  if (!await page.evaluate("spoken.length === 1")) throw Error("muted AI was spoken");
  console.log("Passed: direction, distance, Soniox notice, AI mute, person still audible, AI not written down, told that the chat is saved");
} finally {
  await browser.close();
  await server.stop(true);
  rmSync(home, { recursive: true, force: true });
}
