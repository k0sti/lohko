# Happy Planet invitation viewer

Run the synthetic tests with `python3 -B -m unittest discover -s invites`.
For a local instance, run from a private, persistent state directory with
`python3 -B /path/to/invites/viewer.py /path/to/settings.json`. Example settings:

```json
{
  "port": 8056,
  "roomsPort": 8055,
  "owners": ["example-owner"],
  "party": "/var/lib/example-sync/Party",
  "log": "/var/log/caddy/example.json"
}
```

Proxy only exact `/party` on happyplanet.lohko.app to this loopback service.
Leave `/party/NAME` with the invitation handler. Sign in at the game first.
Each request forwards the browser cookie to the local rooms server's
`GET /auth/me` and checks the resulting Kota account against the same
explicit owner list used to configure rooms. Supply both lists from a
single host setting. Keep cookies redacted in proxy logs.

Use a dedicated user with read access to the active Caddy JSON log and
a writable two-way Kota sync of the Lohko Party directory. Verify sync
both ways before enabling. The viewer replaces Links.md atomically, so
mount the directory, not an individual file. It expects one table:

```
| Name | For |
|---|---|
| fb | Facebook |
```

Concurrent viewer edits are serialized. Refresh after an edit conflict.
External sync can still race a save, so check Kota's version history if
two people edit simultaneously. Hiding uses local hidden.json only.

## Interpreting the numbers

Open or refresh to scan the active log. Days fall out on log rotation.
A successful /party/NAME or /live?from=NAME request counts as a click.
A redirect followed within five seconds by the matching live page counts
once. Known preview agents are filtered. A fresh random salt each scan
groups address and browser by Helsinki day in memory only. Counts for
each stage are unique per day, link and browser estimate.

After the most recent click in log order, /maailma/ or /play indicates
opening, /auth/callback indicates signing in, and an upgraded room
socket indicates arrival. The invitation page itself asks for /auth/me
and /world, so those are not counted. These are estimates. Caddy may
write the socket event only on disconnect. Shared devices, concurrent
tabs and crossing midnight can affect attribution. Compare these rules
to the host's link-stats.py before rollout.
