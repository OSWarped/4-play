# 4-Play Architecture

## Architectural thesis

4-Play uses a **central control plane** plus one or more **runtime hosts**.

Seats are thin clients from a product perspective: they do not own emulator state. The control plane coordinates sessions, while latency-sensitive controller input, video, and audio travel directly between a seat and its assigned runtime host whenever practical.

This preserves the terminal model without forcing every frame through the central API server.

## Major components

### Control-plane server

Responsibilities:

- device identity and registration
- game catalog and package metadata
- seat presence and capabilities
- session creation and lifecycle state
- player-slot reservation
- runtime-host selection
- authorization and short-lived connection grants
- active-session discovery
- operator APIs
- durable configuration and audit events

The control plane does not process normal controller packets or transcode every gameplay frame.

Status: implemented in `control-plane/server` (Rust, Axum, SQLite). It serves
the versioned `/api/v1` API, runtime-host registration and heartbeat liveness,
the host-discovered game catalog with curated metadata, transactional session
allocation (host, media/input ports, input token, player slots), lifecycle
state and events, slot reservation and spectator grants, WebRTC signaling
proxied to the runtime host's publisher, browser-seat enrollment (LAN and
invitation-gated WAN), and the embedded Admin and browser-client assets.

### Runtime host agent and session runtime

Responsibilities:

- report CPU, GPU, encoder, controller, and storage capabilities
- validate and stage approved game packages
- create session-specific working directories
- create isolated virtual controllers
- launch and supervise emulator processes
- expose session media and input endpoints
- publish health and session events
- tear down processes and temporary resources

The first deployment may place the control plane and runtime host agent on one Linux machine. They remain separate logical components so additional Linux or Windows runtime hosts can be added later.

Status: implemented in `runtime/host-agent` and `runtime/session-runtime`
(Linux-only). The agent reports capabilities, publishes the allowlisted
catalog, maintains sequenced heartbeats, polls its session assignments,
launches one `session-runtime` (and, when enabled, one WebRTC publisher) per
session with server-built arguments, reports lifecycle facts, and stops any
process that is no longer assigned.

### Session runtime and media paths

Every session starts the same way, and media then leaves the runtime host by
one of two paths:

```text
Rust session runtime
  ├─ prepares session directories and FIFOs
  ├─ starts concurrent media readers and writers
  └─ launches headless MAME

Headless MAME
  ├─ raw BGR0 video FIFO
  └─ raw 48 kHz stereo S16LE audio FIFO
          ↓
Rust media bridge
  ├─ complete video-frame reads, 20 ms audio-block reads
  ├─ bounded video and audio queues, queue and timing metrics
  └─ periodic still-preview frames
          ↓                                   ↓
Native seat path                      Browser path (opt-in per host)
FFmpeg                                WebRTC publisher (Python, GStreamer)
  ├─ H.264: h264_vaapi when the         ├─ reads per-session raw FIFOs
  │  VAAPI probe passes, else libx264   ├─ VP8 video, Opus audio
  ├─ AAC audio                          ├─ webrtcbin, one bounded pipeline
  └─ MPEG-TS over UDP                   │  per browser peer
          ↓                             └─ input data channel → runtime's
Native seat (FFplay)                       authenticated UDP input
                                                ↓
                                        Browser <video>
```

The browser path is enabled with `FOURPLAY_WEBRTC_SESSION_PUBLISHERS` on the
runtime host; the agent launches `tools/webrtc-gst-raw-session-publisher.py`
for each session, and the control plane proxies signaling to it
(see [ADR-0006](../adr/ADR-0006-browser-native-media.md) and
[WebRTC control-plane signaling](../design/WEBRTC-CONTROL-PLANE-SIGNALING.md)).

Both paths avoid desktop, window, or screen capture. MAME emits media directly through custom raw-output options.

The validated runtime owns both MAME and FFmpeg. A one-command session launch has been demonstrated. Ctrl+C terminated the parent runtime and the observed child processes without leaving MAME or FFmpeg running.

### Earlier local KMSDRM validation

Before direct raw media output was established, the Linux host successfully launched MAME without X11 by using SDL's KMSDRM video backend:

```text
runtime or SSH shell
  → MAME
  → SDL
  → KMSDRM / DRM/KMS
  → GPU and local display
```

That experiment remains useful evidence that X11, a desktop environment, a window manager, and a graphical terminal are not required. It is not the current remote media path.

