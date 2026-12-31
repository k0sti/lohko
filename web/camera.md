# Private camera pilot

Chromium renders the game from one normal seat. FFmpeg publishes only the
fullscreen picture and a private PulseAudio sink. OBS would require a
scene and LiveKit Egress would need another service and a video publisher.

## Offline privacy checks

Run `bun test web/camera-lab/*.test.* web/chat.test.ts web/rooms.test.ts`
with the web dependencies installed. The room tests use temporary loopback fixtures.
For a test with no network or desktop capture, run
`bun web/camera-lab/blackout.ts`. It clicks the People control in a disposable
browser and checks every pixel of four decoded H.264 frames. The synthetic
green picture should turn black on refusal, return after explicit reversal
and go black again on connection loss. This does not test a viewer or a hardware encoder.

Run `bun web/ai-mix.page.ts` for nearby guide speech, activity and mute with
synthetic tracks. Run `bun web/camera-lab/audio.ts` with Chromium, PulseAudio,
FFmpeg and timeout. It sends distinct tones from two disposable browsers to
separate private null sinks. Both tones must survive AAC on their own sink
and stay at least 40 dB down on the other. The chat tests separately check
that the camera cannot join calls or receive the ordinary chat feed.
Run `bun web/camera-lab/bubbles.ts` with the web build and the local Plaza host.
Set `SHOTS` to a folder for pictures of the camera and both sizes of the game page.

## Studio test only

Use Bun, Chromium, PulseAudio, Xvfb, xauth, util-linux, Python, FFmpeg
with X11 and PulseAudio, and Owncast 0.3.0 on PATH. From the repository root

    CARGO_BUILD_JOBS=1 nice -n19 just build-app quick
    nice -n19 cargo build -j1 --profile quick -p lohko-app
    nice -n19 bash web/camera-test.sh

The network namespace contains only loopback. The fixture uses disposable
Kota identities, a new Plaza, SwiftShader, x264 and Owncast passthrough.
The timing starts when publishing begins. The load samples sum process
CPU percentages and RSS including shared memory and the local server.
Use a sandbox with an isolated process list. Do not extrapolate to NVENC.

## After review and approval

The separate Nix patch adds an opt-in module. Use direct DNS to Caddy.
Keep the tunnel off. Provide /run/maailma-stream/viewers.caddy readable
by Caddy with a username and bcrypt hash generated off-repository.
Use a separate private admin password and stream credential. Before any
broadcast, configure Owncast over loopback with one rendition, both
video and audio passthrough, chat and federation off. Verify anonymous
requests to the page and HLS return 401 and the HTTP backend is local only.
Set maailmaStream.enable only with the host operator's approval.

Set cameraAccount in the rooms configuration to the dedicated Kota
account ID, separate from the overseer. The standing world must have a private
writable save path. Keep the SQLite file `<world.save>.camera.sqlite` with
the world across releases and restarts. It keeps filming refusals and a
separate list of accounts that opted in to video bubbles. Never replace
it with an older save. If storage fails, the
picture stays blocked. Resolve storage faults and reconfirm preferences
before any restart. Deploy rooms and app.js together. Use a private, persistent
Chromium profile with the same OS user for both commands. On a desktop
sign in through Kota once, then close the browser. Renew after expiry.

    bun web/camera.ts "$ORIGIN" "$PROFILE" login

On Studio use an FFmpeg build with h264_nvenc and the NVIDIA driver.
Provide a mode 0600 FFmpeg preset file containing just the rtmp_playpath
assignment. The endpoint ends in /live over wt0 and contains no credential.

    bash web/camera.sh "$ORIGIN" "$PROFILE" "$ENDPOINT" "$PRESET" /etc/lohko/camera.json

Start from camera.example.json and use its origin. Each optional location
has id, lowercase name and p (an array of x, y, z coordinates in metres).
Only use coordinates checked in the actual game. Do not invent a harbour.

## Moves and places

