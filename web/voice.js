// The room where people hear each other. Its library is large, so app.js loads this only when the
// person has allowed `voice`.
import { Room, RoomEvent, Track } from "livekit-client";

/** Goes in, and gives what goes out again, and what sends a microphone or no longer does. `came`
 * gets the number of a person and their track. `relayed` goes only through the relay of the server,
 * which is how one finds out whether it works. */
export async function enter({ address, token, relayed, came, gone, over }) {
  const room = new Room();
  room.on(RoomEvent.TrackSubscribed, (track, _, person) => {
    if (track.kind === Track.Kind.Audio) came(Number(person.identity), track.mediaStreamTrack);
  });
  room.on(RoomEvent.TrackUnsubscribed, (track, _, person) => gone(Number(person.identity)));
  room.on(RoomEvent.Disconnected, () => over());
  try {
    await room.connect(address, token, relayed ? { rtcConfig: { iceTransportPolicy: "relay" } } : {});
  } catch (error) {
    await room.disconnect();
    throw error;
  }
  const own = room.localParticipant;
  return {
    leave: () => room.disconnect(),
    speak: (track) => own.publishTrack(track, { name: "voice", source: Track.Source.Microphone }),
    hush: (track) => own.unpublishTrack(track),
  };
}
