# Checking Lohko rooms

`just test-rooms` runs the fast tests, and then four players in two browsers: one signs in, reserves
places and shares the link, a fifth is told that it is full and comes in when somebody leaves, and
the owner changes the link and closes the room. The game, its host and the pages are real. Kota is
a stand-in, and nothing leaves this computer. `CHROMIUM` and `SOFTWARE_GL=1` are as in `test-app`.

## Places

Who may reserve places is `owners` in the configuration: keys of Kota accounts, or `"any"`.
**Without it nobody can**, though the pages are there. Whoever has a link needs no account.

| | Setting | Without it |
| --- | --- | --- |
| Places of all rooms together | `places` | rooms × `maxPeople` |
| Rooms of one account | `roomsEach` | 1 |
| An unused room closes after | `unclaimedMs` | 15 minutes |
| A room that all have left closes after | `idleMs` | 5 minutes |

A room holds its places until its host has ended. Someone who loses the connection keeps their place
for 10 seconds. Who waits comes in when a place is free: the first to ask gets it, there is no line.
A new link stops the old one. Those who play stay, but need the new link if they lose the connection.

## Pilot limits

Run one gateway process serving trusted, read-only shared game folders. The
top-level JSON option `maxPeople` sets the limit for each room. For example,
`"profile": "small", "maxPeople": 3` caps a game declaring `people = [1, 64]`
at three players. The gateway rejects a game whose minimum exceeds the cap.
It always passes `--max-people N` to the host. A host without flag support
fails startup. Use a matching binary from this branch.

| Profile | maxPeople | Rooms | Sockets per room |
| --- | --- | --- | --- |
| small (default) | 1–4, default 4 | 3 | up to 4 |
| world64 | 1–64, default 64 | 1 | up to 8 |

Room and socket limits include pending admissions. Stopped hosts count until
exit. Socket count is also capped at maxPeople. The host enforces the lower
of maxPeople and the game maximum, with up to eight people per connection.
Disconnected seats count until they expire or their owners return.

The small profile forwards up to 250,000 game bytes and 1,024 binary messages
per rolling second in each direction across all rooms, including joins.
The maximum message and each socket's send buffer limit are 250,000 bytes.

The world64 profile accepts frames up to 300,000 bytes. Uploads share
500,000 bytes and 1,024 messages per rolling second. Downloads share
1,500,000 bytes per second (12 Mbit/s) with one frame of burst credit.
Each link can queue up to 4 MiB and 1,024 messages and buffer 600,000
outgoing socket bytes. Set `LOHKO_ROOM_TEST_BURST=1` for the synthetic
eight-client join test.

Overflow closes the affected link. These limits cover forwarded game payloads.
HTTP, static files, TLS, transport overhead and rejected traffic need separate
network controls.

## Real game over local WSS

Use matching builds of `target/release/lohko-app`, `web/pkg/lohko_app.js` and
`web/pkg/lohko_app_bg.wasm`. Set `LOHKO_ROOM_TEST_ROOT` to that checkout. Set `LOHKO_HOST` to override the host executable. The command
below requires Bun, OpenSSL and the Plaza fixture in the current checkout.
It creates a temporary test key, trusts its certificate for one Bun process,
and removes both on exit.

```sh
(
  set -eu
  scratch=$(mktemp -d)
  trap 'rm "$scratch/key.pem" "$scratch/cert.pem" && rmdir "$scratch"' EXIT
  openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes \
    -days 1 -subj '/CN=127.0.0.1' -addext 'subjectAltName=IP:127.0.0.1' \
    -keyout "$scratch/key.pem" -out "$scratch/cert.pem"
  LOHKO_ROOM_TEST_ROOT="${LOHKO_ROOM_TEST_ROOT:-$PWD}" \
    LOHKO_ROOM_TEST_KEY="$scratch/key.pem" NODE_EXTRA_CA_CERTS="$scratch/cert.pem" \
    bun test web/rooms.test.ts
)
```

Look for a pass on the real Plaza test. It starts three hosts, receives a
world on four WASM guests per room, and checks that a fourth room and
a fifth guest in each room are refused.
The owner identity is simulated. This check uses no public listener, real
accounts or remote networks.

## Two homes

Use the sample configuration and TLS proxy settings at the top of
`web/rooms.ts`. Check that the configured Kota identity service accepts the
exact callback.
Use a trusted host machine. Its loopback host socket carries game traffic
without the public gateway's Kota login check. Treat invitation links as
private and keep them out of logs.

1. From home A, open the start page `/`, reserve places with a Kota account and copy the link.
2. From home B, use a signed-out browser and the invite alone. Confirm a WSS
   upgrade and movement visible both ways. Reconnect promptly and check
   the same player returns.
3. Check that home B cannot see admin data or stop the game, including
   after signing in with a different account. Confirm the owner can see
   the roster. A host without the roster hook reports `rosterAvailable: false`.
4. Stop the room at home A and check both sockets close and the link no
   longer joins. Repeat with a login-required game and confirm home B needs
   a Kota account to join.

Record the tested builds and results, including any unavailable controls.
