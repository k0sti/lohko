# Studio rooms pilot

This optional system unit is for one manually started instance on Studio
(NixOS, cgroup v2). It has no boot target. Keep the gateway and all game
hosts in this one unit. Stop the unit to end all rooms.

- Use a dedicated unprivileged `lohko-rooms` user and group with no login.
  Stage a trusted, read-only release in `/srv/lohko`, including `web/pkg`,
  the native host and the game folders. Verify the Bun path in the unit.
- Use the example at the top of `web/rooms.ts` for `/etc/lohko/rooms.json`.
  Only the operator should have write access. Give the service read access.
  Use absolute paths and an approved HTTPS callback. Keep TLS keys at the
  reverse proxy. Forward WebSocket upgrades to loopback and disable proxy
  logging of cookies, authorization, query strings and all paths below `/rooms/`: they hold the
  secret part of a link. Limit requests per address to `/auth/`, `/pair` and `/rooms`, and let
  the proxy set the header that `clientHeader` names, over whatever came in it.
- `owners` in the configuration tells who may reserve places. Leave it out until then: without it
  nobody can. Start with the keys of a few accounts before `"any"`.
- Before a pilot, run `systemd-analyze verify web/rooms-service/lohko-rooms.service`.
  Check the effective cgroup limits after starting. The CPU allowance is
  half of one core total. CPU and I/O weights are relative priorities.
  The memory thresholds are 384 and 512 MiB with no swap and 128 tasks.
- The only writable scratch directory is a private 64 MiB tmpfs at `/tmp`
  charged to the same memory budget. No persistent saves. The service
  discards application stdout and stderr to keep log storage at zero.
  Systemd still records service lifecycle events under host journal policy.
- Both profiles require a host supporting `--max-people`. The gateway passes
  the optional integer `maxPeople` setting or the profile default. Choose a
  value at least as large as the game minimum. The game maximum still applies.
- The default `small` profile accepts `maxPeople` from 1 to 4, default 4.
  It allows three rooms and four sockets per room including
  pending admissions. Games send at most 750,000 bytes a second in all, and each guest
  62,500. That excludes static files, HTTP, framing and TLS. The unit does not shape
  network traffic.

## Optional single world

For the single-world pilot, set `"profile": "world64"` in the gateway
configuration. This profile accepts `maxPeople` from 1 to 64, default 64.
One room may have up to eight connections, each with up to eight people
including those using controllers. Disconnected seats count toward the
limit while reserved for reconnection.

Use `world64.conf` only for this profile, as the unit drop-in
`lohko-rooms.service.d/world64.conf`. It sets the combined CPU quota to
125% of one core. All other unit limits remain in force, including the
512 MiB memory maximum. Remove the drop-in when returning to the small
profile. Verify the effective unit before starting either profile.
