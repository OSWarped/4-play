# 4-Play

4-Play is a distributed arcade platform for social, cooperative, competitive, and independent retro gaming.

The flagship experience is a four-seat arcade table. Each seat can browse and launch a game independently, join an active multiplayer session in a selected player position, or spectate gameplay already happening elsewhere in the arcade.

The table is the reference implementation. The reusable product is the platform that coordinates game discovery, emulator runtimes, player slots, input routing, live session previews, streaming, health, and recovery.

## Current status

4-Play has completed its reference-host remote-play, runtime-isolation,
control-plane orchestration (Phase 1C), and shared-session (Phase 2)
milestones. Phase 3, the four-seat reference table, is in progress. See
[STATUS](docs/STATUS.md) for detail and [TODO](docs/TODO.md) for the backlog.

Validated capabilities include:

- one-command launch of a headless MAME session from the Rust session runtime
- per-session working, configuration, NVRAM, state, snapshot, and diff directories
- raw video and raw PCM audio emitted directly by the custom MAME build
- concurrent Rust readers for MAME video and audio FIFOs
- bounded media queues that prefer dropping stale video over accumulating latency
- one FFmpeg encoder process per session
- live H.264/AAC delivery over UDP MPEG-TS to a remote Windows seat
- synchronized audio and video for Aliens, TMNT, and Killer Instinct
- correct handling of game-specific resolution and refresh rate
- simultaneous independent MAME sessions
- CHD-backed game launch and streaming
- automatic MAME and encoder lifecycle ownership by the runtime
- clean Ctrl+C termination without orphaned MAME or FFmpeg processes
- creation of a Linux virtual game controller through `/dev/uinput`
- verified virtual axes and buttons through the Linux joystick subsystem
- automatic discovery of verified MAME metadata and runtime profiles
- durable session allocation, lifecycle events, and expiring connection grants
- runtime-host registration, liveness, process supervision, and failure reporting
- a seat workflow that browses, requests, launches media, authenticates input,
  stops, and returns to browsing
- shared sessions: active-session discovery, player slots with reconnect
  leases, joining a selected position, spectating, and still previews

Built since Phase 2 and still being validated:

- a packaged native seat client with keyboard and gamepad input
- browser seats at `/play` that receive session media over WebRTC and send
  input over its data channel, with touch, keyboard and gamepad play on
  desktops, tablets, phones and TVs
- a browser Admin/Producer console for sessions, the game library, imports,
  artwork, metadata, and tester access
- invitation-gated WAN tester access behind a protected HTTPS edge, live at
  the public hostname but not yet accepted for internet (cellular) play

The technical-feasibility milestone remains distinct from the product MVP:

- **Technical feasibility:** prove that a thin seat can control centrally hosted MAME with practical latency, strict session isolation, and predictable recovery.
- **Product MVP:** prove the social experience by allowing multiple seats to discover, preview, start, join, select positions in, and spectate active sessions.

A working remote media stream is necessary, but it is not by itself the 4-Play product MVP.

## Current runtime path

Native seats use the FFmpeg path:

```text
Headless MAME
  ├─ raw video FIFO
  └─ raw PCM audio FIFO
          ↓
Rust session runtime
  ├─ concurrent media readers
  ├─ bounded low-latency queues
  ├─ session metrics
  ├─ MAME process ownership
  └─ FFmpeg process ownership
          ↓
FFmpeg
  ├─ H.264 video
  ├─ AAC audio
  └─ MPEG-TS over UDP
          ↓
Remote seat player
```

The validated input path is:

```text
Windows seat client
  → grant-authenticated state-oriented UDP input
  → Rust session runtime
  → session-owned /dev/uinput controller
  → MAME
```

Browser seats, enabled with `FOURPLAY_WEBRTC_SESSION_PUBLISHERS`, use a
per-session publisher that reads the same raw FIFOs:

```text
Headless MAME raw FIFOs
  → GStreamer WebRTC publisher (one per session, supervised by the runtime host)
  → VP8 video + Opus audio
  → browser seat
browser data-channel input
  → publisher → grant-authenticated UDP input → Rust session runtime
```

The control plane serves browser clients and the Admin/Producer console:

