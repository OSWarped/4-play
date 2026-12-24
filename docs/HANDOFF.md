# 4-Play engineering handoff

Generated: 2026-12-24  
Checkout: `main` at `1b9b99c98070f480573d5d204b850eeb6e9b5dd5` plus uncommitted work

This is the first document Claude should read. It describes the actual checkout,
not just the last completed milestone. Preserve the dirty working tree until its
changes have been understood and deliberately completed or separated.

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
validation remain open. The root README and `docs/STATUS.md` understate newer
work; use `docs/TODO.md`, recent commits, code, and dated test records for the
newest truth.

## Current uncommitted work — do not lose

At handoff, 13 tracked files are modified (about 450 insertions, 37 deletions).
These edits predate this handoff and have not been reformatted or altered here.
They appear to combine three related but not yet fully closed slices.

### 1. Automatic abandoned-session reconciliation — implemented, needs Linux check

Files: `control-plane/server/src/{main,lib,store}.rs`,
`deploy/systemd/4play.env.example`, `docs/design/PLAYER-SLOTS.md`,
`docs/adr/ADR-0007-session-reconciliation-and-presence-leases.md`.

Policy and rationale are in ADR-0007. In short:

- One participant rule (`session_has_participants`) for explicit leave and
  periodic reconciliation. Unexpired `disconnected` grace counts as attended;
  the first draft stopped those games on the next pass.
- Browser players get a 60-second presence lease on their occupied slot,
  renewed on each WebRTC player offer and input-lease renewal
  (`renew_player_presence` in `lib.rs`). A lapsed lease becomes `disconnected`
  with the 300-second grace. Native seats keep no lease and never expire.
- Reconciliation runs in-process (`spawn_session_reconciler`), not as an HTTP
  self-call. `cleanup-stale` is back to its original behavior.
- Stuck `requested/allocating/starting/ready` sessions stop after the transition
  timeout; unacknowledged `stopping` becomes `terminated`; `unhealthy` is
  not timed out.
- `PRAGMA user_version = 1` migration clears the old, unenforced creator-slot
  leases on upgrade.
- Tests: `reconcile_*`, `lapsed_browser_presence_*`, `spectator_grant_keeps_*`,
  `explicit_leave_preserves_*`, `stuck_launch_*`, `unacknowledged_stop_*`,
  `unhealthy_session_*`, `upgrade_clears_*`, and the extended
  `browser_input_lease_forwards_authorization_and_reports_stale_peer` in
  `lib.rs`.

Still open: Linux reference-host check that an abandoned browser game reaches
`stopped` and its processes are reaped; a native-seat control-plane presence
heartbeat (follow-up).

### 2. Browser navigation cleanup and Client V5 layout tuning

Files: `control-plane/server/static/client/{app.js,index.html}`,
`control-plane/server/static/client-v5/styles.css`, and
`control-plane/server/src/browser_seats.rs`.

- Browser history/back navigation now attempts to leave a game.
- `pagehide` sends best-effort keepalive release/delete requests before stopping
  media, with server lease expiry as the fallback.
- “Leave game” is relabeled “Back to games.”
- V5 portrait/landscape touch layouts use a fixed 8.5rem joystick area and a
  three-column system-button layout; asset tests assert the CSS invariants.

This needs real iOS Safari and Android Chrome validation: browser back/swipe-back,
rotation, background/foreground, fullscreen, reconnect, input release, safe areas,
and repeated enter/leave cycles. Check that `history.back()` does not double-run
cleanup or unexpectedly navigate away after a `popstate`-initiated leave.

### 3. Protected WAN Admin exposure

Files: `deploy/nginx/{activate-protected-edge.py,arcade-public.conf.example}`,
`deploy/systemd/configure-wan-enrollment.py`,
`tools/{check-local-wan-edge.py,test-wan-nginx.py}`.

- The TLS edge now deliberately exposes `/admin` and an allowlist of Admin APIs,
  forwarding `Authorization` only on that surface.
- Runtime-host APIs remain blocked.
- Activation and tests are updated for authenticated Admin behavior and upgrade
  compatibility with the previous managed nginx candidate.

This is security-sensitive. Before rollout, run the nginx unit/check scripts and
live protected-edge verification. Confirm every allowlisted path is required,
every mutating endpoint still authenticates, browser gameplay routes still strip
raw Authorization, runtime registration/heartbeat/catalog endpoints remain
unreachable, and logs never capture bearer tokens. Update `SECURITY.md` and the
WAN rollout/activation docs if this becomes accepted behavior.

## Validation captured at handoff

Run from repository root on native Windows:

```powershell
cargo test -p control-plane-server
```

Result: pass — 98 library tests and 2 tester-access binary tests. One warning:
`renew_player_slot_lease` is unused.

```powershell
cargo test --workspace
```

Result: expected platform failure. `runtime/session-runtime` uses Unix-only APIs
(`std::os::unix`, FIFOs, `uinput`, `termios`, `poll`, `pipe2`). Run the full
workspace on Linux; do not “fix” this by weakening runtime behavior just to make
the Linux runtime compile on Windows.

```powershell
node --test tools/test-*.cjs
```

