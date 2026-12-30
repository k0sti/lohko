# Private voice test and Maailma pilot

From the repository root, install once with `(cd web && bun install --frozen-lockfile)`.
Use Bun, Chromium and the versions in web/bun.lock. The test needs no Rust build.
Keep the printed loopback URL private. Open it on the machine running the command,
click Listen, then Speak. Use headphones. Stop with Ctrl-C or wait 30 minutes.

## One player on a private square

    nice -n 15 bun web/rehearsal.ts /etc/lohko/voices.json --one

This starts a private LiveKit room with a schematic square, separate from the
game. Kajo answers a greeting, a name or audibility question, a New Year wish
or a question about how things are. Other questions get a request to rephrase.
These answers follow local rules. Audio goes to Soniox.
The page displays transcripts to anyone with the link until the test ends.

For two players omit --one. For a fixed 10 Finnish and 10 English sentence
round trip, use --measure instead. B repeats the transcript so both legs can
be compared. The score ignores punctuation, spaces and case. Judge meaning
from the three columns. Only these synthetic prompts and results go to stdout.
The test reserves one cent per service request, at most 50 requests (80 for
measurement). These are estimates. Set provider spending limits separately.

Use a private host JSON file with these fields. Replace example host, paths
and voice names with the host's approved values. Use two different Soniox
voice IDs. Keep credential files outside the repository and readable only
by the service user. The live player gets its LiveKit grant from the game
and does not need the livekit object.

    {
      "livekit": {"address":"wss://live.example.org","keyFile":"/etc/lohko/livekit-key","secretFile":"/etc/lohko/livekit-secret"},
      "hear": {"keyFile":"/etc/lohko/soniox"},
      "speak": {"keyFile":"/etc/lohko/soniox","voices":["VOICE_A","VOICE_B"],"ledger":"/var/lib/lohko/voice-budget.sqlite","dailyCents":50},
      "host":"game.example.org",
      "binary":"/opt/lohko-13/target/release/lohko-mcp",
      "players":["/etc/lohko/kajo.session","/etc/lohko/havu.session"]
    }

## Short Soniox check for Studio Lohko

Run from the checkout as the rooms service user with access to its host files.

    nice -n 15 bun web/rehearsal.ts /etc/lohko/rooms.json --measure

This sends only the 20 synthetic prompts and their echoes into a fresh private
LiveKit room. There is no join link. The existing hear.keyFile is used for
both APIs when speak is absent. In that case the measurement uses Adrian for
both legs. Without livekit in the config, livekit-server must be on PATH.
The default TTS endpoint is https://tts-rt.eu.soniox.com/tts. The host can
set SONIOX_TTS_URL for the US endpoint. Report both scores, examples of lost
meaning and delays on the card. Delay is estimated from speech detection,
including recognition, generation and delivery back through LiveKit.

## Loopback tests

Put livekit-server and Chromium on PATH. The local fixture validates the
Soniox requests and sends tones and scripted transcripts. No credentials
or provider calls. Run one at a time.

    bun web/rehearsal.page.ts
    bun web/world-voice.page.ts fi
    bun web/world-voice.page.ts en
    bun web/rehearsal.ts --local --measure

The player page tests use the real chat server class with a stand-in player.
They check both the chat reply and the received audio. Mock scores and
latencies cannot qualify the live service.

## Maailma, only when Studio Lohko chooses to start

Use the protocol 13 lohko-mcp built at 6b9dc5c. If a build is needed, from
that checkout, outside deployment, with no other build running, run
`nice -n 19 cargo build -j 1 --release -p lohko-mcp`. Set binary to that
executable. The player session files use lohko-mcp's two-field host and
session format. Use a separate signed-in account for each. The host must
match exactly. The rooms server must offer LiveKit to signed-in players.

    nice -n 15 bun web/world-voice.ts /etc/lohko/voices.json 1

Wait for Kajo connected. Check the figure at spawn before inviting anyone.
The player stands at spawn and does not navigate. Join the call, type
`Kajo on` into chat to opt into Soniox transcription, then ask “What is
your name?” or “Kuka sinä olet?” Type `Kajo off` to stop or leave the room.
Anyone in the call may hear the reply. The chat has an AI voices switch.
The bot sends its reply as chat and publishes it once under its player ID.
The pilot ends after 30 minutes or on disconnect. Re-run to reconnect.

Only after testing one, start a second with
`nice -n 15 bun web/world-voice.ts /etc/lohko/voices.json 2`.
Use `Havu on` to change listener. Both processes must share the same writable
ledger. It counts estimated costs per UTC day and permits one speaker at
a time. No transcripts or audio are kept by the ledger.
