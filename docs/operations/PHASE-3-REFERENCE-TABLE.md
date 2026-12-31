# Phase 3 Reference Table Operations

Phase 3 turns the validated shared-session MVP into a repeatable four-seat
reference table. The goal is not the final polished cabinet UI yet; it is a
stable, restartable operating setup that can be installed, diagnosed, and used
without remembering the development commands.

## Reference topology

The current reference deployment is:

| Role | Address / identity | Notes |
| --- | --- | --- |
| Runtime/control server | `192.168.20.68` | Linux host running control-plane, runtime-host-agent, MAME, and FFmpeg |
| Seat 1 | `windows-seat-1` | Windows client, media destination currently `192.168.20.10` |
| Seat 2 | `windows-seat-2` | Windows client, can join or spectate active sessions |
| Seat 3 | `windows-seat-3` | Windows client; four-seat launcher flow validated |
| Seat 4 | `windows-seat-4` | Windows client; four-seat launcher flow validated |
| Browser seats | any device on `FOURPLAY_BROWSER_SEAT_NETWORKS` | Opt-in WebRTC seats; `/play` is the browser client, and the public site root opens it (the old `/client*` pages redirect there) |

Phase 3 assumes wired LAN play for the Windows seats. If a seat's IP changes, update the matching
launcher or set `FOURPLAY_SEAT_ADDRESS` before starting the client.

The visible game list is intentionally curated. Do not add every verified MAME
clone or regional variant to the player-facing catalog; prefer one entry per
game using the US-first, World-second rule in
[Catalog Curation](../design/CATALOG-CURATION.md).

Also require a successful 4-Play headless launch before keeping a set visible.
Some verified MAME sets stop before raw media starts and must remain quarantined
until the runtime can handle their startup condition.

The current validated reference catalog contains 14 visible games:

- `aliens`
- `altbeast`
- `avspu`
- `dino`
- `dkong`
- `dkong3`
- `ffightuc`
- `goldnaxeud`
- `kinst`
- `punisheru`
- `simpsons`
- `tmnt`
- `tmnt2`
- `wwfmania`

This list is the checked-in `catalog/test-catalog.json`. Games installed through
Admin imports ([import record](../testing/ADMIN-GAME-IMPORT.md))
are added outside this file and follow the same launch rule.

## Standard ports

The reference host should reserve a broad enough port pool for several sessions,
joined seats, spectators, and preview traffic:

| Purpose | Default range |
| --- | --- |
| Control plane HTTP | `8080/tcp` |
| Media streams | `41000-41099/udp` |
| Seat input | `42000-42099/udp` |
| WebRTC ICE, browser seats only | `50000-50999/udp` |
| WebRTC session signaling | `43000-43099/tcp`, bound to `127.0.0.1`; needs no firewall rule |

The control plane owns allocation from the media and input pools. Seats should not hard-code a
media port when using the control-plane workflow; they receive session and
viewer grants from the server.

## Server startup target

The Phase 3 server should run these long-lived processes:

1. `control-plane-server`
2. `runtime-host-agent`

The runtime-host agent launches `session-runtime`, MAME, and FFmpeg per active
session. Those child processes should disappear when a session stops.

Systemd templates are provided in `deploy/systemd/`:

- `4play-control-plane.service`
- `4play-runtime-host-agent.service`
- `4play-webrtc-spike-publisher.service` (test-pattern spike only; not needed
  for session media)
- `4play.env.example`
- `install-reference-server.sh`

Install them on the Linux server only after reviewing the tokens and paths.
Optional features are off by default in the environment template:

- browser seats: set `FOURPLAY_WEBRTC_SESSION_PUBLISHERS=1` and follow
  [the systemd README](../../deploy/systemd/README.md);
- Admin game imports: set the `FOURPLAY_GAME_IMPORT_*` values; see
  [the import record](../testing/ADMIN-GAME-IMPORT.md);
- WAN tester access: the TURN, enrollment, and nginx helpers in
  `deploy/systemd/` and `deploy/nginx/` are covered by
  [the WAN tester rollout](WAN-TESTER-ROLLOUT.md).