Result: 24 tests passed before one failure in
`tools/test-admin-asset-upload.cjs` (“successful upload applies path only to chosen
field and reminds operator to save metadata”). The aggregate process did not exit
cleanly and was interrupted. The failing file does exit when run alone: 6 pass,
1 fail. Its concrete error is `Cannot set properties of undefined (setting
'dirty')`; the rendered status therefore lacks the expected “Save metadata” text.
This failure also occurs at `HEAD` (the test's fake form lacks `dataset`), so it
predates the WIP. Separately, the aggregate hang is `tools/test-browser-media-lifecycle.cjs`:
the WIP `app.js` calls `enterBrowserHistory`/`leaveBrowserHistory`, which sit outside
the source slice that test evaluates. Stubbing them restores 12/12. That belongs to
WIP slice 2.

```powershell
cargo fmt --all -- --check
```

Result: fails due formatting drift in both dirty and already tracked Rust files,
including `browser_seats.rs`, `lib.rs`, `store.rs`, host-agent runtime, and session
runtime MAME tests. Format deliberately and review the resulting diff rather than
mixing a repository-wide mechanical rewrite into the functional WIP blindly.

No Linux reference-host, nginx live-edge, real-browser, physical-table, or mobile
device validation was performed during this documentation handoff.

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
Seat <==== WebRTC H.264/audio + input data channel/UDP ===== Session runtime
                                                               |
                                      MAME <-> raw A/V FIFOs, uinput controller
```

The control plane is authoritative for catalog visibility, host liveness,
allocation, session lifecycle, slots, grants, tester access, and Admin state.
The host agent is authoritative for local capabilities and process supervision.
Each session runtime owns its MAME/FFmpeg processes, transient filesystem,
controller, ports, media bridge, and cleanup. Shared protocol crates define the
wire/domain types. Seats may render/cache/recover, but do not own game state.

## Code map

- `control-plane/server/src/lib.rs` — main router, API handlers, auth boundary,
  session/catalog/Admin/media endpoints, and many integration-style tests.
- `control-plane/server/src/store.rs` — SQLite schema/persistence and transactional
  allocation, lifecycle, slots, grants, cleanup, and metadata policy.
- `control-plane/server/src/browser_seats.rs` — LAN/WAN browser enrollment,
  cookie identity, scoped proxy, and Client V2–V5 assets.
- `control-plane/server/src/{tester_access,wan_media,wan_testers,thegamesdb,game_imports}.rs`
  — bounded security-sensitive subsystems.
- `control-plane/server/static/` — embedded Admin, browser clients, and WebRTC test UI.
- `runtime/host-agent/` — Linux host capability/catalog discovery, assignment poll,
  session process supervision, previews, and WebRTC publisher integration.
- `runtime/session-runtime/` — Linux-only MAME lifecycle, media FIFOs/queues,
  encoding, network input, virtual controllers, and teardown.
- `shared/control-protocol/` — public control-plane types and lifecycle enums.
- `shared/input-protocol/` — authenticated controller-state packet format.
- `clients/seat-client-core/` — shared seat state and input logic.
- `clients/seat-client-native/`, `clients/seat-client-runtime/`, `clients/seat-input/`
  — packaged/native, terminal, and Windows development clients.
- `deploy/systemd/`, `deploy/nginx/`, `deploy/windows/` — reference deployment.
- `tools/` — smoke/soak/security checks, WebRTC publishers, catalog/import tools.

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

## Recommended continuation order

1. Save a patch or otherwise preserve the dirty tree; do not reset it.
2. Re-run `cargo test -p control-plane-server` and the failing asset-upload Node
   test in isolation to establish a reproducible baseline.
3. Split or at least reason about the three WIP slices independently:
   reconciliation, browser/V5 behavior, and WAN Admin exposure.
4. Complete reconciliation semantics and tests; resolve the unused renewal method.
5. Validate nginx generation and local/live protected-edge policy before enabling
   remote Admin access.
6. Run the documented Client V5 mobile checks on physical iOS/Android devices.
7. Run full Cargo plus relevant phase/WAN smoke tests on the Linux reference host.
8. Refresh `docs/STATUS.md`, relevant operations/testing docs, and `docs/TODO.md`;
   keep Client V4 available until V5 is explicitly accepted.
9. Complete the Phase 3 physical checklist, family/party soak, and closeout record.

## Known sharp edges

- The control-plane binary embeds static assets; changing JS/CSS requires rebuild
  and service restart, followed by a hard refresh.
- WebRTC/session port relationships and firewall ranges are configuration-coupled;
  read comments in `deploy/systemd/4play.env.example` before changing pools.
- The protected edge intentionally exposes a narrow route set. A regex change can
  accidentally publish runtime or operator capabilities.
- Browser credentials, server API bearer tokens, tester invitations/admissions,
  TURN credentials, and per-session grants are distinct security domains.
- MAME catalog/runtime metadata is host-discovered and allowlisted; presentation
  metadata must not become an arbitrary launch channel.
- Preview failure must never block start/join/play.
- Explicit leave, temporary disconnect, lease expiry, spectator presence, host
  loss, and stuck lifecycle transitions have different shutdown semantics.
- Game assets and imports are path-, type-, and size-bounded. Preserve traversal,
  MIME/signature, overwrite, and staging safeguards.

## Definition of a safe handoff from here

Before declaring the current WIP complete: tests for its policy pass; Linux and
browser/device behavior is validated where required; operational/security docs
match deployed routes and environment variables; no secrets or copyrighted game
content appear in the diff; unrelated working-tree changes remain intact; and
the next engineer can identify the exact accepted commit and remaining TODOs.
