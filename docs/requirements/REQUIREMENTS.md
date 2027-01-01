# 4-Play Requirements

## Implementation status

Last reviewed: 2026-12-31. Phases 1A–1C and Phase 2 (Product MVP shared
sessions) are accepted on the reference host; Phase 3, the four-seat reference
table, is in progress. See [STATUS](../STATUS.md).

Open against the requirements below, as of this review:

- attract mode's idle period is not configurable, and native seats have none;
- whether a slot position has gameplay meaning is not modeled;
- browsing seats get still previews, not lower-cost preview streams;
- large-frame games run below full speed for LAN browser seats on the
  reference host until the session runtime's reader fix is deployed (see
  *Media*);
- operators cannot view registered seats or drain runtime hosts;
- the Phase 1A latency measurements were deferred and not taken;
- the two bearer credentials are not separately authorized, and LAN traffic
  is plain HTTP.

As of the completed Phase 1C implementation:

- synchronized remote video and audio have been demonstrated over the wired LAN
- the Rust runtime launches and owns headless MAME and FFmpeg from one command
- media-side concurrent-session isolation has been demonstrated
- Linux virtual controllers are session-owned and validated through MAME
- remote controller delivery, disconnect neutralization, allocation, and
  lifecycle recovery are complete; objective button-to-photon measurement was
  explicitly waived as a Phase 1C prerequisite by the project owner

Requirement language below remains normative unless a section explicitly identifies a later phase. Demonstrated behavior is evidence toward a requirement, not a waiver of remaining acceptance criteria.

## Terminology

- **Seat** — a display, controls, audio endpoint, and seat-client instance.
- **Thin seat client** — a client that does not own authoritative emulator or game state. It may render UI, decode media, play audio, read physical controls, cache presentation assets, and recover connections locally.
- **Session** — one running emulator instance and its assigned resources.
- **Runtime host** — a machine capable of launching and supervising sessions.
- **Player slot** — a game-defined controller position available to a seat.
- **Game package** — approved metadata and typed launch configuration for a title.
- **Technical feasibility milestone** — proof that remote centralized emulation can meet practical latency, isolation, and recovery goals.
- **Product MVP** — the first multi-seat experience that supports discovery, previews, starting, joining, slot selection, and spectating.

## Functional requirements

### Discovery and attract mode

- A seat shall enter attract mode after a configurable idle period.
- Input at the seat shall exit attract mode.
- A seat shall show games available to start and active sessions available to join or spectate.
- Active-session cards shall show game, health, occupied slots, open slots, and preview availability.

These are Product MVP requirements and are not required for the Phase 1A remote-play feasibility experiment.

Current evidence: seats list startable games and active sessions with occupied
and open slots and preview status (Phase 2). Attract mode exists only in the
browser client (`/play`), and input exits it. Its idle period is fixed at 25
seconds, so the "configurable idle period" requirement is not met: Client V5's
configurable attract (`FOURPLAY_ATTRACT_*` and the Admin settings) was removed
with V5 on 2026-12-31 (ADR-0012). Native seats have no attract mode.

### Starting sessions

- A seat shall request a session without knowing emulator command-line details.
- The control plane shall select a compatible healthy runtime host.
- The runtime host shall create session-specific storage and controller resources.
- The runtime host shall report launch success or a diagnosable failure.
- The seat shall receive connection information only for its assigned session.

These requirements are delivered in Phase 1C. The seat requests a catalog ID,
the control plane selects an online compatible host, and the agent supplies all
validated runtime arguments.

### Joining and player slots

- A seat shall inspect available player slots before joining.
- A seat shall be able to request a specific compatible slot.
- Slot assignment shall be atomic and lease-based.
- The game package shall define whether slot position has gameplay meaning.
- A disconnected seat shall receive a configurable reconnect grace period.

