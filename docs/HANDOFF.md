# 4-Play engineering handoff

Refreshed: 2026-12-24  
Base: `main` at `1b9b99c` (Tune WebRTC sessions for constrained WAN links)

This is the first document Claude should read. It describes the current
working state, not just the last completed milestone. Verify it with
`git status`, `git branch -a`, and the commands under
[Validation](#validation) before relying on it.

## Executive state

4-Play is well beyond its original feasibility prototype. The current system has:

- a Rust/Axum/SQLite control plane with authenticated, versioned APIs;
- Linux runtime-host discovery, registration, heartbeat, allocation, supervision,
  and failure reporting;
- isolated MAME session runtimes with raw A/V capture, FFmpeg encoding, virtual
  controllers, authenticated UDP input, previews, and cleanup;
- shared-session player slots, reconnect leases, spectators, and session summaries;
- browser-native WebRTC play, LAN/WAN browser enrollment, tester invitations,
  several client UI generations, and experimental mobile Client V5 controls;
- native/terminal seat clients and Windows launchers;
- an Admin/Producer UI for catalog metadata, artwork, imports, tester access,
  sessions, and system visibility;
- reference Linux/systemd, nginx protected-edge, coturn, firewall, smoke, soak,
  and physical-table operational material.

Phase 1 (feasibility, isolation, orchestration) and Phase 2 (shared-session MVP)
are accepted. Phase 3 reference-table closeout and Client V5 physical-device
validation remain open.

**All in-progress work is committed on five branches off `main`, pushed and
awaiting pull requests** (no PR is open yet; the GitHub CLI was not available).
The local checkout has no uncommitted code changes. Nothing here has been
deployed or run on the Linux reference host.

## Open branches

Each branch was tested alone on Windows. All five also merge cleanly together
(verified in a throwaway merge; see [Validation](#validation)), so they can be
merged in any order. Overlaps are in separate regions of the same files:
`session-reconciliation` and `protected-wan-admin` both touch `main.rs`,
`lib.rs`, and `4play.env.example`; `client-v5-touch-layout` and
`protected-wan-admin` both touch the `browser_seats.rs` tests.

### `session-reconciliation` (`46426d6`): needs Linux check

Sessions that nobody would stop (a vanished browser, a stuck launch, an
unacknowledged stop) are now reconciled by the control plane itself. Policy and
rationale: `docs/adr/ADR-0007-session-reconciliation-and-presence-leases.md`;
lease table: `docs/design/PLAYER-SLOTS.md`.

- One participant rule, `session_has_participants` in `store.rs`, for explicit
  leave and periodic reconciliation. Unexpired reconnect grace counts as present.
- Browser players get a 60-second presence lease, renewed on each WebRTC player
  offer and 20-second input-lease renewal (`renew_player_presence` in `lib.rs`).
  A lapsed lease becomes `disconnected` with the 300-second grace. Native seats
  keep no lease.
- Runs in-process every 30 s (`spawn_session_reconciler`). Stuck
  `requested/allocating/starting/ready` sessions stop after 120 s; unacknowledged
  `stopping` becomes `terminated` after 120 s; `unhealthy` is never timed out.
- `PRAGMA user_version = 1` migration clears old, unenforced creator-slot leases.
- Settings: `FOURPLAY_SESSION_RECONCILE_SECONDS`,
  `FOURPLAY_SESSION_TRANSITION_TIMEOUT_SECONDS` (keep above the host's
  `FOURPLAY_STARTUP_MEDIA_TIMEOUT_SECONDS`), `FOURPLAY_SESSION_STOPPING_TIMEOUT_SECONDS`.

Remaining: on the reference host, abandon a browser player mid-game and confirm
the session reaches `stopped` and MAME/FFmpeg are reaped; soak a native seat.
Follow-up: a native-seat control-plane presence heartbeat. Until then a native
seat that vanishes without disconnecting keeps its game running.

### `protected-wan-admin` (`154cd06`): security-sensitive, needs Linux and live edge

Publishes the Admin console, and only the raw `/api/v1` routes it calls, at
the TLS edge. Decision: `docs/adr/ADR-0008-remote-admin-through-protected-edge.md`.

- `control-plane/server/src/remote_admin.rs`: edge-marked `/api/v1` requests
  must present the new optional `FOURPLAY_ADMIN_API_TOKEN`; seat and
  runtime-host tokens are refused there. Unset token means remote Admin is disabled.
- `deploy/nginx/arcade-public.conf.example`: the `/admin` page keeps the
  server-level headers; the Admin API location repeats the full header set,
  because any `proxy_set_header` in a location discards inherited ones. It
  allows 11m bodies and adds the TheGamesDB stage route.
- `deploy/nginx/activate-protected-edge.py` accepts `main`'s current config,
  the one before it, and the earlier unreleased Admin draft as upgrade sources.
- `tools/test-wan-nginx.py` checks the header invariant and route allowlist
  without nginx; the isolated nginx test (forged headers on every Admin route,
  413 above 11m) needs Linux and **has not been run**.

**Deploy order:** rebuild and restart the control plane first; then run
`tools/test-wan-nginx.py`, `tools/check-local-wan-edge.py --run`, and
`sudo python3 deploy/nginx/activate-protected-edge.py --apply`. The activation
post-check rolls back if the running control plane still accepts the seat
token through the edge. Then test remote Admin login, an artwork upload, and a
game-import chunk over cellular.

### `browser-back-navigation` (`4c748c2`): needs physical devices

- `client/app.js`: browser back and mobile swipe-back leave the game (one
  history entry, consumed once); `pagehide` sends best-effort keepalive
  release/spectator-delete requests.
- `tools/test-browser-media-lifecycle.cjs` no longer hangs: it now loads the
  real history helpers, bounds a microtask-only wait loop that previously spun
  forever, and covers the history behavior.

Remaining: iOS Safari and Android Chrome back/swipe-back, background/foreground,
rotation, input release, repeated enter/leave, and back/forward-cache restore
(`pagehide` also fires there and may release the slot of a page that returns).

### `client-v5-touch-layout` (`f04974d`): needs physical devices

`client-v5/styles.css` fixes the joystick to an 8.5rem zone, puts system
buttons in a three-column grid, and gives portrait controls their own row. The
browser player's "Leave game" becomes "Back to games". `browser_seats.rs` asset
tests pin the CSS. Remaining: phone sizes, safe areas, and both orientations.
Keep Client V4 as the fallback until V5 is accepted.

### `fix-admin-asset-upload-test` (`2bada44`): ready

The test's fake form lacked `dataset`, which the upload code has written since
`2a297f3`. Test-only change; it failed on `main`.

### `agent-handoff-docs`

This file and `CLAUDE.md`.

## Validation

Windows, 2026-12-24, on the combined merge of all five branches:

| Command | Result |
|---|---|
| `cargo test -p control-plane-server` | 113 + 2 pass, no warnings |
| `node --test tools/test-*.cjs` | 89/89 pass, finishes in about a second |
| `python tools/test-wan-nginx.py` | 3 static tests pass; isolated nginx test skipped (needs Linux nginx) |
| `cargo fmt --all -- --check` | 5 pre-existing hunks remain in older code (`lib.rs` thumbnails, `store.rs` WAN streaming limit, `browser_seats.rs` asset test), plus drift in `runtime/host-agent` and `runtime/session-runtime`; left alone deliberately |

On `main` alone: the Node suite hangs (`test-browser-media-lifecycle.cjs` with
the then-uncommitted `app.js`) and `test-admin-asset-upload.cjs` fails; both are
fixed on the branches above.

`cargo test --workspace` is expected to fail on Windows: `runtime/session-runtime`
uses Unix-only APIs. Run the full workspace on Linux; do not weaken runtime
behavior to make it compile on Windows.

Not yet performed anywhere: Linux reference-host runs, isolated or live nginx,
real-browser or mobile-device checks, and the physical table.

Windows note: `git show <rev>:<path>` prints files with CRLF line endings on
this machine (`core.autocrlf=true`), so it can make LF blobs look like CRLF.
Use `git cat-file -p <rev>:<path>` to inspect stored bytes.

## Architecture in one pass

```text
Browser/native seat
  |  HTTPS control, enrollment, signaling
  v
Control plane (Axum + SQLite) <---- heartbeat/catalog/state ---- Runtime host agent
  |                                                            |
  | scoped allocation/grants                                   | supervises
  |                                                            v
  +---- WebRTC signaling ------------------------------> Session publisher
                                                               |
Browser seat <== WebRTC VP8/Opus + input data channel ====== (publisher)
Native seat  <== UDP MPEG-TS H.264/AAC + UDP input ======== Session runtime
                                                               |
                                      MAME <-> raw A/V FIFOs, uinput controller
```

The control plane is authoritative for catalog visibility, host liveness,
allocation, session lifecycle, slots, grants, tester access, and Admin state.
The host agent is authoritative for local capabilities and process supervision.
Each session runtime owns its MAME/FFmpeg processes, transient filesystem,
controller, ports, media bridge, and cleanup. Shared protocol crates define the
wire/domain types. Seats may render/cache/recover, but do not own game state.

Launch path: a seat calls `POST /api/v1/sessions`; the store allocates a host,
ports, an input token, and player slots (creator occupies slot 1). The host
agent polls its assignments (`runtime/host-agent/src/lib.rs`
`reconcile_sessions`), starts `session-runtime` with server-built arguments
(`runtime.rs` `ensure_started`), and reports `starting`, then `ready` and
`active` in one pass. The WebRTC publisher reads the runtime's raw media pipes;
the browser signals through `/sessions/{id}/webrtc/offer`. On `stopping` the
agent stops the runtime and reports `stopped`; it also stops any process no
longer assigned. Heartbeat loss moves sessions to `runtime_lost`.

## Code map

- `control-plane/server/src/lib.rs`: main router, API handlers, auth boundary,
  session/catalog/Admin/media endpoints, and many integration-style tests.
- `control-plane/server/src/store.rs`: SQLite schema/persistence and transactional
  allocation, lifecycle, slots, grants, reconciliation, and metadata policy.
- `control-plane/server/src/browser_seats.rs`: LAN/WAN browser enrollment,
  cookie identity, scoped proxy, and Client V2–V5 assets.
- `control-plane/server/src/remote_admin.rs` (on `protected-wan-admin`): edge
  Admin-token gate.
- `control-plane/server/src/{tester_access,wan_media,wan_testers,thegamesdb,game_imports}.rs`:
  bounded security-sensitive subsystems.
- `control-plane/server/static/`: embedded Admin, browser clients, and WebRTC test UI.
- `runtime/host-agent/`: Linux host capability/catalog discovery, assignment poll,
  session process supervision, previews, and WebRTC publisher integration.
- `runtime/session-runtime/`: Linux-only MAME lifecycle, media FIFOs/queues,
  encoding, network input, virtual controllers, and teardown.
- `shared/control-protocol/`: public control-plane types and lifecycle enums.
- `shared/input-protocol/`: authenticated controller-state packet format.
- `clients/seat-client-core/`: shared seat state and input logic.
- `clients/seat-client-native/`, `clients/seat-client-runtime/`, `clients/seat-input/`:
  packaged/native, terminal, and Windows development clients.
- `deploy/systemd/`, `deploy/nginx/`, `deploy/windows/`: reference deployment.
- `tools/`: smoke/soak/security checks, WebRTC publishers, catalog/import tools.

## Documentation routing

- Product intent: `docs/VISION.md`, `docs/requirements/REQUIREMENTS.md`.
- Current queue: `docs/TODO.md`; milestone history: `docs/ROADMAP.md`.
- Boundaries/model: `docs/architecture/` and accepted decisions in `docs/adr/`.
- Feature intent: `docs/design/` (especially browser media, UI workflow, input,
  Admin/Producer, catalog, player slots, and signaling).
- Deployment/operator truth: `docs/operations/` and `deploy/*/README.md`.
- Evidence and repeatable checks: `docs/testing/`; experiments: `docs/experiments/`.
- Historical summaries: `README.md`, `docs/STATUS.md`, `docs/FOUNDATION-SUMMARY.md`.

When documentation conflicts, use this priority: current code and tests; dated
accepted validation/operations record; accepted ADR; current TODO; architecture
and requirements; status/README; early foundation documents.

Known drift, not yet fixed:

- `docs/architecture/ARCHITECTURE.md` still describes MPEG-TS over UDP as the
  media path, calls allocation unimplemented, and lists the operator client as
  not implemented.
- `docs/TODO.md` (2026-10-31) says to add V5 to the WAN route once accepted, but
  `/client-v5` is already served by the protected edge config.
- `docs/STATUS.md` (2026-10-09) and the root README predate the browser, WAN,
  and Admin work.

## Recommended continuation order

1. Open the five pull requests and review them, `protected-wan-admin` most
   carefully (security boundary).
2. Merge `fix-admin-asset-upload-test`, then the others; rerun the
   [Validation](#validation) commands on `main`.
3. On the Linux reference host: full `cargo test --workspace`, the phase/WAN
   smoke tests, and the reconciliation abandonment check.
4. Deploy the control plane with the remote-Admin gate, then the nginx
   sequence above; set `FOURPLAY_ADMIN_API_TOKEN` only if remote Admin is wanted.
5. Run the Client V5 and back-navigation checks on physical iOS and Android.
6. Refresh `docs/STATUS.md`, `docs/architecture/ARCHITECTURE.md`, and
   `docs/TODO.md`; keep Client V4 available until V5 is explicitly accepted.
7. Complete the Phase 3 physical checklist, family/party soak, and closeout record.
8. Follow-up: native-seat control-plane presence heartbeat (ADR-0007).

## Known sharp edges

- The control-plane binary embeds static assets; changing JS/CSS requires rebuild
  and service restart, followed by a hard refresh.
- WebRTC/session port relationships and firewall ranges are configuration-coupled;
  read comments in `deploy/systemd/4play.env.example` before changing pools.
- The protected edge intentionally exposes a narrow route set. A regex change can
  accidentally publish runtime or operator capabilities, and any
  `proxy_set_header` in a location silently drops the server-level header set.
- Browser credentials, server API bearer tokens, the Admin API token, tester
  invitations/admissions, TURN credentials, and per-session grants are distinct
  security domains.
- MAME catalog/runtime metadata is host-discovered and allowlisted; presentation
  metadata must not become an arbitrary launch channel.
- Preview failure must never block start/join/play.
- Explicit leave, temporary disconnect, presence-lease expiry, spectator
  presence, host loss, and stuck lifecycle transitions have different shutdown
  semantics (ADR-0007).
- Browser tests evaluate slices of `static/client/app.js` and
  `static/admin/app.js`; a helper added outside a slice must be loaded or faked
  by the test.
- Game assets and imports are path-, type-, and size-bounded. Preserve traversal,
  MIME/signature, overwrite, and staging safeguards.

## Definition of a safe handoff from here

Before declaring work complete: tests for its policy pass; Linux and
browser/device behavior is validated where required; operational/security docs
match deployed routes and environment variables; no secrets or copyrighted game
content appear in the diff; unrelated working-tree changes remain intact; and
the next engineer can identify the exact accepted commit and remaining TODOs.
