# Player Slot Design

## Purpose

A player slot is not merely an array index. In arcade games, controller position may determine character, team, side, cabinet position, or available controls.

## Slot definition

This section is the target game-package format. Game packages do not exist
yet; today slots come from the runtime profile and editable game metadata (see
*Current implementation*).

Each game package declares slots with:

- stable slot ID
- display name
- controller index expected by the emulator
- joinable flag
- spectator flag
- optional character or team label
- optional control-profile override
- optional artwork

Example:

```yaml
slots:
  - id: p1-cyclops
    label: Player 1 — Cyclops
    emulator_controller: 1
    joinable: true
  - id: p2-colossus
    label: Player 2 — Colossus
    emulator_controller: 2
    joinable: true
```

## Reservation lifecycle

Slot states:

- `open`
- `reserved`
- `occupied`
- `disconnected`

A reservation includes a lease expiration and seat identity. Reservation,
connect, disconnect, and release operations must be atomic and idempotent.

The implementation stores player slots with each session and exposes them in
session responses. When a seat starts a game, player 1 is `occupied` by that
seat and every other slot is `open`. Each operation is a
`POST /api/v1/sessions/{session_id}/player-slots/{player_number}/{action}`.
`reserve`, `connect`, and `disconnect` are accepted only while the session is
`ready` or `active`; `release` is accepted in any non-terminal state:

| Action | From | To |
|---|---|---|
| `reserve` | `open` | `reserved` for the seat, with a lease (300 seconds by default) |
| `connect` | `reserved` or `disconnected`, same seat | `occupied`, lease cleared |
| `disconnect` | `reserved` or `occupied`, same seat | `disconnected`, with a reconnect lease (300 seconds) |
| `release` | any state held by the seat | `open` |

A connected seat plays through its assigned player number. Expired `reserved`
and `disconnected` slots become `open` when the next operation on the session
runs; nothing expires them in the background. `occupied` slots do not expire.

An intentional seat exit releases the slot. If a joined seat is interrupted by
an external session/media end, the seat marks the slot `disconnected` and keeps
the seat identity for the reconnect grace period before the slot can become
open again.

### Leases and presence

See [ADR-0007](../adr/ADR-0007-session-reconciliation-and-presence-leases.md).

| Slot state | `lease_expires_unix_ms` means | On expiry |
|---|---|---|
| `reserved` | join must complete by then | slot becomes `open` |
| `occupied`, no lease | native seat or newly connected seat; never expires | — |
| `occupied`, lease set | browser presence; renewed on each WebRTC player offer and 20-second input-lease renewal (60-second lease) | slot becomes `disconnected` with reconnect grace, keeping the seat |
| `disconnected` | reconnect grace (`FOURPLAY_RECONNECT_GRACE_SECONDS`, default 300 seconds) | slot becomes `open` |

A session is attended while any slot is `occupied`, or `reserved` or
`disconnected` with an unexpired lease, or while any spectator grant is
unexpired. Explicit leave applies this rule immediately. The control plane's
periodic reconciliation applies it to every running session, so a game whose
last participant's grace ends is asked to stop without a client request.

## Fixed and interchangeable slots

Packages declare one of:

- `generic` — player numbers are functionally interchangeable
- `positioned` — slot maps to a cabinet side or team
- `fixed-character` — slot selects a specific character
- `custom` — package provides explicit labels and behavior

The UI should expose meaningful labels rather than assuming every game is simply Player 1 through Player 4.

Slot kinds are not implemented. Every slot behaves as `generic`; position and
character are presentation labels only.

## Current implementation

Session player slots now carry presentation metadata in addition to reservation
state:

- `label`
- optional `position`
- optional `character`
- optional `artwork_path`

New sessions receive safe generic defaults such as `Player 1` with position
`P1`. Game metadata can override them per player number (`label`, `position`,
`character`, `artwork_path`) and can override the player count, which otherwise
comes from the runtime profile's maximum players. Those overrides are edited
through the game metadata API, `catalog-admin set-slot`, or the player-slot
section of the Admin console's game metadata editor, and apply to sessions started afterwards. Seat clients
display the labels when listing active sessions.

The fields are part of the shared control protocol and default during
deserialization, so older persisted slots remain readable.

### Unattended sessions

When a seat releases a slot or a spectator grant, the control plane asks the
session to stop gracefully if no slot is `occupied` or `reserved` and no
spectator grant is unexpired.

Known gaps:

- `disconnected` slots are not counted, so the last connected player's
  release stops the game even while another seat is still within its reconnect
  grace.
- Nothing stops a session on a timer. A game whose players vanish without
  releasing keeps running until an operator stops it or runs stale-session
  cleanup.
