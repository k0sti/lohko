// The room where people hear each other. Its library is large, so app.js loads this only when the
// person has allowed `voice`.
import { Room, RoomEvent, Track } from "livekit-client";

/** Goes in, and gives what goes out again. `came` gets the number of a person and their track. */
export async function enter({ address, token, microphone, came, gone, over }) {
  const room = new Room();
  room.on(RoomEvent.TrackSubscribed, (track, _, person) => {
    if (track.kind === Track.Kind.Audio) came(Number(person.identity), track.mediaStreamTrack);
  });
  room.on(RoomEvent.TrackUnsubscribed, (track, _, person) => gone(Number(person.identity)));
  room.on(RoomEvent.Disconnected, () => over());
  try {
    await room.connect(address, token);
    if (microphone) await room.localParticipant.publishTrack(microphone, { name: "voice", source: Track.Source.Microphone });
  } catch (error) {
    await room.disconnect();
    throw error;
  }
  return () => room.disconnect();
}
