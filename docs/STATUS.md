# Current Implementation Status

Last updated: 2026-12-31

Work through 2026-10-09 is itemized under *Working now* and *Phase 2
accepted*. Later work is summarized under *Since 2026-10-09*, with links to
the dated validation records. The active backlog is [TODO.md](TODO.md);
the checkout-specific state, including what is deployed on the reference host,
is in [HANDOFF.md](HANDOFF.md). Some Phase 2 lines below name pages that have
since been removed (`/webrtc-test`, the V2–V5 clients); they are kept as
history.

## Working now

- Cargo workspace builds successfully
- Rust session runtime prepares isolated session resources
- Rust launches and owns FFmpeg
- Rust launches and owns headless MAME
- MAME emits raw BGR0 video and raw PCM audio
- Rust bridges both media streams concurrently
- bounded queues prevent unbounded media buffering
- FFmpeg sends H.264/AAC over UDP MPEG-TS
- Windows VLC receives the live stream
- audio/video synchronization is validated across multiple titles
- CHD-backed MAME content is validated
- two media sessions can run simultaneously
- SIGINT and SIGTERM request orderly runtime shutdown; MAME and FFmpeg are
  killed when necessary and reaped before the runtime exits
- Rust can create and drive a Linux virtual controller
- MAME consumes a runtime-owned virtual controller
- the Windows `seat-input` client sends complete controller-state snapshots over UDP
- real key-down/key-up, diagonals, movement plus action, and simultaneous buttons work
- sequence checks discard stale input packets
- a 250 ms input timeout neutralizes controls and permits reconnection
- low-buffer FFplay playback provides subjectively excellent control-to-video response
- runtime metrics traced the game-only audio lag to unequal independent bridge
  drops: 254 video frames versus 179 20 ms audio blocks produced approximately
  650 ms of relative timeline skew
- the runtime preserves real elapsed time with wall-clock input
  timestamps when its bounded low-latency queues discard stale media
- live TMNT gameplay validated the result subjectively: controls remained tight
  and game sound was synchronized with visible action
- a thirty-minute sequential TMNT/Aliens/Killer Instinct soak completed with
  exit status 0, clean child-process cleanup, stable resources, empty final
  queues, and no audio drops for all three sessions
- host resource use is recorded from sixty samples per process per game; a
  Windows decoder-only benchmark establishes a low client resource floor
- a 90 kHz raw-video timestamp clock plus native-rate filtering preserves
  wall-clock synchronization while presenting exact-60-Hz TMNT at 60.06 fps
- one-minute TMNT, Aliens, and Killer Instinct regression sessions encoded
  essentially one frame for every captured frame at each configured native rate
- an automated two-session isolation harness proved distinct media endpoints,
  streams, processes, virtual controllers, and UDP input routes
- orderly termination of one concurrent session left the other session's
  stream and controller input operating normally
- virtual controllers now have session-specific identities, and each MAME
  process explicitly loads a generated profile that maps only its assigned
  device to `JOYCODE_1`
- manual TMNT and Killer Instinct play confirmed end-to-end controller
  isolation between two simultaneous sessions
- abnormal MAME and FFmpeg child failures terminate only the owning runtime,
  return a failure status, and clean the remaining child, virtual controller,
  input port, and transient media FIFOs
- a second session continues streaming and accepting input while its peer
  fails, and the failed session can restart on the same ID and ports
- normal runtime shutdown requests a graceful MAME exit and can flush MAME
  autosave state before child-process cleanup
- a 39-assertion concurrent persistence test proved distinct save-state and
  NVRAM files, session-specific restore paths, and shutdown isolation
- Phase 1B runtime isolation is complete on the reference host
- Phase 1A is accepted for orchestration with objective timing and the
  rendered-player resource soak explicitly deferred
- a runnable Phase 1C control-plane service exposes health, readiness, and a
  versioned `/api/v1` boundary
- shared control-plane types define canonical lifecycle states and runtime-host
  capability, registration, heartbeat, and status payloads
- the control plane accepts idempotent host registration and heartbeats and
  rejects stale or conflicting heartbeat sequences
