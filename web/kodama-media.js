// Runs in a private browser page controlled by the rooms process.
import { Room, RoomEvent, Track } from "livekit-client";
import { speech } from "./chat.js";

export async function route(track) {
  const stats = await track?.getRTCStatsReport();
  const transport = [...(stats?.values() ?? [])].find(s => s.selectedCandidatePairId);
  const pair = stats?.get(transport?.selectedCandidatePairId);
  if (!pair) return "ICE pending";
  return [pair.localCandidateId, pair.remoteCandidateId].some(id => stats.get(id)?.candidateType === "relay") ? "relay" : "direct";
}

const players = new Map();
let worklet;
/** The code of whisper.js, before anyone comes in. */
export function prepare(code) { worklet = URL.createObjectURL(new Blob([code], { type: "text/javascript" })); }

export async function leave(id) {
  const player = players.get(id);
  if (!player) return;
  players.delete(id);
  // What is not yet heard ends now. A sound in a closed context would never tell that it has ended.
  player.left();
  await player.room.disconnect();
  await player.audio.close();
}

export async function join({ id, address, token, listen }) {
  const room = new Room();
  const audio = new AudioContext({ sampleRate: 48000 });
  const out = audio.createMediaStreamDestination();
  let into = out;
  if (worklet) {
    await audio.audioWorklet.addModule(worklet);
    into = new AudioWorkletNode(audio, "whisper", { channelCount: 1, channelCountMode: "explicit", outputChannelCount: [1] });
    into.connect(out);
  }
  const player = { audio, out, room, into };
  player.gone = new Promise(resolve => { player.left = resolve; });
  players.set(id, player);
  await audio.resume();
  if (listen) room.on(RoomEvent.TrackSubscribed, (track, _, who) => {
    const from = Number(who.identity);
    // Each player listens to the other. Only one transcribes visitors.
    if (listen === true && from > 2 && id !== 1) return;
    const sink = track.attach();
    sink.muted = true;
    document.body.append(sink);
    void audio.resume();
    const source = audio.createMediaStreamSource(new MediaStream([track.mediaStreamTrack]));
    const cut = speech(audio.sampleRate);
    const node = audio.createScriptProcessor(2048, 1, 1);
    source.connect(node).connect(audio.destination);
    node.onaudioprocess = e => {
      for (const part of cut(e.inputBuffer.getChannelData(0))) {
        window.samples(id, from, part.end ? "" : btoa(String.fromCharCode(...part)));
      }
    };
    const cleanup = removed => {
      if (removed !== track) return;
      room.off(RoomEvent.TrackUnsubscribed, cleanup);
      node.onaudioprocess = null;
      source.disconnect();
      node.disconnect();
      track.detach(sink);
      sink.remove();
    };
    room.on(RoomEvent.TrackUnsubscribed, cleanup);
  });
  await room.connect(address, token, { autoSubscribe: !!listen });
  const pub = await room.localParticipant.publishTrack(out.stream.getAudioTracks()[0], {
    source: Track.Source.Microphone, dtx: false,
  });
  if (listen) setInterval(async () => window.report(id, room.state, await route(pub.track)), 2000);
}

/** What one was saying ends here, also what was still to come of it. */
export function hush(id) {
  const player = players.get(id);
  if (!player) return;
  player.next = undefined;
  for (const src of player.sources ?? []) src.stop();
}

/** `whisper` is from 0, the voice as it is, to 1. */
export async function play({ id, data, whisper = 0 }) {
  const { audio, into, room } = players.get(id);
  into.parameters?.get("amount").setValueAtTime(whisper, audio.currentTime);
  if (room.state !== "connected") throw Error("offline");
  const samples = new Int16Array(Uint8Array.from(atob(data), c => c.charCodeAt(0)).buffer);
  const buffer = audio.createBuffer(1, samples.length, 48000);
  buffer.copyToChannel(Float32Array.from(samples, n => n / 32768), 0);
  const src = audio.createBufferSource();
  src.buffer = buffer;
  src.connect(into);
  // Pieces of one sound follow each other without a gap. The first has a little time in hand.
  const player = players.get(id), sources = player.sources ??= new Set();
  const ended = new Promise(resolve => { src.onended = () => { sources.delete(src); resolve(); }; });
  sources.add(src);
  const at = Math.max(player.next ?? 0, audio.currentTime + 0.12);
  player.next = at + buffer.duration;
  src.start(at);
  void audio.resume();
  await Promise.race([ended, player.gone]);
}
