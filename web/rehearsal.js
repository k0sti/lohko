import { Room, RoomEvent, Track } from "livekit-client";
import { route } from "./kodama-media.js";

const el = id => document.getElementById(id);
const room = new Room();
const audio = new AudioContext();
const sources = new Map();
const meters = new Map();
function move() {
  for (const [id, { pan, volume }] of sources) {
    const dx = (id === "1" ? 25 : 75) - Number(el("place").value);
    pan.pan.value = dx / 80;
    volume.gain.value = Math.min(1, 16 / Math.hypot(dx, 10));
  }
}
el("place").oninput = move;
room.on(RoomEvent.TrackSubscribed, (track, _, who) => {
  const id = who.identity;
  if (!["1","2"].includes(id)) return;
  const stream = new MediaStream([track.mediaStreamTrack]);
  const sink = new Audio();
  sink.srcObject = stream;
  sink.muted = true;
  sink.play().catch(() => {});
  const pan = audio.createStereoPanner(), volume = audio.createGain(), meter = audio.createAnalyser();
  audio.createMediaStreamSource(stream).connect(meter).connect(pan).connect(volume).connect(audio.destination);
  sources.set(id, { pan, volume, sink });
  meters.set(id, meter);
  move();
});
room.on(RoomEvent.Disconnected, () => el("connection").textContent = "Disconnected");
const read = async path => {
  const response = await fetch(path, { cache: "no-store" });
  if (!response.ok) throw Error();
  return response.json();
};
el("join").onclick = async () => {
  el("join").disabled = true;
  try {
    await audio.resume();
    const { address, token } = await read("join");
    await room.connect(address, token);
    el("connection").textContent = "LiveKit connected";
    el("mic").disabled = false;
  } catch { el("connection").textContent = "LiveKit failed"; el("join").disabled = false; }
};
el("mic").onclick = async () => {
  try {
    const me = room.localParticipant;
    await me.setMicrophoneEnabled(!me.isMicrophoneEnabled);
    el("mic").textContent = me.isMicrophoneEnabled ? "Mute microphone" : "Speak";
  } catch { el("connection").textContent = "Microphone denied or unavailable"; }
};
setInterval(async () => {
  try {
    const { one, players, status, results } = await read("state");
    if (one) {
      el("bot2").parentElement.hidden = true;
      el("bot1").lastChild.textContent = "Kettu · AI";
    }
    el("status").textContent = status;
    for (const id of ["1","2"]) {
      const p = players[id], meter = meters.get(id), data = new Uint8Array(128);
      meter?.getByteTimeDomainData(data);
      const loud = !!meter && data.some(v => Math.abs(v - 128) > 3);
      el("bot"+id).classList.toggle("on", loud);
      el("text"+id).textContent = [p.connection, loud ? "Speaking" : p.phase, "Said · " + p.said,
        "Heard · " + p.heard, "STT · " + p.stt, "Reply to audio · " + p.delay].join("\n");
    }
    el("results").textContent = results.join("\n");
    const mic = room.localParticipant.getTrackPublication(Track.Source.Microphone);
    if (mic?.track) el("connection").textContent = room.state + " · " + await route(mic.track) +
      (mic.isMuted ? " · muted" : room.localParticipant.isSpeaking ? " · speaking" : " · mic on");
  } catch { el("status").textContent = "Test unavailable"; room.disconnect(); }
}, 450);
