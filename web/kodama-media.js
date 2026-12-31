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
export function consent({ id, from, enabled }) {
  const { room, allowed } = players.get(id);
  if (enabled) allowed.add(from);
  else allowed.delete(from);
  const remote = room.remoteParticipants.get(String(from));
  for (const pub of remote?.audioTrackPublications.values() ?? []) pub.setSubscribed(enabled);
}

export async function join({ id, address, token, listen }) {
  const room = new Room();
  const audio = new AudioContext({ sampleRate: 48000 });
  const out = audio.createMediaStreamDestination();
  const allowed = new Set(), selective = listen === "consent";
  players.set(id, { audio, out, room, allowed });
  if (selective) room.on(RoomEvent.TrackPublished, (pub, who) => {
    if (allowed.has(Number(who.identity))) pub.setSubscribed(true);
  });
  await audio.resume();
  if (listen) room.on(RoomEvent.TrackSubscribed, (track, _, who) => {
    const from = Number(who.identity);
    if (selective && !allowed.has(from)) return;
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
      if (selective && !allowed.has(from)) return;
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
  await room.connect(address, token, { autoSubscribe: !!listen && !selective });
  const pub = await room.localParticipant.publishTrack(out.stream.getAudioTracks()[0], {
    source: Track.Source.Microphone, dtx: false,
  });
  if (listen) setInterval(async () => window.report(id, room.state, await route(pub.track)), 2000);
}

export async function play({ id, data }) {
  const { audio, out, room } = players.get(id);
  if (room.state !== "connected") throw Error("offline");
  const samples = new Int16Array(Uint8Array.from(atob(data), c => c.charCodeAt(0)).buffer);
  const buffer = audio.createBuffer(1, samples.length, 48000);
  buffer.copyToChannel(Float32Array.from(samples, n => n / 32768), 0);
  const src = audio.createBufferSource();
  src.buffer = buffer;
  src.connect(out);
  await audio.resume();
  await new Promise(resolve => { src.onended = resolve; src.start(); });
}