- the runtime-host agent discovers CPU, memory, supported H.264 encoders, and
  the MAME adapter, then registers and sends recurring sequenced heartbeats
- a 15-assertion live Debian test validated registration, capability reporting,
  heartbeat progression, graceful shutdown, and listener cleanup
- SQLite preserves runtime-host identity and heartbeat sequence across a real
  control-plane restart
- heartbeat expiry marks a host offline, and agent restart resumes its sequence
  and returns the host online
- the runtime agent verifies the four-title legal allowlist with MAME and
  publishes automatically discovered native runtime profiles
- the SQLite catalog exposes Aliens, Killer Instinct, TMNT, and WWF
  WrestleMania with per-host online/offline availability
- SQLite transactionally allocates sessions to online compatible hosts and
  reserves non-overlapping media/input ports
- time-limited connection grants carry the assigned host and ports; their
  128-bit token is enforced by the session-specific UDP input endpoint
- runtime hosts poll versioned assignments, launch the configured
  `session-runtime`, and report requested through active lifecycle transitions
- the agent supervises normal stops and unexpected MAME exits without stale
  PIDs or orphaned runtime children
- host heartbeat expiry moves its nonterminal sessions to `runtime_lost`
- the seat client browses the catalog, requests a game, launches FFplay,
  sends authenticated controls, stops the session, and returns to browsing
- a 32-assertion isolated real-MAME smoke test proves authenticated control,
  normal termination,
  injected runtime loss, recovery to browsing, and the complete seat workflow
- Phase 1C control-plane orchestration is complete on the reference host

## Phase 2 accepted

- Phase 2 shared-session discovery and player-slot modeling passed automated
  and manual validation on the reference host
- session responses expose explicit player slots derived from each game's
  maximum player count
- the seat client lists active sessions and occupied/open slots while browsing
- the seat client discovers active sessions through a seat-safe summary API
  that omits per-player connection grants and reports preview availability
- the control plane supports atomic, lease-based reservation, connection,
  disconnection, reconnection, and release of player slots in ready/active
  sessions
- joined seats route gameplay input to their assigned player number
- same-PC development joins default to input-only to avoid local media-port
  binding conflicts; `--joined-media` exists for separate display/host
  experiments
- the development client exposes media-only spectator selection for active
  sessions without claiming a player slot
- the control plane can allocate distinct spectator media-port grants for
  active sessions and exposes those ports to the runtime host assignment feed;
- session-runtime can launch FFmpeg with primary plus spectator UDP outputs
  when those grants are present before the process starts
- running sessions can pick up newly granted spectator media ports through the
  runtime host's refreshed spectator port file and session-runtime's Rust
  MPEG-TS fan-out loop
- control-plane media and input UDP port pools are configurable for n-seat
  development and deployment; session allocation also avoids active spectator
  media ports when launching new games
- game catalog entries now carry editable presentation metadata for an admin
  module, including descriptions, artwork/marquee/screenshot/logo paths,
  manufacturer/year/genre, control notes, and player-count overrides
- `catalog-admin` provides an interim command-line admin module for listing
  games, showing metadata, updating metadata, and importing/exporting metadata
  backups through the control-plane API
- `catalog-admin report` gives operators a read-only completeness summary for
  cabinet-browser presentation metadata and player-slot labels; `--json`
  exposes the report in a stable machine-readable shape for validation and
  future admin UI work
- `catalog-admin validate-assets` checks metadata artwork, marquee,
  screenshot, and logo paths against the configured local asset endpoint; `--json`
  returns per-asset validation results for automation and future admin UI work
- `catalog-admin seed-placeholders` can initialize the local asset cache with
  copyright-safe SVG placeholders and optional metadata links using the
  `media/<game-id>/` convention
- `catalog-admin seed-known-metadata` can populate conservative presentation
  defaults and player-slot labels for the current reference catalog while
  preserving manual admin edits by default
- the seat client browsing list now uses editable metadata for stable
  presentation order, genre/year/manufacturer/player details, and media badges
