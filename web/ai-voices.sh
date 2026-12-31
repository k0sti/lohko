#!/usr/bin/env bash
# Run independently of the rooms service so a failure affects only AI speech.
set -eu
case "${1:-}" in
  start)
    exec systemd-run --unit=lohko-voices --collect --service-type=exec \
      --uid=lohko-rooms --working-directory=/srv/lohko \
      --property=RuntimeDirectory=lohko-voices --property=RuntimeDirectoryMode=0700 \
      --property=StateDirectory=lohko-voices --property=UMask=0077 \
      --property=RuntimeMaxSec=12h --property=TimeoutStopSec=6s \
      --property=Nice=15 --property=MemoryMax=1G --property=OOMPolicy=kill \
      --setenv=PATH=/run/current-system/sw/bin \
      /run/current-system/sw/bin/bun web/ai-speaker.ts ;;
  stop) exec systemctl stop lohko-voices.service ;;
  *) echo "Use start or stop" >&2; exit 2 ;;
esac