```text
http://<control-plane-host>:8080/admin                 Admin/Producer console
http://<control-plane-host>:8080/play                  browser client (Client V6)
```

The Admin console asks for the seat bearer token. Its Overview, Sessions,
Library, Access, and System views cover health, runtime hosts, sessions and
spectating, game metadata and artwork, ROM and metadata imports, and tester
invitations. `/play` is the only browser client, and the public site root
opens it. The earlier pages (`/client`, `/client-v2` to `/client-v5`,
`/webrtc-test`) were removed on 2026-12-31 and redirect to `/play`
(ADR-0012). `/play` still awaits validation on physical devices.

The next milestones are `/play` acceptance on physical devices and Phase 3
closeout: final physical-table observations and a longer family/party run.

## Product principles

- Social discovery matters more than presenting a giant ROM list.
- Seats are stateless with respect to authoritative emulator and game state, but may render UI, decode media, read controls, cache assets, and recover connections locally.
- The control plane and real-time data plane remain separate concerns.
- Game-specific player positions and cabinet behavior must be preserved.
- The system should fail visibly, recover predictably, and remain playable at the end of every major phase.
- ROMs, BIOS files, CHDs, saves, and copyrighted game media do not belong in this repository.

## Repository map

- `runtime/session-runtime/` — Rust session runtime, MAME lifecycle, media bridge, and encoder integration
- `runtime/host-agent/` — runtime-host agent: capability discovery, registration, heartbeats, session and WebRTC publisher supervision
- `control-plane/server/` — HTTP control-plane service; `static/` holds the Admin console and browser seat clients
- `clients/seat-client-core/` — shared seat client configuration, actions, and runtime plans
- `clients/seat-client-native/` — packaged native seat client and its UI
- `clients/seat-client-runtime/` — seat-side media and input command-line runner
- `clients/seat-input/` — Windows development client for state-based keyboard input
- `shared/control-protocol/` — versioned control-plane messages and lifecycle states
- `shared/input-protocol/` — versioned seat-to-runtime controller-state packets
- `tools/uinput-test/` — development validation for runtime-created Linux virtual controllers
- `tools/catalog-admin/` — command-line catalog metadata and asset administration
- `tools/input-inject/` — development tool that sends held controller input to a session
- `catalog/` — the reference test catalog read by the runtime host
- `deploy/` — systemd units, nginx edge configuration, Windows launchers, and MAME patches
- `docs/requirements/` — product and quality requirements
- `docs/architecture/` — system boundaries, components, and validated data flows
- `docs/experiments/` — experiment records and evidence
- `docs/adr/` — accepted and proposed architectural decisions
- `clients/` — seat clients (browser clients live in `control-plane/server/static/`)
- `shared/` — shared schemas, protocol definitions, and domain types
- `tools/` — development, validation, packaging, and administration tools
- `examples/` — legal sample manifests and synthetic fixtures
- `assets/` — project-owned branding and documentation assets

## Development phases

### Phase 1A — Remote-play feasibility

Media transport, runtime-owned controllers, and direct remote seat input are
validated. The architecture is accepted for Phase 1C; objective timing and the
rendered-player resource soak are deferred rather than blocking.

### Phase 1B — Runtime isolation

Complete on the reference host. Media, controller, process, abnormal
child-failure, save-state, and NVRAM isolation have all been demonstrated with
two concurrent sessions.

### Phase 1C — Control-plane orchestration

A minimal catalog, runtime registration, session allocation, connection grants,
lifecycle state, automatic runtime supervision, authenticated seat launch, and
recovery to browsing are complete on the reference host.

### Phase 2 — Shared sessions

Accepted on the reference host. Seats can discover active sessions, preview
them, join a selected player position, reconnect within a lease, and spectate.

### Phase 3 — Four-seat reference table

In progress. Four seat launchers, systemd services, diagnostics, firewall
planning, and an initial soak are in place; final physical-table observations
and a longer party run remain.

See [the roadmap](docs/ROADMAP.md), [status](docs/STATUS.md), [security](SECURITY.md), [requirements](docs/requirements/REQUIREMENTS.md), [architecture](docs/architecture/ARCHITECTURE.md), and [runtime validation record](docs/experiments/SESSION_RUNTIME_VALIDATION.md).
