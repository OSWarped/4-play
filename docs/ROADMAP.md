# 4-Play Roadmap

Last updated: 2026-12-31

Current detail lives in [STATUS.md](STATUS.md) and the active backlog in
[TODO.md](TODO.md).

## Where we stand against the vision (2026-12-31)

The [vision](VISION.md) asks for seats that show games to start, sessions to
join, open player positions and sessions to watch, without the player knowing
anything about emulators, ROMs or hosts. That experience works today on the
reference host, from native seats and from the browser client `/play`, on the
home network and through the protected public edge.

| Product principle | Standing |
| --- | --- |
| 1. Social play over a large ROM list | Met. The `/play` home leads with live games, player counts and genre aisles. |
| 2. Discover what is happening in the arcade | Met. Live sessions, open slots, still previews and spectating. |
| 3. Feels close to local emulation | Partly. Play feels right in use, but button-to-photon latency is unmeasured, and on 2026-12-31 two large-frame games ran at 70–81% speed for a LAN seat; that is fixed, confirmed so far with one of them. |
| 4. Preserve game-specific arcade behavior | Mostly. Native refresh rates, rotation and button counts are kept; player positions are labels without gameplay meaning. |
| 5. One backend, many client types | Met. Native Windows seats; `/play` on desktops, phones, tablets and TVs with touch, keyboard and gamepad. |
| 6. Small, playable milestones | Met. |
| 7. One repeatable runtime path for every session | Met. Concurrent isolation is proven. |
| 8. Previews and spectators never cost players latency | Designed in, not proven under load. The large-frame slowdown was the media reader stalling MAME, not preview or spectator load. |

The gaps that matter most: the flagship four-seat table has not been through
its Phase 3 closeout; `/play` has not been accepted on physical phones over
cellular or with a gamepad on a TV; and the requirements still open are listed
under *Current evidence* in [REQUIREMENTS.md](requirements/REQUIREMENTS.md).

## Milestones

Technical feasibility and the product MVP remain separate milestones.

- **Technical feasibility** proves that centrally hosted emulation can feel responsive, remain isolated, and recover predictably.
- **Product MVP** proves the social experience: multiple seats can discover, preview, start, join, and spectate sessions without operator intervention.

## Phase 0 — Foundation

Status: **complete enough for active implementation**.

Completed:

- product vision and requirements
- architecture and ADR process
- legal game-package boundaries
- repository and issue workflow
- X-free Linux MAME validation
- Rust workspace and initial session runtime

## Phase 1A — Remote-Play Feasibility

Status: **accepted for orchestration; optional measurements deferred**.

Validated:

- one-command headless MAME launch from Rust
- direct raw video and PCM audio output from MAME
- synchronized H.264/AAC streaming over the wired LAN
- UDP MPEG-TS playback on a Windows seat
- bounded media queues that avoid unbounded latency growth
- game-specific resolution and refresh-rate handling
- synchronized playback for Aliens, TMNT, and Killer Instinct
- CHD-backed title support
- a Linux virtual controller with two axes and eight buttons
- runtime-owned virtual-controller input consumed by MAME
- direct Windows-seat-to-runtime controller-state transport
- simultaneous directions and buttons
- sequence rejection, timeout neutralization, and reconnect behavior
- subjectively responsive control-to-video play through low-buffer FFplay
- synchronized action and game sound during live TMNT play after applying
  wall-clock timestamps to the independent raw media inputs
- thirty-minute sequential soak across TMNT, Aliens, and Killer Instinct with
  clean cleanup, stable resources, and no audio drops
- single-session host resource measurements and a Windows decoder-only lower
  bound
- native-rate output for the exact-60-Hz TMNT profile, validated at 60.06 fps,
  with Aliens and Killer Instinct retaining their non-integer native rates

Deferred, non-blocking measurements:

- measure local and remote button-to-photon latency
- record median, 95th-percentile, and 99th-percentile results
- measure a rendered Windows player's resource use and memory plateau

