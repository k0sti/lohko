#!/bin/sh
# From the repository root, sh web/rooms-64.sh [palikka|joulumaa-together]
# LOHKO_MOVE_SECONDS=12 drives 64 sticks at 10 Hz after admission and reports
# aggregate received payload bytes and per-client frame counts for each interval.
# Set LOHKO_ROOM_TEST_ROOT to a prepared checkout with web/pkg. LOHKO_HOST
# can point to a separate lohko-app built with --max-people support.
set -eu
export LOHKO_ROOM_TEST_ROOT="${LOHKO_ROOM_TEST_ROOT:-$PWD}"
export LOHKO_HOST="${LOHKO_HOST:-$LOHKO_ROOM_TEST_ROOT/target/release/lohko-app}"
export LOHKO_GAMES="${LOHKO_GAMES:-$HOME/kota/groups/joulujamit/Games}"
test -x "$LOHKO_HOST" || { echo "Missing executable: $LOHKO_HOST" >&2; exit 1; }
scratch=$(mktemp -d)
trap 'rm -f "$scratch/key.pem" "$scratch/cert.pem"; rmdir "$scratch"' EXIT
export LOHKO_ROOM_TEST_KEY="$scratch/key.pem" NODE_EXTRA_CA_CERTS="$scratch/cert.pem"
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes \
  -days 1 -subj '/CN=127.0.0.1' -addext 'subjectAltName=IP:127.0.0.1' \
  -keyout "$LOHKO_ROOM_TEST_KEY" -out "$NODE_EXTRA_CA_CERTS"
if [ "$#" -eq 0 ]; then set -- palikka joulumaa-together; fi
status=0
for game do bun web/rooms-64.ts "$game" || status=1; done
exit "$status"
