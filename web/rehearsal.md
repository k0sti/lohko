# Kuusi and Koivu in Maailma

Studio Lohko starts the real Kodamas normally through lohko-mcp, each with
its own signed-in account. Their chat is the source of speech. A person's
microphone still goes through LiveKit and the existing optional Soniox
speech-to-chat path. The agents see the text in chat. The publisher has
no microphone input, recognition, agent session or reply generator.

## Install once

Deploy the rooms changes and chat.js and bubbles.js together. Use the same
LiveKit library as for ordinary calls. Stage the checkout at /srv/lohko,
with `(cd web && bun install --frozen-lockfile)`, Bun and Chromium on
the system PATH, and a lohko-rooms service user. The publisher reads the
Soniox file named by `hear.keyFile` in `/etc/lohko/rooms.json`. Both
`livekit` and `hear` must be configured there. The rooms service alone
signs the LiveKit grants. If the rooms service isolates the filesystem,
allow it to connect to /run/lohko-voices/lines.sock.

Create /etc/lohko/ai-voices.json readable by lohko-rooms. Replace the two
placeholders with the **account IDs** returned by RoomAuth.account and
the voice IDs with two distinct supported Soniox voices. Never put sessions
or API credentials in this file.

    {
      "enabled": true,
      "eveningCents": 300,
      "accounts": {
        "KUUSI_ACCOUNT_ID": "VOICE_A",
        "KOIVU_ACCOUNT_ID": "VOICE_B"
      }
    }

They speak a normal voice of Soniox, which `whisper.js` turns into a whisper while it is heard, 21 ms late.
`"whisper": 70` beside `eveningCents` is how much, from 0, the voice as it is, to 100, no tone at all. That is
also the default. `"style": "[softly]"` says how to speak in the
[words of Soniox](https://soniox.com/text-to-speech/features/emotion-and-tone). Both are read before each
part, so no restart is needed. A sound is heard while the rest of it is still made. The log of the unit tells
how long each line waited and when its first sound came.

    sudo bash /srv/lohko/web/ai-voices.sh start
    sudo bash /srv/lohko/web/ai-voices.sh stop

Stopping this unit immediately ends AI audio without stopping the game or
people's calls. The unit also ends after 12 hours. The file is read before
each part. Set enabled to false to skip subsequent speech. An empty list
speaks nobody. The session must use native authentication and the player's
AI suffix, robot status and game player number. Browser names alone cannot
authorize speech.

The default evening allowance is $3 shared by both accounts across
midnight and restarts. The ledger in /var/lib/lohko-voices/new-year.sqlite
reserves one estimated cent per request including failures. It contains a
counter only. Soniox bills tokens, so set a provider limit for a hard invoice
ceiling. Longer chat lines are divided at word boundaries where possible
and played sequentially in chunks of at most 200 Unicode code points.
The language is inferred from Finnish and English words. Ambiguous or
mixed-language lines can be misclassified. A third consecutive AI reply
reaches people only. Human chat or completed human transcription starts a
new exchange.

Join the call to listen. AI voices off in chat silences only AI speech on
that device. Position comes from the same player coordinates as the bubble.
Check actual audibility near the square and on mobile before the party.

## Private checks

With livekit-server and Chromium on PATH, run these individually from the
checkout. Both use a loopback service and synthetic audio.

    nice -n 19 bun web/ai-speaker.page.ts
    nice -n 19 bun web/ai-mix.page.ts
    nice -n 19 bun web/rehearsal.page.ts

The first connects two made-up AI players and one visitor. It checks both
languages in speech-to-chat, both AI tracks, and separate voice IDs.
The second checks mixing and the Soniox notice. The third tests the separate rehearsal panel. To run the private panel
with Soniox use a host JSON file with livekit and hear as in rooms.json
and a speak object with keyFile and voices (two IDs).

    nice -n 15 bun web/rehearsal.ts /etc/lohko/voices.json

For a private measurement with real Soniox and no join link use

    nice -n 15 bun web/rehearsal.ts /etc/lohko/rooms.json --measure

This sends ten synthetic sentences per language and their echoes into a
new room. Without speak, it uses hear.keyFile and Adrian for both legs.
Without livekit in the config, livekit-server must be on PATH. Only this
synthetic benchmark prints transcripts. Compare meaning manually alongside
the exact matches. The test allows at most 80 service requests. The panel
allows 50 and ends in 30 minutes. Neither uses the Maailma ledger.
