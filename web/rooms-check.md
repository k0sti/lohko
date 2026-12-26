# Checking Lohko rooms

The fast tests run with `bun test web/rooms.test.ts` from the repository root.
They simulate account lookups and host readiness. The binary socket relay runs on loopback.

## Real game over local WSS

Use matching builds of `target/release/lohko-app`, `web/pkg/lohko_app.js` and
`web/pkg/lohko_app_bg.wasm`. Set `LOHKO_ROOM_TEST_ROOT` to that checkout. The command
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

Look for a pass on the real Plaza test. It starts the existing host through
the room manager, joins with a WASM guest and checks that a world arrives.
The owner identity is simulated. This check uses no public listener, real
accounts or remote networks.

## Two homes

Use the sample configuration and TLS proxy settings at the top of
`web/rooms.ts`. Check that the configured Kota identity service accepts the
exact callback, and that the browser client has the room controls enabled.
Use a trusted host machine. Its loopback host socket carries game traffic
without the public gateway's Kota login check. Treat invitation links as
private and keep them out of logs.

1. From home A, start a game with a Kota account and copy its invite.
2. From home B, use a signed-out browser and the invite alone. Confirm a WSS
   upgrade and movement visible both ways. Reconnect promptly and check
   the same player returns. Try the native player as well when available.
3. Check that home B cannot see admin data or stop the game, including
   after signing in with a different account. Confirm the owner can see
   the roster. A host without the roster hook reports `rosterAvailable: false`.
4. Stop the room at home A and check both sockets close and the link no
   longer joins. Repeat with a login-required game and confirm home B needs
   a Kota account to join.

Record the tested builds and results, including any unavailable controls.