**Exit achieved:** one remote seat controls a centrally hosted session,
synchronized media remains stable, disconnect behavior is safe, and repeated
live play supports proceeding with the architecture. The project owner waived
objective timing as a Phase 1C prerequisite.

## Phase 1B — Runtime Isolation

Status: **validated on the reference host**.

Already demonstrated:

- two simultaneous MAME instances
- separate session directories and media FIFOs
- independent Rust media bridges and encoders
- different game resolutions and refresh rates in parallel
- no observed media cross-talk between Aliens and TMNT
- one-command ownership of MAME and FFmpeg per session
- two simultaneously running sessions own distinct virtual input devices and
  receive different controller patterns without event-device cross-talk
- orderly shutdown of one session removes its processes and virtual controller
  while the other session continues streaming and accepting input
- manual TMNT and Killer Instinct play confirmed that each Windows input client
  controls only its assigned MAME session
- unexpected MAME and FFmpeg termination in one session produces a failed
  runtime result and cleans its remaining process, controller, input port, and
  transient media FIFOs
- the unaffected session continues streaming and accepting controller input
  through both child-failure cases
- a failed session can restart repeatedly with the same session ID and ports
  while preserving its configuration and NVRAM directories
- graceful runtime shutdown asks MAME to exit normally so autosave state and
  NVRAM are flushed before the remaining process tree is reaped
- two concurrent WWF WrestleMania sessions write separate autosave and NVRAM
  files, restore only their assigned paths, and retain isolation when either
  session stops

**Exit achieved:** two complete playable sessions operate independently and one
can stop without affecting the other. See
[the persistence isolation record](testing/TWO-SESSION-PERSISTENCE-ISOLATION.md).

## Phase 1C — Control-Plane Orchestration

Status: **complete on the reference host**.

Implemented foundation:

- runnable Rust control-plane HTTP service
- health and readiness endpoints
- `/api/v1` service boundary
- shared, serialized canonical session states
- runtime-host registration, lookup, listing, and heartbeat API (first
  in-memory, then SQLite-backed)
- runtime-host agent with capability discovery, sequenced heartbeats, retry,
  and clean shutdown
- SQLite-backed runtime-host state that survives control-plane restarts
- heartbeat expiry, offline status, and agent recovery to online
- four-title legal allowlist with installed-ROM verification
- automatic MAME runtime profiles for dimensions, native refresh, rotation,
  players, buttons, and save-state support
- SQLite-backed catalog with per-host availability and liveness
- versioned, durable session lifecycle protocol and event history
- explicit MAME runtime adapter configuration and process supervision
- transactional session allocation with collision-free ports and expiring grants
- grant-authenticated direct UDP controller input
- minimal seat catalog, request, FFplay, control, stop, and recovery workflow
- diagnosable normal-stop, launch-failure, runtime-loss, and host-loss states

**Exit achieved:** a seat can browse the test catalog, request a session,
connect to the assigned runtime, play, and return to browsing after normal
termination or runtime loss. See
[the Phase 1C validation record](testing/PHASE-1C-VALIDATION.md).

## Phase 2 — Product MVP: Shared Sessions

Status: **accepted on the reference host**.

- active-session discovery
- low-cost live previews
- explicit player-slot model
- atomic slot reservation and reconnect leases
- join an active compatible session
- spectator mode
- configurable runtime-host media/input port pools for n-seat allocation
- fixed-character and positioned cabinet profiles
- preview degradation that never blocks gameplay
- editable catalog metadata, placeholder assets, and machine-readable admin
  validation reports
- terminal browser rendering of game metadata, active sessions, player slots,
  preview status, and spectator counts

**Exit achieved:** multiple seats can discover what is happening, inspect
available positions, start or join a game, and spectate without operator
intervention. Automated smoke and Windows multi-seat manual validation passed;
see [the Phase 2 validation record](testing/PHASE-2-SHARED-SESSION-VALIDATION.md).

