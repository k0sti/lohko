#!/usr/bin/env bash
# Only Chromium and ffmpeg see this private X server and PulseAudio instance.
set -euo pipefail
umask 077
runtime=$(mktemp -d)
export XDG_RUNTIME_DIR="$runtime" XAUTHORITY="$runtime/auth" DISPLAY=:78
export PULSE_SERVER="unix:$runtime/native" PULSE_SINK=game
touch "$XAUTHORITY"
xauth add "$DISPLAY" . "$(mcookie)"
Xvfb "$DISPLAY" -screen 0 1920x1250x24 -nolisten tcp -auth "$XAUTHORITY" &
x=$!
trap 'kill "$x" ${audio:-} 2>/dev/null || true; rm -rf "$runtime"' EXIT
pulseaudio --exit-idle-time=-1 -n -L "module-native-protocol-unix socket=$runtime/native" -L 'module-null-sink sink_name=game' &
audio=$!
sleep 1
kill -0 "$x" "$audio"
bun web/camera.ts "$@"