See [MAME KMSDRM Runtime Validation](../experiments/MAME_KMSDRM_VALIDATION.md).

### Game-specific media metadata

Raw video contains no self-describing frame boundary or refresh metadata. The runtime must know the correct width, height, pixel format, and refresh rate for each game.

Validated examples:

| Game | Resolution | Refresh rate |
| --- | --- | --- |
| Aliens | 288×224 | 59.185606 Hz |
| TMNT | 320×224 | 60.000000 Hz |
| Killer Instinct | 320×240 | 58.981183 Hz |

Encoding TMNT at the Aliens refresh rate caused video duration to be stretched and audio to appear ahead. Re-encoding at TMNT's actual 60 Hz refresh restored synchronization. Therefore, refresh rate is game metadata and must not be represented as one shared default.

The development runtime CLI still accepts width, height, and refresh rate
explicitly. The Phase 1C runtime agent now verifies allowlisted ROMs and derives
these values from MAME XML before publishing per-host runtime profiles to the
control-plane catalog. Session allocation uses those profiles; clients never
supply resolution, refresh rate, paths, or emulator arguments.

### Concurrent-session validation

Two independent MAME sessions have run simultaneously with:

- separate working directories
- separate video and audio FIFOs
- separate Rust bridges
- separate encoders and UDP destinations
- different resolutions and refresh rates

Aliens and TMNT maintained independent media output. Subsequent automated and
manual tests also demonstrated separate virtual controllers, no input leakage,
independent child-failure cleanup, and isolated save-state/NVRAM restoration.
Together these results complete Phase 1B isolation on the reference host.

### Virtual controllers

A development tool at `tools/uinput-test` creates a Linux virtual controller through `/dev/uinput`.

Validated controller shape:

- two absolute axes: X and Y
- eight buttons
- Linux event-device handler
- Linux joystick handler

The controller is integrated into `session-runtime`, consumed by MAME, and
isolated across simultaneous sessions.

Production runtime processes should use a dedicated service account with narrowly controlled access to required render, audio, and input devices. Membership in the Linux `input` group and a development udev rule are acceptable for current validation but require security review before deployment.

### Seat client

Responsibilities:

- attract mode
- catalog browsing
- active-session browsing
- live preview display
- player-slot selection
- game controls and operator-safe escape actions
- direct real-time connection to the assigned runtime host
- graceful handling of reconnect, host loss, and session termination

Status: two seat families exist.

- Native and terminal seats (`clients/seat-client-*`): browse the catalog,
  start, join, or spectate sessions, play media in FFplay, send
  grant-authenticated controller state over UDP directly to the runtime, and
  return to browsing on stop or terminal state.
- Browser seats (`/play`, Client V6): the same flows over WebRTC, with
  keyboard, gamepad, and touch input over the data channel, enrolled per LAN
  network or by WAN tester invitation. It is the only browser client and the
  one the public edge opens at its root; the earlier pages (`/client`,
  `/client-v2` to `/client-v5`) were removed and redirect to it (ADR-0012).

Player slots, join, spectating, reconnect grace, and preview cards are
implemented (Phase 2). `/play` has an idle attract mode that walks the
game wall, with a fixed idle period; V5's configurable attract and its Admin
settings were removed with V5 (ADR-0012). The native seats have none.

### Operator client

Responsibilities:

- view seat and host health
- inspect active sessions
- drain or disable a runtime host
- terminate an unhealthy session
- manage approved game packages
- review latency and reliability telemetry

Status: implemented as the embedded Admin/Producer console at `/admin`, with
Overview, Sessions, Library, Access, and System views: session inspection,
notes, spectating, and stop; stale-session cleanup; catalog metadata,
artwork upload, TheGamesDB lookup, game import and deletion; and tester
invitations. Draining or disabling a runtime host and latency/reliability
telemetry review are not implemented. See
[Admin/Producer UI](../design/ADMIN-PRODUCER-UI.md).

## Control plane and data plane

### Control plane

Reliable request/response and event delivery handles device registration, catalog queries, session creation, slot reservations, lifecycle changes, operator actions, and connection negotiation. It is currently plain HTTP request/response: seats, the Admin console, and host agents poll; there is no WebSocket or server-sent-event channel yet.

### Real-time data plane

Direct seat-to-runtime communication handles controller state, video, audio, and stream timing feedback.