```bash
cd ~/src/4-play
sudo deploy/systemd/install-reference-server.sh
sudo nano /etc/4play/4play.env
sudo systemctl enable --now 4play-control-plane.service
sudo systemctl enable --now 4play-runtime-host-agent.service
```

The reference environment should point at the checked-in test catalog unless a
site-specific catalog has been created:

```text
FOURPLAY_CATALOG_PATH=/home/blake/src/4-play/catalog/test-catalog.json
```

Some arcade titles perform longer self-tests or show startup warnings before
raw media begins flowing. Keep the startup media watchdog long enough for the
expanded catalog:

```text
FOURPLAY_STARTUP_MEDIA_TIMEOUT_SECONDS=30
```

The reference MAME UI config should also skip previously acknowledged startup
warnings for headless cabinet operation:

```bash
sudo sed -i 's/^skip_warnings .*/skip_warnings             1/' /opt/4play/config/mame/ui.ini
sudo sed -i 's/^skip_gameinfo .*/skip_gameinfo             1/' /opt/4play/config/mame/mame.ini
```

These settings alone do **not** acknowledge first-launch emulation warnings.
Fresh session configuration directories need the opt-in custom MAME
[headless warning acknowledgment patch](../../deploy/mame/README.md).
It preserves severe/ROM-loader warning blocks and logs non-critical warnings.

## Windows seat startup target

Windows launchers are provided in `deploy/windows/`:

- `Start-4Play-Seat1.ps1`
- `Start-4Play-Seat2.ps1`
- `Start-4Play-Seat3.ps1`
- `Start-4Play-Seat4.ps1`

Each script starts `seat-input.exe` with a stable `--seat-id`, the reference
control plane, the seat token, and the local media destination address.

`Start-4Play-NativeSeat1.ps1` through `Start-4Play-NativeSeat4.ps1` start the
packaged native seat client (`seat-client-native.exe`, release build preferred)
with the same seat IDs and a localhost UI on ports `40704`–`40707`. If
PowerShell blocks the scripts, `Enable-4PlaySeatLaunchers.ps1 -CurrentUser`
allows them for the current Windows user.

The scripts are intentionally manual first. After the four-seat behavior is
stable, they can be registered as Windows startup tasks.

See `deploy/windows/README.md` for the current four-seat manual test flow.

## Diagnostics

The commands below take the seat API token from `FOURPLAY_SEAT_API_TOKEN`.
Several Phase 3 scripts fall back to the old development token
`phase-1c-seat-token-2026` when it is unset; that fallback fails against a
server whose tokens have been rotated (see
[WAN enrollment setup](WAN-ENROLLMENT-SETUP.md)), so set the variable
explicitly. The Admin console's System view shows the same commands with
placeholders, and its Sessions view can request stale-session cleanup without
SSH.

To clean up stale active sessions before a strict validation run:

```bash
cd ~/src/4-play
tools/phase-3-cleanup-sessions.sh
```

To clean up and immediately run the strict idle smoke check:

```bash
tools/phase-3-cleanup-sessions.sh --smoke
```

For a pass/fail readiness check of the systemd-managed reference server, run:

```bash
cd ~/src/4-play
tools/phase-3-systemd-smoke.sh
```

By default, the smoke check warns rather than fails when sessions are currently
active or when the expanded catalog has incomplete presentation metadata. The
validated Phase 3 reference state should pass the strict gate with 14 complete
catalog entries and 56 present catalog assets:

```bash
FOURPLAY_PHASE3_STRICT_IDLE=1 \
FOURPLAY_PHASE3_STRICT_METADATA=1 \
tools/phase-3-systemd-smoke.sh
```

The default minimum visible catalog count is the current curated 14-game set.
Override it when testing a larger import batch:

```bash
FOURPLAY_PHASE3_MINIMUM_GAME_COUNT=19 tools/phase-3-systemd-smoke.sh
```

To print firewall commands derived from the configured control-plane and UDP
port pools:

```bash
cd ~/src/4-play
FOURPLAY_ENV_FILE=/etc/4play/4play.env \
FOURPLAY_TRUSTED_SOURCE=192.168.20.0/24 \
tools/phase-3-firewall-plan.sh
```

That plan covers HTTP and the native media and input pools only. When browser
seats are enabled, also print the source-restricted ICE rules:

