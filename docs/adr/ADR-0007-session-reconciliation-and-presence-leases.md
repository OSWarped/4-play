# ADR-0007: Session reconciliation and browser presence leases

- Status: Proposed
- Date: 2026-12-24

## Context

Sessions used to stop only when a client asked: an explicit stop, or the last
participant leaving (`stop_if_unattended`). Several failures left nobody to ask:

- a browser that vanished without its `pagehide` release reaching the server;
- a launch stuck in `allocating`/`starting` that never failed;
- a `stopping` request that the runtime never acknowledged.

Runtime-host heartbeat expiry already moves sessions on a lost host to
`runtime_lost`, so this ADR covers sessions whose host is still alive.

Native seats send controller heartbeats only to the runtime over UDP. They make
no periodic control-plane call, so the control plane cannot treat silence as
absence for them. Browser players, by contrast, renew a WebRTC input lease every
20 seconds through the control plane, and that renewal succeeds only while the
publisher still has the browser's input peer.

Before this change, the creator's occupied slot stored the connection-grant
expiry in `lease_expires_unix_ms`, but nothing enforced it for occupied slots.

## Decision

1. **Participant rule (one function, two callers).** A running session is
   attended while any slot is `occupied`, an unexpired `reserved` (a join in
   progress), or an unexpired `disconnected` (reconnect grace), or while any
   spectator grant is unexpired. Explicit leave and periodic reconciliation
   both use `session_has_participants` in `store.rs`.
2. **Presence leases for browser players only.** `lease_expires_unix_ms` on an
   `occupied` slot is now a presence lease. A successful session WebRTC player
   offer and each successful input-lease renewal set it to now + 60 seconds.
   An occupied slot without a lease, which is how native seats and joins via
   `connect` start, never expires. A lapsed presence lease moves the slot to
   `disconnected` with the normal reconnect grace
   (`FOURPLAY_RECONNECT_GRACE_SECONDS`, default 300 seconds), keeping the seat
   identity so that seat can reconnect.
3. **Periodic reconciliation inside the control plane.** A task in the server
   process calls `RuntimeHostStore::reconcile_sessions` every
   `FOURPLAY_SESSION_RECONCILE_SECONDS` (default 30). It works directly
   against the store, not through HTTP, so it needs no credential and no
   loopback listener. Each pass:
   - applies presence-lease and slot-lease expiry;
   - requests a graceful stop for running sessions with no participant;
   - requests a graceful stop for `requested`/`allocating`/`starting`/`ready`
     sessions that have not progressed within
     `FOURPLAY_SESSION_TRANSITION_TIMEOUT_SECONDS` (default 120);
   - moves `stopping` sessions older than
     `FOURPLAY_SESSION_STOPPING_TIMEOUT_SECONDS` (default 120) to `terminated`.
     That removes them from host assignments, so the agent reaps the process.
4. **`unhealthy` is never timed out.** It is a health report, not a transition.
   An unhealthy session with participants keeps running; one without
   participants stops by rule 1.
5. **One-time migration.** SQLite `PRAGMA user_version` 1 marks the change. On
   upgrade, leases on occupied slots in non-terminal sessions are cleared, since
   they were never enforced and must not be read as presence.

The Admin `POST /api/v1/sessions/cleanup-stale` endpoint keeps its earlier
meaning and does not take reconciliation timeouts from a request body.

## Alternatives considered

- **Authenticated HTTP self-call to `cleanup-stale`** (the first draft): it
  reused the seat bearer token, broke when the server bound a non-loopback
  address, and let a request body choose the timeouts.
- **Presence leases for every occupied slot:** this would drop native players
  mid-game until native seats send a control-plane heartbeat.
- **Lapsed presence frees the slot at once:** simpler, but it ends a player's
  claim on a brief network loss, unlike an explicit disconnect.

## Consequences

### Benefits

- Abandoned browser games stop on their own, at most about 60 s (presence) +
  300 s (grace) + one reconcile interval after the last renewal.
- Reconnect grace is honored by both explicit leave and reconciliation.
- Stuck launches and unacknowledged stops no longer hold host capacity forever.

### Costs and risks

- Native seats that vanish without a disconnect still keep their session
  running until host loss or an operator stop. A native control-plane presence
  heartbeat is follow-up work.
- `FOURPLAY_SESSION_TRANSITION_TIMEOUT_SECONDS` must stay above the host's
  `FOURPLAY_STARTUP_MEDIA_TIMEOUT_SECONDS` (default 30, max 300), or slow
  launches are stopped before the runtime reports its own failure.
- A browser whose renewals fail for over 60 seconds sees its input
  authorization end and must use Reconnect. The slot is held for it during
  grace.

## Validation

- `cargo test -p control-plane-server` covers each branch: native occupied slot
  without a lease, lapsed browser presence entering grace and then stopping,
  explicit-disconnect grace, spectator-only attendance, explicit leave
  preserving another player's grace, stuck `allocating`/`starting`,
  unacknowledged stop leading to termination and removal from assignments,
  unhealthy sessions with players, the legacy-lease migration, and
  input-lease renewal setting (and a stale peer not extending) presence.
- Still needed on the Linux reference host: abandon a browser player
  mid-game (close the tab with networking cut) and confirm the session reaches
  `stopped` and the MAME/FFmpeg processes are gone within the expected window;
  then confirm a native seat's game is unaffected over a long soak.