Current evidence: session responses expose explicit player slots, the seat
client can inspect active-session slots while browsing, and the control plane
can atomically reserve open slots with a lease. Joined seats connect to their
assigned player slot, route gameplay input to that slot, release the slot on
intentional exit, and mark the slot disconnected for a reconnect grace period
when the session or media path ends unexpectedly. Slots now carry editable
labels, positions, characters, and artwork from game metadata. Whether a slot
position has gameplay meaning is not modeled; every slot behaves as generic
(see [player slots](../design/PLAYER-SLOTS.md)). The reconnect grace period
is configurable: it defaults to the 300-second grant lifetime, and
`FOURPLAY_RECONNECT_GRACE_SECONDS` sets it (1 to 3600 seconds).

### Input

- Input from one seat shall reach only the assigned session and player slot.
- Input shall never leak between sessions.
- The runtime host shall expose only package-approved control mappings.
- Digital buttons and analog axes shall be supported.
- Operator escape actions shall be distinct from game input.
- Input timeout shall release pressed buttons and center analog axes.

Current evidence: session-owned virtual controllers expose two axes and eight
buttons; grant-authenticated seat transport, simultaneous input, isolation,
sequence rejection, reconnect, and timeout neutralization are validated.

### Media

- A playing seat shall receive synchronized video and audio.
- A browsing seat may receive a lower-cost active-session preview.
- Preview generation shall not materially degrade active gameplay.
- Preview availability shall never block starting, joining, or continuing gameplay.

Current evidence: synchronized live video and audio have been demonstrated for
several MAME titles using raw MAME output, a Rust bridge, FFmpeg, and UDP
MPEG-TS. In the single-Windows-PC development setup, joined seats default to
input-only because a second FFplay instance cannot bind the same local gameplay
UDP port. The seat client exposes `--joined-media` for separate display/host
experiments.

Since then: the runtime writes low-cost still previews that browsing seats see
with stale and artwork fallbacks, and previews can be disabled without
affecting gameplay. Spectators receive their own media through Rust MPEG-TS
fan-out. Browser seats (`/play`) receive VP8/Opus over WebRTC from a
per-session publisher, enabled on the reference host; seats outside the LAN
networks are capped to a 256-pixel-wide stream. Distinct lower-bitrate preview
streams are not built.

Open problem (2026-12-31): for LAN browser seats at native size, Kid Niki
(384×256) ran at 70% and Mortal Kombat (400×254) at 81% of full speed by
MAME's own measure, and the publisher reanchored the late audio clock hundreds
of times; games at 320×224 or smaller ran at full speed, and the same Mortal
Kombat capped for a WAN seat ran at 100%. The cause was the session
runtime's media reader stalling MAME. Until its fix is deployed, a "playing
seat shall receive synchronized video and audio" is not met for those games at
native size; a per-game stream size in Admin is the workaround.

### Operations

- Operators shall view registered seats, runtime hosts, and sessions.
- Operators shall terminate sessions and drain runtime hosts.
- The system shall identify unhealthy and orphaned sessions.
- Runtime processes shall be cleaned up after normal or abnormal termination.

Current evidence: normal stops and injected MAME/FFmpeg failures are supervised,
reported durably, and leave no owning runtime children. The browser
[Admin/Producer console](../design/ADMIN-PRODUCER-UI.md) shows runtime hosts
and sessions, stops sessions, and flags failed and stale sessions with a
graceful stale-session cleanup. There is no registry of seats to view, and
runtime hosts cannot be drained.

## Non-functional requirements

### Latency and consistency

Phase 1A shall measure end-to-end button-to-photon behavior rather than relying on perceived responsiveness alone.

The test report shall record:

- local-emulation baseline latency
- total remote button-to-photon latency
- added remote latency
- median, 95th-percentile, and 99th-percentile latency
- latency variation or jitter
- dropped, late, or out-of-order controller updates
- encode time where measurable
- network transit where measurable
- decode and presentation time where measurable
- test hardware, network path, game, resolution, frame rate, and transport configuration

The initial engineering goal on the wired reference network is:

- less than 30 ms added median latency
- less than 50 ms added 95th-percentile latency
- no recurring input-loss or stuck-input behavior

These values are provisional experiment goals, not final universal product requirements. Final acceptance targets shall be established after measurements across representative game categories, including cooperative beat-'em-ups and latency-sensitive fighting or action games.

