# Camera movement study

Local simulation only. The six scenes use invented people and events.
The pilot runs per frame with a Y-up world in metres. Its world adapter
provides clearance, obstruction and optional terrain tests. Position and
direction are separate so a change of subject can lead the camera.

From the repository root with Bun, Chromium and FFmpeg

    (cd web/camera-lab && bun install --frozen-lockfile)
    nice -n19 bun test web/camera-lab/pilot.test.js
    nice -n19 bun web/camera-lab/render.ts /tmp/camera-pilot.mp4

Interrupt the render with Ctrl-C. It never joins a server.
The future game origin is https://happyplanet.lohko.app. Do not point
the old stream launcher at guests. It lacks the camera opt-out.
