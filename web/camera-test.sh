#!/usr/bin/env bash
set -euo pipefail
if [[ ${1:-} != isolated ]]; then exec unshare -Urn bash "$0" isolated; fi
[[ $(ip -o link | cut -d: -f2) == " lo" ]] || exit 1
owncast=$(command -v owncast)
ip link set lo up
export HOME=$(mktemp -d)
export XDG_RUNTIME_DIR=$HOME
export FONTCONFIG_FILE=$HOME/fonts.conf
echo '<fontconfig><dir>/run/current-system/sw/share/X11/fonts</dir><cachedir>'"$HOME"'</cachedir></fontconfig>' > "$FONTCONFIG_FILE"
export DISPLAY=:79
export XAUTHORITY=$HOME/auth
touch "$XAUTHORITY"
xauth add :79 . "$(mcookie)"
Xvfb :79 -screen 0 1920x1250x24 -nolisten tcp -auth "$XAUTHORITY" >/dev/null 2>&1 &
x=$!
trap 'kill "$x" ${oc:-} 2>/dev/null || true; pulseaudio -k || true; rm -rf "$HOME"' EXIT
pulseaudio --daemonize --exit-idle-time=-1 -n -L module-native-protocol-unix -L 'module-null-sink sink_name=game'
cd "$HOME"
printf %s rtmp_playpath=synthetic-stream > publish
"$owncast" -webserverip 127.0.0.1 -adminpassword synthetic-admin -streamkey synthetic-stream >/dev/null 2>&1 &
oc=$!
sleep 3
curl -fsS -u admin:synthetic-admin -H 'Content-Type: application/json' -d '{"value":[{"videoPassthrough":true,"audioPassthrough":true}]}' http://127.0.0.1:8080/api/admin/config/video/streamoutputvariants | python -c 'import json,sys; assert json.load(sys.stdin)["success"]'
echo passthrough
cd - >/dev/null
(while sleep 3; do ps -eo comm=,pcpu=,rss= | awk '/chrom|ffmpeg|owncast|Xvfb|bun|lohko-app/ {cpu+=$2; rss+=$3} END{print "sample CPU%",cpu,"RSS MiB",rss/1024}'; done) &
monitor=$!
trap 'kill "$monitor" "$x" "$oc" 2>/dev/null || true; pulseaudio -k || true; rm -rf "$HOME"' EXIT
timeout 95 bun web/camera.page.ts