The moves take turns by what is seen: around a place, slowly up or down, a group picture, and
behind, beside or before whoever walks, runs or drives. The next picture comes through black if it is far away. Whoever stays hidden, such as deep in a forest, is left alone for a while.
A place in the settings can also have `above` (metres over the ground there, instead of a height), `radius`,
`angle` (where its front is, in radians), `shots` (only these moves), `duration`, and `from` and `until`
(seconds since 1970). With `fireworks: true` the camera looks low over it into the sky, away from `angle`.
`"countdown": {"to": SECONDS, "text": "Happy New Year!"}` writes the time that is left on the picture.

## Camera controls

The rooms process reads the settings and opens the database at startup.
Update rooms.ts, chat.ts, camera-privacy.ts and camera-wishes.js together.
The camera launcher (camera.ts) and browser must agree on what goes fullscreen.
Reload the pages with matching Wasm, app.js, chat.js, tabs.js, bubbles.js,
camera-live.js, camera-pilot.js and camera-director.js. Install together before guests arrive. If that window
has closed, leave the camera off. Never restart the world for this.

## Words in the video

In **Video settings**, **Show my words in the video** starts off. It applies to
nearby text and final microphone transcripts, even when `filmsAll` is on.
Turning it off removes the current bubble on all cameras. A tick to send
messages at any distance keeps that conversation out of the video. The
overseer currently answers only by these ticks.

List each signed-in Kodama's Kota key in the `world.kodamas` array in the
rooms configuration. Only native sessions for these accounts and native
guides with a valid chat key get automatic bubbles. They still need a
verified game seat and a visible picture. A Kodama can repeat something
it heard in its own words. Tell it to avoid names and quotations.

With video words enabled, a signed-in person can also direct the camera.
Try "Camera, follow Jussi", "Kamera, näytä satama", "closer", "higher",
"stay", "find something fun". The camera receives parsed wishes and live
bubbles. It never joins a call. Wishes last a minute.
In **People**, press **Don't film me**. You can also type or say "Don't film me"
or "Älä kuvaa minua". Speech takes effect after final transcription. Use the
button for immediate control. A single refusal blacks out the picture for
everyone until the same account reverses it. Press **Allow filming again**
or type "You can film me" or "Saat kuvata minua". Speech cannot lift a refusal.
Other people's refusals remain in force. The private button sends no chat message
to other players. Already buffered video cannot be recalled.

Guests without a verified account automatically block the picture, including
guides using only a chat key. Their local voices and activity labels still
work for nearby players. The picture also goes black for
a game connection without matching chat and controls. Reload old browser
pages. Native participants need a signed-in chat paired to their game
connection and can use the typed commands. The camera needs a control
heartbeat every second. Losing the connection blanks the canvas, and a
three-second gap expires the feed. Keep guest voices and chat history out of the stream. Verify game audio isolation and the blackout at the viewer before filming.

Run under a dedicated Studio user and process group. For example, on a
host with the prerequisites on PATH and all settings prepared

    systemd-run --user --unit=lohko-camera --collect --working-directory="$PWD" --setenv=PATH="$PATH" bash web/camera.sh "$ORIGIN" "$PROFILE" "$ENDPOINT" "$PRESET" /etc/lohko/camera.json
    systemctl --user stop lohko-camera

The service owns only the camera browser, X server, audio sink and FFmpeg.
Never capture an existing desktop or its audio monitor.

## Filming everyone

With `filmsAll: true` in the rooms configuration there is no "Don't film me". The button is
gone, refusals block nothing, and who writes one is told that it isn't possible. Tell people
that they can be seen in the stream. Earlier refusals are kept, and count again without it.

## Optional director

Leave director.enabled false for local scoring only. To enable it, use a
dedicated tool-free, non-logging chat completions model on Studio loopback.
Set name, port, dailyCents (up to 200) and maximumCentsPerCall to a
conservative upper bound. The private profile holds a SQLite counter for
each UTC day. Use one profile. Failed calls count too. The model receives
only group indicators and activity flags for up to five candidates.
It can select an index, shot type and duration. No free text reaches
the world. Fixed commands and replies continue without it.

The simulation has more event types than the game adapter. The live
adapter infers motion from player positions and uses speaking hints
and configured places. It cannot yet identify an animal, building,
firework or sunset directly. The camera has a visitor figure with a
marked roster name. It has no custom Usva model.