- the control plane can serve a safe read-only local artwork/media cache from
  `FOURPLAY_ASSET_ROOT` through authenticated asset URLs
- player slots now carry presentation metadata for labels, positions,
  character hints, and optional artwork paths; new sessions default to
  `Player N` / `PN` labels and the seat browser displays those labels
- game metadata can define per-player slot labels/positions/characters/artwork,
  and `catalog-admin set-slot` edits those fields through the metadata API
- active-session summaries can expose live still preview paths, catalog artwork
  fallback preview paths, and distinguish `still_available`,
  `stale_available`, `artwork_available`, `spectator_available`, and
  `unavailable`
- `session-runtime` can write periodic low-cost BMP still previews from the
  existing raw video bridge; `runtime-host-agent` passes per-session preview
  paths and interval configuration, then reports generated preview asset paths
  back to the control plane
- operators can disable runtime still preview generation with
  `FOURPLAY_PREVIEW_ENABLED=0`, and the control plane marks old still previews
  stale after `FOURPLAY_PREVIEW_STALE_MS`
- `tools/phase-2-shared-session-smoke.sh` provides a repeatable isolated
  shared-session smoke harness for start, join, reconnect, spectate, previews,
  and clean stop
- the terminal seat browser now shows active-session preview asset paths,
  authenticated asset URLs, and preview update timestamps when the control
  plane provides them; preview timestamps render as human-readable ages for
  manual testing
- available-game listings now expose the selected primary image asset and
  authenticated asset URL when catalog metadata includes media paths
- available-game listings now also show compact description and control-note
  summaries from editable catalog metadata
- `seat-input --list-only` renders the current active-session and game browser
  once, then exits for automated validation and kiosk diagnostics
- Windows manual validation confirmed seat 1 start, seat 2 join, independent
  player controls, active-session browser rendering, spectator mode, and normal
  browsing recovery after stop
- Phase 3 reference-table work has begun with initial operations guidance,
  systemd unit templates, a shared server environment template, four Windows
  seat launchers, and a Linux diagnostics script
- the Linux reference server can run the control plane and runtime host as
  systemd services; the service-managed runtime host publishes the curated
  reference catalog and accepts heartbeats
- the reference catalog has been curated to one preferred visible variant per
  title using a US-first, World-second selection rule
- Phase 3 now includes stale-session cleanup, strict systemd smoke validation,
  generated firewall guidance from the configured port pools, and environment
  configurable Windows launchers for four seats
- the current reference catalog publishes 14 launchable games with complete
  presentation metadata and placeholder assets; strict server smoke currently
  passes with 15 checks, 0 warnings, and 0 failures
- Phase 3 Windows launchers were manually validated for the four-seat
  start/join/spectate flow on the reference setup; see
  `docs/testing/PHASE-3-REFERENCE-TABLE-VALIDATION.md`
- Phase 3 soak support now includes `tools/phase-3-soak-monitor.sh`, which
  captures periodic API, process, listener, diagnostics, cleanup, and strict
  smoke artifacts during a manual extended play session
- a Phase 3 manual soak validation completed with 19 monitor samples, the
  reference host online throughout, one active session observed, no
  sample/diagnostic errors, clean cleanup, and final strict smoke passing with
  15 checks
- the browser-native WebRTC spike passed generated VP8 video and Opus audio
  tests in `/webrtc-test`, first directly to the standalone publisher and then
  through an authenticated control-plane experimental proxy
- the proxied spike requires `FOURPLAY_WEBRTC_BROWSER_HOST_IP=192.168.20.10` on
  the reference setup so browser `.local` ICE candidates are rewritten to the
  Windows seat IP instead of the control-plane proxy's `127.0.0.1`
- the session signaling endpoint
  `POST /api/v1/sessions/{session_id}/webrtc/offer` now proxies to the session's
  runtime-host publisher when `FOURPLAY_WEBRTC_SESSION_PUBLISHER_URL_TEMPLATE`
  is configured, and returns `503 webrtc_session_publisher_unavailable`
  otherwise (see *Since 2026-10-09*)