Native seats receive unicast UDP MPEG-TS carrying H.264 and AAC. Browser seats receive WebRTC (VP8 and Opus) from the runtime host's publisher, directly or through TURN for WAN testers. Neither is yet a permanent product standard.

The current input transport uses state-oriented controller packets rather than
isolated key-down and key-up events. Sequence rejection, simultaneous input,
disconnect neutralization, and reconnection have been validated over UDP on the
reference network. Browser input travels over the WebRTC data channel and is
relayed by the publisher into the same authenticated UDP input, under a
short input lease the control plane authorizes.

## Session lifecycle

Canonical product states:

1. `requested`
2. `allocating`
3. `starting`
4. `ready`
5. `active`
6. `stopping`
7. `stopped`

Failure states include `allocation_failed`, `launch_failed`, `runtime_lost`, `unhealthy`, and `terminated`.

The control plane owns durable canonical state and lifecycle events while the
runtime host reports process facts. Allocation, state reports, and stop requests
are idempotent; invalid transitions and conflicting retries are rejected.
Heartbeat loss moves nonterminal sessions to `runtime_lost`.

## Player slots

A session exposes logical player slots defined by its game package. A slot may represent a generic player number, fixed cabinet position, fixed character, team side, or spectator access.

Slot reservations are leases. A disconnected seat receives a reconnect grace period before its slot becomes available.

## Live previews

Active sessions publish a low-cost preview stream or periodic preview frames. Preview availability must never block gameplay or require one full-quality encoder per browsing seat.

Evaluation order:

1. reuse one encoded session stream with low-rate subscribers
2. provide a low-bitrate simulcast layer
3. produce periodic JPEG or WebP frames
4. fall back to package artwork

Current implementation: the runtime samples its raw video bridge and
periodically writes a still frame (BMP) per session, without a second gameplay
encoder. Session summaries report it as available or stale, and clients fall
back to artwork. See [Live previews](../design/LIVE-PREVIEWS.md).

## Deployment stages

### Phase 1

One Linux machine may run the control-plane server, database, runtime host agent, MAME, and capture/encoding processes. A seat client runs on separate hardware.

### Network exposure

LAN seats reach the control plane directly. Internet testers reach it only
through the reference nginx TLS edge, which publishes invitation-gated browser
client routes and a scoped client API facade rather than the raw API. Runtime
hosts, signaling internals, and legacy UDP media/input stay private. See
[WAN tester rollout](../operations/WAN-TESTER-ROLLOUT.md).

### Later

- multiple runtime hosts
- optional Windows runtime hosts
- dedicated control-plane server
- operator stations
- many seats and table types

## Persistence

Use a relational database for devices, game packages, runtime hosts, sessions, lifecycle events, player-slot reservations, configuration, and audit records. High-frequency controller and media packets are not persisted.

SQLite is acceptable for the first single-server proof of concept. PostgreSQL is preferred before multi-host or commercial deployment.

## Observability

Every session receives a correlation ID. Logs and metrics should include session ID, seat ID, runtime host ID, game package version, emulator adapter version, launch duration, stream setup duration, input packet loss, measurable encode/decode latency, disconnects, and recovery events.

The current media bridge already tracks received video frames, received audio blocks and samples, dropped video frames, dropped audio blocks, queue depth, first-arrival timing, and observed frame rate. These metrics are development instrumentation and are not yet exported to a monitoring system.

## Failure model

The design assumes processes, seats, networks, and hosts can fail independently.

Required behaviors:

- runtime heartbeat loss changes session health
- orphan emulator processes are reaped
- duplicate start and stop commands are safe
- stale slot leases expire
- a seat can return to browsing without rebooting
- one failed session does not terminate unrelated sessions

Current evidence: clean termination with no remaining MAME or FFmpeg process,
heartbeat loss moving sessions to `runtime_lost`, independent child-failure
cleanup between concurrent sessions
([two-session failure isolation](../testing/TWO-SESSION-FAILURE-ISOLATION.md)),
and WebRTC publisher and client recovery
([raw publisher recovery](../testing/WEBRTC-RAW-PUBLISHER-RECOVERY.md),
[client recovery](../testing/WEBRTC-CLIENT-RECOVERY.md)). Sessions that no client
stops (abandoned browsers, stuck launches, unacknowledged stops) are not yet
reconciled automatically.