## Phase 3 — Four-Seat Reference Table

Status: **in progress**. The software is in place; the physical-table
checklist, a long party soak and the closeout record are not done.

- four independent seat clients — **implemented with numbered Windows
  launchers; a packaged native seat UI with keyboard and gamepad input was
  added ([ADR-0005](adr/ADR-0005-packaged-native-seat-client.md)), and the
  browser client `/play` is an alternative (see below)**
- independent and shared play — **implemented and manually validated**
- kiosk startup and recovery — **partially implemented with systemd services,
  launcher defaults, diagnostics, and stale-session cleanup**
- physical controls and audio isolation — **pending final table layout validation**
- installer/runtime-host firewall guidance derived from configured port pools —
  **implemented with `tools/phase-3-firewall-plan.sh`**
- table ergonomics and service access — **pending final table layout validation**
- soak and abuse testing — **initial manual soak accepted; longer party run still useful**

**Exit:** the reference table operates for an extended session with predictable recovery.

Initial operations guidance lives in
[Phase 3 Reference Table Operations](operations/PHASE-3-REFERENCE-TABLE.md).
Final physical observations should be recorded with
[Phase 3 Physical Table Checklist](testing/PHASE-3-PHYSICAL-CHECKLIST.md).

### Work pulled ahead of the phase plan

These were built during Phase 3, before the phases they belong to. None of
them is a Phase 3 exit criterion.

- **Browser-native media.** Runtime-host-owned WebRTC publishers stream real
  session media (VP8/Opus) to browsers, with gameplay input over the data
  channel. It is how every browser seat plays and is enabled on the reference
  host, but [ADR-0006](adr/ADR-0006-browser-native-media.md) is still
  *Proposed*; native seats keep the FFplay path.
- **One browser client, `/play` (Client V6).** The
  [client workflow](design/CLIENT-UI-WORKFLOW.md) placed touch and mobile
  clients in a future revision. `/play` has an arcade home (live games, a
  spotlight, genre aisles and a game wall), a details card that fits any
  screen, a TV focus mode driven by a gamepad, and the play screen with touch
  controls shown only on touch devices. The earlier pages `/client` and
  V2–V5, and V5's configurable attract mode, were removed on 2026-12-31
  ([ADR-0012](adr/ADR-0012-play-is-the-only-browser-client.md)); there is no
  fallback page. An iPad played on the home network; phones over cellular and
  a gamepad on a TV are not yet tried.
- **WAN tester access.** Expiring invitations, a confined TURN relay that
  starts at boot ([ADR-0009](adr/ADR-0009-turn-egress-owner-match.md),
  [ADR-0010](adr/ADR-0010-turn-boot-start.md)), and a fail-closed HTTPS edge
  are live at the public hostname, which opens `/play`. Internet (cellular)
  media acceptance has not been recorded.
- **Operator console (Phase 5).** The browser Admin/Producer console covers
  sessions, library, access, and system views, on the local network and
  through the protected edge with a separate Admin token
  ([ADR-0008](adr/ADR-0008-remote-admin-through-protected-edge.md)). Fleet
  health, remote maintenance, and role-based administration remain open.
- **Import tools (Phase 4).** Admin imports audited ROM sets with BIOS and CHD
  support, and its library editor shows every image of a game at once and
  saves reviewed TheGamesDB fields and images with the game.

## Phase 4 — Multiple Runtime Hosts and Emulators

- host capability scheduling
- Windows runtime-host support where justified
- emulator-adapter interface stabilization
- additional emulator adapters
- package validation and import tools (audited ROM import exists; see above)
- storage and save policies

## Phase 5 — Arcade Operations

- operator dashboard (local Admin/Producer console exists; see above)
- fleet health and remote maintenance
- role-based administration
- package rollout and rollback
- telemetry retention
- commercial deployment hardening
