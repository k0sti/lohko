// The live stream of the world for everyone, for those signed in with Kota. While it is open, they are
// in the world's list of people as somebody who watches: the server's side is `watch` in rooms.ts.
import { readLink, request, signIn, whoami } from "./room-ui.js";
import Hls from "./hls.js";

const $ = (id) => document.getElementById(id), video = $("video"), STREAM = "/live/hls/stream.m3u8";
/** Words over the picture, or none. */
const tell = (text) => { $("said").textContent = text; };
const wait = (ms) => new Promise((done) => setTimeout(done, ms));
let person, player;
// On the front page of lohko.app these ways out are beside this.
$("play").hidden = $("credits").hidden = $("site").hidden = window.top !== window;

function out() {
  person = undefined;
  player?.destroy();
  player = undefined;
  $("here").hidden = $("sound").hidden = $("full").hidden = true;
  $("in").hidden = false;
  tell("");
}

/** Whether the camera sends now. */
async function sends() {
  const got = await fetch(STREAM, { cache: "no-store" });
  if (got.status === 401) { out(); return false; }
  return got.ok && !(await got.text()).includes("offline");
}

/** Plays while the camera sends, and waits for it when it doesn't. */
async function plays() {
  while (person) {
    const on = await sends().catch(() => false);
    if (!person) return;
    if (!on) { tell("The camera is off now. The picture comes here when it is on again."); await wait(8000); continue; }
    let end; const ended = new Promise((done) => { end = done; });
    if (Hls.isSupported()) {
      player = new Hls({ enableWorker: false });
      player.on(Hls.Events.ERROR, (_, error) => { if (error.fatal) end(); });
      player.loadSource(STREAM);
      player.attachMedia(video);
    } else {
      video.src = STREAM;
      video.onerror = end;
    }
    video.onplaying = () => tell("");
    video.onended = end;
    video.play().catch(() => tell(""));
    await ended;
    player?.destroy();
    player = undefined;
    await wait(3000);
  }
}

/** Tells the world that one watches, and here who is there. */
async function watches() {
  for (let tries = 0; person; tries++) {
    const link = readLink((await request("/world").catch(() => ({}))).invite ?? "", location.origin);
    if (link) await new Promise((done) => {
      const socket = new WebSocket(link.socket.replace(/\/socket#.*$/, "/chat?watch")), people = new Map(); let you;
      const draw = () => { // Only who watches: who is in the world is seen there.
        $("here").textContent = `${[...people.values()].filter((p) => p.watches).length + 1} watching. In the world they see your name.`;
        $("here").hidden = false;
      };
      socket.onopen = () => socket.send(JSON.stringify({ hello: person?.name, code: link.invitation }));
      socket.onmessage = ({ data }) => {
        const what = JSON.parse(data);
        if (what.you) { you = what.you; tries = 0; for (const p of what.people) people.set(p.id, p); }
        else if (what.person && what.person.id !== you) people.set(what.person.id, { ...people.get(what.person.id), ...what.person });
        else if (what.left) people.delete(what.left);
        else return;
        draw();
      };
      socket.onclose = () => { $("here").hidden = true; done(); };
    });
    await wait(Math.min(60_000, 3000 * 2 ** Math.min(tries, 5)));
  }
}

function enter(who) {
  person = who;
  $("in").hidden = true;
  $("sound").hidden = false;
  $("full").hidden = !document.fullscreenEnabled;
  tell("The picture is coming…");
  void plays();
  void watches();
}
/** Browsers let sound on only at a click. */
function sound(on) {
  video.muted = !on;
  $("sound").textContent = on ? "Sound off" : "Sound on";
  if (person) video.play().catch(() => {});
}
$("wishes").onclick = () => { $("wishes").hidden = true; sound(true); };
$("sound").onclick = () => sound(video.muted);
$("full").onclick = () => document.fullscreenElement ? document.exitFullscreen() : $("stage").requestFullscreen();
$("in").onclick = async () => {
  $("in").disabled = true;
  try { const who = await signIn((text) => { if (text) tell(text); }); if (who) enter(who); }
  catch { tell("Kota doesn't answer now. Try again in a moment."); }
  finally { $("in").disabled = false; }
};
whoami().then((who) => who ? enter(who) : out(), () => { out(); tell("Kota doesn't answer now. Try again in a moment."); });