Current evidence covers media synchronization and observed real-time production rates, but it does not yet satisfy button-to-photon measurement requirements.

### Isolation and recovery

- Concurrent sessions shall not share controller state, saves, processes, or temporary files.
- A failed session shall not stop unrelated sessions.
- Runtime-host heartbeat loss shall be detected once control-plane orchestration exists.
- Seats shall return to a usable state after session loss without rebooting.
- Start, stop, and cleanup commands shall be idempotent once those commands exist.

Current evidence confirms separate media directories, pipelines, controllers,
process trees, save states, and NVRAM for simultaneous sessions. It also proves
that a child failure or orderly shutdown in one session leaves its peer
operating.

### Security and maintainability

- Devices shall authenticate to the control plane in Phase 1C and later.
- Runtime grants shall be scoped and short-lived when negotiated connections are implemented.
- Clients shall not submit arbitrary executable paths or command-line arguments.
- Emulator-specific behavior shall be isolated behind adapters.
- Public protocol messages shall be versioned.
- Secrets, ROMs, BIOS files, CHDs, saves, and copyrighted media shall not be committed.

Phase 1C uses separate seat and runtime-host bearer credentials, scoped
short-lived session grants, allowlisted catalog IDs, discovered MAME metadata,
and an explicitly configured emulator adapter. TLS and credential provisioning
remain deployment-hardening work before use outside the trusted LAN.

Since then: the API accepts either bearer token on every route, so the two
credentials are separate but not separately authorized. TLS exists only at the
invitation-gated WAN edge; LAN traffic is plain HTTP. See
[SECURITY](../../SECURITY.md).

## Technical feasibility acceptance tests

### Phase 1A — Remote play

The demonstration shall:

1. start one approved MAME title on the proposed runtime host
2. accept controls from one separate thin seat client over the wired reference network
3. deliver synchronized video and audio to the seat
4. document the complete test environment and transport configuration
5. capture median, 95th-percentile, and 99th-percentile latency results
6. capture jitter and controller-delivery anomalies
7. demonstrate disconnect behavior that does not leave controls stuck
8. record whether the proposed direct seat-to-runtime data path should be accepted, revised, or rejected

Progress: items 1 through 4, 7, and 8 are demonstrated. On 2026-10-04, the
project owner accepted the architecture and deferred the objective measurements
in items 5 and 6; they are not prerequisites for Phase 1C.

### Phase 1B — Isolation

The demonstration shall:

1. launch two independent MAME sessions
2. assign separate virtual controllers and working directories
3. prove that each seat controls only its assigned session
4. stop one emulator process unexpectedly
5. show that the other session continues operating
6. clean up the stopped session's processes, controllers, and temporary resources

Progress: **complete on the reference host.** Items 1 through 6 are demonstrated
for orderly shutdown and unexpected MAME and FFmpeg child termination.
Concurrent save-state and NVRAM isolation is also demonstrated across save,
restart, restore, and independent shutdown cycles.

### Phase 1C — Orchestration

The demonstration shall:

1. start from a clean documented environment
2. register one seat and one runtime host
3. browse a minimal legal test catalog
4. request and allocate a session
5. launch and play one MAME title
6. expose diagnosable lifecycle state
7. detect normal termination or runtime loss
8. return the seat to browsing without rebooting

Status: complete on the reference host. The durable control plane, verified
catalog, runtime-host agent, transactional allocator, connection grants,
supervised MAME adapter, authenticated input path, minimal seat workflow, and
normal/failure recovery are validated by
[the Phase 1C record](../testing/PHASE-1C-VALIDATION.md).

## Product MVP acceptance statement

The Product MVP is not complete until multiple seats can discover active sessions, view an efficient preview, inspect meaningful player positions, start or join a compatible game, reconnect within a grace period, and spectate without operator intervention.

Phase 2 accepted this statement on the reference host with automated smoke and
Windows multi-seat validation; see
[the Phase 2 record](../testing/PHASE-2-SHARED-SESSION-VALIDATION.md). Player
positions are presentation labels, not gameplay-aware slot kinds.
