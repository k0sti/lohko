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
      "kajoBinary":"/srv/lohko/target/release/lohko-mcp",
      "players":["/etc/lohko/kajo.session"]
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

## Maailma on New Year's Eve

Stage the release at /srv/lohko with updated chat.js, Bun dependencies,
Chromium on the system PATH, and a compatible target/release/lohko-mcp.
Use the host's signed-in Kajo account in /etc/lohko/kajo.session in
lohko-mcp format, readable by lohko-rooms. The hostname must match the
origin in /etc/lohko/rooms.json. Both Soniox APIs read the file named by
hear.keyFile there. The rooms server must offer LiveKit.

    sudo bash /srv/lohko/web/kajo.sh start
    sudo bash /srv/lohko/web/kajo.sh stop

Stopping the transient unit leaves the rooms service alone. It also stops
on disconnect or after twelve hours. Its SQLite ledger in /var/lib/lohko-kajo
persists across midnight and restarts. Only accounting and a speaker lease
are stored. The allowance is 50 estimated cents for the evening, one per STT
or TTS request, including failures. Provider billing may differ.

Check Kajo (AI) near the square. It asks the player to walk to within four
metres of [0, 0]. Join the call, type `Kajo on` and confirm Soniox processing.
Ask “What is your name?” or “Kuka sinä olet?” Type `Kajo off` to revoke.
Kajo subscribes only after opt-in. The game's own speech-to-chat setting
is separate. Everyone can see the reply in chat and callers may hear it.
Use the AI voices switch to mute it locally.

### After the party

A real Kodama needs an authenticated agent connection, a way to send the
consenting player's final transcript and language to that agent, and a
bounded reply with a deadline. Cancel in-flight replies on opt-out, keep
the short rules as fallback and enforce the existing budget and length
limits. Agree on transient context and agent-side retention before enabling it.