```bash
sudo python3 tools/webrtc-firewall-plan.py \
  --env-file /etc/4play/4play.env \
  --source 192.168.20.0/24
```

For a compact automated acceptance gate, run:

```bash
cd ~/src/4-play
FOURPLAY_CONTROL_PLANE_URL=http://127.0.0.1:8080 \
FOURPLAY_SEAT_API_TOKEN=<seat-api-token> \
tools/phase-3-acceptance-check.sh \
  --soak-results /tmp/4play-phase-3-soak-20261009-175455-manual
```

The acceptance check runs strict smoke and, when a soak directory is supplied,
generates a soak report into one artifact directory. It also writes
`acceptance-summary.json` so later runs can be compared without scraping the
terminal output.

To compare two acceptance runs:

```bash
tools/phase-3-compare-acceptance.py \
  /tmp/4play-phase-3-acceptance-baseline/acceptance-summary.json \
  /tmp/4play-phase-3-acceptance-candidate/acceptance-summary.json
```

Run this on the Linux server:

```bash
cd ~/src/4-play
tools/phase-3-diagnostics.sh
```

The report checks:

- service/process status
- control-plane health/readiness
- active sessions
- runtime host registration
- configured games
- relevant TCP/UDP listeners
- active MAME, FFmpeg, and session-runtime children
- `/dev/uinput` permissions
- 4-Play virtual input devices
- recent control-plane and runtime-host-agent journal entries
- recent host-agent logs

For a machine-readable catalog snapshot:

```bash
FOURPLAY_CONTROL_PLANE_URL=http://127.0.0.1:8080 \
FOURPLAY_SEAT_API_TOKEN=<seat-api-token> \
./target/release/catalog-admin report --json
```

After moving to the systemd-backed database, restore the current reference
metadata if the report shows incomplete catalog entries:

```bash
FOURPLAY_CONTROL_PLANE_URL=http://127.0.0.1:8080 \
FOURPLAY_SEAT_API_TOKEN=<seat-api-token> \
./target/release/catalog-admin seed-known-metadata

FOURPLAY_CONTROL_PLANE_URL=http://127.0.0.1:8080 \
FOURPLAY_SEAT_API_TOKEN=<seat-api-token> \
./target/release/catalog-admin seed-placeholders \
  --asset-root /home/blake/src/4-play/data/assets \
  --update-metadata
```

As of the Phase 3 metadata seeding pass, the strict idle smoke target is:

```text
Phase 3 systemd smoke summary: 15 passed, 0 warned, 0 failed
```

The four-seat Windows launcher and join/spectate flow has been manually
validated on the reference setup. The validation record is in
[Phase 3 Reference Table Validation](../testing/PHASE-3-REFERENCE-TABLE-VALIDATION.md).

Use [Phase 3 Soak Runbook](../testing/PHASE-3-SOAK-RUNBOOK.md) for the longer
family/party validation run that remains before Phase 3 exit.

During that run, `tools/phase-3-soak-monitor.sh` can capture periodic API,
process, listener, and diagnostic snapshots without controlling the game
sessions.

Use [Phase 3 Physical Table Checklist](../testing/PHASE-3-PHYSICAL-CHECKLIST.md)
for the final physical control, audio, display, and recovery observations. When
those checks are accepted, copy
[Phase 3 Closeout Template](../testing/PHASE-3-CLOSEOUT-TEMPLATE.md) into a
dated closeout note and mark Phase 3 complete.

To create a dated closeout draft from an acceptance artifact:

```bash
tools/phase-3-create-closeout.sh \
  /tmp/4play-phase-3-acceptance-YYYYMMDD-HHMMSS/acceptance-summary.json
```

## Acceptance target

Phase 3 exits when the reference table can:

- boot the Linux server into a ready state without manual process launch
- start four Windows seats from stable launchers
- start, join, leave, rejoin, and spectate sessions predictably
- recover from a stopped seat without corrupting player-slot state
- recover from stopped MAME/FFmpeg/session-runtime children without affecting
  unrelated sessions
- run a multi-hour family/party play session with predictable cleanup
- produce a useful diagnostics report when something goes wrong