## Since 2026-10-09

### Browser-native session media

- the runtime host supervises one WebRTC publisher per session
  (`tools/webrtc-gst-raw-session-publisher.py`, enabled with
  `FOURPLAY_WEBRTC_SESSION_PUBLISHERS`), which reads the session's raw MAME
  FIFOs and sends VP8 video and Opus audio through GStreamer `webrtcbin`
- browser players send authorized controller input over the WebRTC data
  channel; the publisher relays it into the runtime's authenticated UDP input
  under a short control-plane input lease
- concurrent browser players and spectator peers are isolated; ICE UDP ports
  are bounded, with generated firewall plans; media recovery, bounded
  receiver diagnostics, and a repeatable resource/reconnect soak exist
- per-game streaming performance controls, VAAPI H.264 offload for the native
  path, and constrained-WAN tuning were added for demanding titles
- records: [browser media](testing/WEBRTC-BROWSER-MEDIA-VALIDATION.md),
  [browser input](testing/WEBRTC-BROWSER-INPUT.md),
  [multi-peer](testing/WEBRTC-MULTI-PEER.md),
  [bounded UDP](testing/WEBRTC-BOUNDED-UDP.md),
  [automated soak](testing/WEBRTC-AUTOMATED-SOAK.md);
  decision: [ADR-0006](adr/ADR-0006-browser-native-media.md)

### Seats

- a packaged native seat client with keyboard and gamepad forwarding and
  Windows launchers was chosen for version one
  ([ADR-0005](adr/ADR-0005-packaged-native-seat-client.md),
  [validation](testing/NATIVE-SEAT-UI-VALIDATION.md))
- browser clients V2 to V5 were built in turn (cover flow, screenshot
  gallery, a minimal catalog, and landscape touch controls with an idle
  attract mode; records under `docs/testing/CLIENT-V*`), then replaced
- `/play` (Client V6, [design](design/CLIENT-V6.md)) is the only browser
  client since 2026-12-31
  ([ADR-0012](adr/ADR-0012-play-is-the-only-browser-client.md)); the old
  addresses redirect to it with their game, seat and TV mode. It has:
  - an arcade home: live games first, a spotlight, genre aisles, a game wall,
    search, sorting and recent play counts
    ([ADR-0011](adr/ADR-0011-catalog-recent-session-counts.md));
  - a details card that fits any screen without scrolling to its buttons;
  - focus mode for TVs and venue seats (`?mode=tv`, `?seat=` or the first
    gamepad press), with D-pad navigation and a letter picker;
  - the play screen: start, join, rejoin and watch on the page, a menu bar,
    a trouble banner, a portrait prompt, statistics only with `?debug=1`, and
    an idle attract walk of the game wall after a fixed 25 seconds;
  - touch controls only on touch-first devices (or after the first touch)
- multi-touch, game-specific touch controls and suppression of browser
  gestures during gameplay ([record](testing/MOBILE-TOUCH-CONTROLS.md))
- an explicit leave releases the seat's claim and stops a game nobody is left in
- browser players hold a presence lease; the control plane reconciles
  abandoned, stuck and unacknowledged sessions itself, and the reconnect grace
  is configurable
  ([ADR-0007](adr/ADR-0007-session-reconciliation-and-presence-leases.md));
  native seats send no presence heartbeat yet

### WAN tester access

- private, expiring tester invitations gate browser admission
  ([record](testing/WAN-TESTER-ACCESS.md)); admitted browsers get per-viewer ICE
  and credential refresh
- a patched, privately installed coturn relay was validated under systemd
  confinement and commissioned host-only behind an ingress guard, with
  application secrets delivered as systemd credentials
  ([record](testing/WAN-BROWSER-ACCESS.md))
- a fail-closed HTTPS edge was staged, then activated with rollback; it
  publishes the invitation-gated `/play` routes and the Admin page with only
  the API routes Admin calls, and blocks runtime routes
  ([runbook](operations/WAN-PROTECTED-EDGE-ACTIVATION.md)).
  The public site root opens `/play`.
