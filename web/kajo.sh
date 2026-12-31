#!/usr/bin/env bash
# Run independently of the rooms service so a failure affects only Kajo.
set -eu
case "${1:-}" in
  start)
    exec systemd-run --unit=lohko-kajo --collect --service-type=exec \
      --uid=lohko-rooms --working-directory=/srv/lohko \
      --property=StateDirectory=lohko-kajo --property=UMask=0077 \
      --property=RuntimeMaxSec=12h --property=TimeoutStopSec=6s \
      --property=Nice=15 --property=MemoryMax=1G --property=OOMPolicy=kill \
      --setenv=PATH=/run/current-system/sw/bin \
      /run/current-system/sw/bin/bun web/world-voice.ts /etc/lohko/rooms.json ;;
  stop) exec systemctl stop lohko-kajo.service ;;
  *) echo "Use start or stop" >&2; exit 2 ;;
esac
