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
*Send everyone out* also closes all connections, against somebody who shouldn't have the link.

## The world for everyone

With `world` in the configuration one world is always open, and `/` leads to the page of its game.
Nobody needs an account or a link. The app hears who has none as `visitor`, and may let them do less.
Only those with an account have the chat there. `/world` tells how many are in it, `/all` has the
other games. Its places are not among those of the rooms, and one address has at most 8 connections.

It is saved now and then, and when the server is told to stop: give it 10 seconds, and don't stop its
host yourself (`KillMode=mixed` in systemd). It goes on from there under the same address, and those
who were in it come back by themselves. A save that can't be read is put aside with another name, and
a new world begins.

## In the menu of a game

A game with a page of its own is at `/ID/`. The page is a folder `web/games/ID` with an `index.html`
and the engine, or `page` of the game in the configuration. The start page then only links to it. A
script asks with `machine.server person, what, number`, and the answer comes to `on_machine` with
`about` *server*:

| what | What it does |
| --- | --- |
| `look` | Only tells how things are |
| `login`, `logout` | Signs in with Kota in a small window, and out |
| `create` | Makes a room with `number` places and goes there. It begins a new world |
| `go` | Goes to the room one has |
| `link` | Makes a new link |
| `out` | Makes a new link and sends everyone else out |
| `close` | Closes the room |

All but `look` need a press just before. The answer has what the person is called, the free places and
one's own room with its link and players, and never the account. `machine.can` has *server* where this
works: for an app with `shared`, on a page from the server with rooms.

## Games outside of a browser

`lohko-player FOLDER --host https://play.example.org` opens a game of one's own through that server, and
so does `lohko-app FOLDER --host https://play.example.org`, without a window. A game with
`server = "https://play.example.org"` in its `app.toml` does it when a script says *machine.host*, as
the menu of `lohko-menu` does. The server need not have the game.

- A page opens in the browser. There its owner signs in with Kota, sees that the code is the one that the
  game shows, and opens it. Who may do that is in `owners`, as for other rooms.
- Friends come by the link, in a browser and without an account, or with `lohko-player --join LINK`.
- The world stays on the computer of its owner. The game holds a connection to `/pair` and brings one
  more to each guest at `/pair/NAME`, so nobody has to reach that computer, and guests never learn its
  address. All bytes go through the server, with the limits that other rooms have.
- The room ends with the game, or when its owner closes it on the page. A game that loses its
  connection has 30 seconds to come back.
- The scripts of such a game run in the browsers of guests on the page of this server. They get
  nothing of the account there: *machine.server* does nothing in its rooms.

A page with an app opens the start page with `<meta name="lohko-rooms" content="https://play.example.org">`.
A proxy has to let `/pair` and all below it through as sockets.
A game that requires signing in works only in a browser.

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

Each guest can send 62,500 bytes and 1,024 messages a second, and one message of 300,000 bytes at
once. More closes the connection of that guest, and of nobody else. What the games send is paced:
750,000 bytes a second for all rooms together with small, and 1,500,000 (12 Mbit/s) with world64.
All guests that something waits for have the same share of that. A message
has at most 300,000 bytes. For each guest up to 4 MiB and 1,024 messages wait, and after that the
connection is closed. Set `LOHKO_ROOM_TEST_BURST=1` for the test in which eight come at once.

A connection that doesn't say who it is within 10 seconds is closed by the host.

These limits cover forwarded game payloads.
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