- Admin is reachable through the edge only with a separate Admin token
  ([ADR-0008](adr/ADR-0008-remote-admin-through-protected-edge.md))
- the TURN egress policy matches the relay user positively, after the first
  policy stalled host-wide TCP ([ADR-0009](adr/ADR-0009-turn-egress-owner-match.md)),
  and the guarded relay starts at boot through its commissioning checks
  ([ADR-0010](adr/ADR-0010-turn-boot-start.md)); the full local edge check
  passed on 2026-12-27
- browser seats outside the LAN networks are capped to a 256-pixel-wide
  stream; an iPad on such a network played Mortal Kombat at full speed on
  2026-12-31. There is still no recorded acceptance of internet (cellular)
  media.

### Admin/Producer console

- the embedded `/admin` console replaced the interim `catalog-admin` workflow
  for routine use. Its Overview, Sessions, Library, Access, and System views
  cover:
  - sessions: spectator grants, stop and stale-session cleanup, notes, and
    summary export;
  - library: metadata and player-slot editing; an image board showing the
    screenshot, artwork, marquee and logo at once, each with upload, remove
    and undo ([record](testing/ADMIN-ARTWORK-UPLOAD.md)); TheGamesDB search
    whose ticked fields and chosen images are saved with the game
    ([record](testing/THEGAMESDB-METADATA.md)); audited ROM
    imports with BIOS and CHD support ([record](testing/ADMIN-GAME-IMPORT.md)),
    and safe game deletion;
  - access: revocable tester invitations with lifetimes from 24 hours to one
    year, or never expiring, and a per-invitation browser-enrollment limit
- browser clients receive cached artwork thumbnails, and catalog logos load
  with bounded concurrency

### Runtime and catalog

- opt-in acknowledgment of non-critical MAME warnings in raw sessions, audited
  exceptions for specific undumped chips, stabilized raw video geometry, and an
  automated first-boot reset for NARC

## Known problems

- large-frame games run below full speed for LAN browser seats on the
  reference host (2026-12-31: Kid Niki at 384×256 ran at 70%, Mortal Kombat
  at 400×254 at 81%, with the audio clock reanchored hundreds of times);
  games at 320×224 or smaller ran at full speed. The session runtime's
  media reader was stalling MAME; the fix is tested on the reference host but
  not yet deployed. Until then a per-game stream size in Admin is the
  workaround
- `/play`'s attract idle period is fixed at 25 seconds, so the requirement
  for a configurable one is not met; native seats have no attract mode
- the upload check accepts a BMP file renamed to `.gif`
- the `/api/v1` routes have no roles: either the seat or the runtime-host
  token is accepted everywhere ([SECURITY](../SECURITY.md))

## In progress

- `/play` acceptance on physical devices: a phone over cellular through the
  public edge, a gamepad on a TV, iOS and Android back navigation, and
  rejoining; there is no fallback browser client
- Phase 3 closeout: physical-table observations, a longer family/party soak,
  and the closeout record
- WAN acceptance: recorded internet (cellular) media and remote Admin use

## Not started

- lower-bitrate preview streams distinct from full-quality spectator media
- a push channel (WebSocket or server-sent events); seats, Admin, and host
  agents currently poll
- a registry of seats, draining or disabling a runtime host from Admin, and
  latency/reliability telemetry review
- a presence heartbeat for native seats (ADR-0007)
- button-to-photon latency measurements (deferred since Phase 1A)
- additional runtime hosts and emulators (Roadmap Phase 4)

## Next milestone

Accept `/play` on physical devices, then close Phase 3: record the final
physical-table observations (control ergonomics, audio isolation, and recovery
behavior during longer family/party use) with
`docs/testing/PHASE-3-PHYSICAL-CHECKLIST.md`, and mark the phase complete with
`docs/testing/PHASE-3-CLOSEOUT-TEMPLATE.md`. The packaged native seat is the
accepted version-one client (ADR-0005). Browser seats play over WebRTC while
ADR-0006 remains *Proposed*; accepting it is the project owner's decision.
