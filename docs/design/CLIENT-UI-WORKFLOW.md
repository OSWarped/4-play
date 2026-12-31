# Client UI Workflow

This document describes how the 4-Play client front end should behave before
choosing a UI technology stack. The workflow should drive the implementation,
not the other way around.

## Product intent

The finished client should feel like an arcade/table front end, not a terminal
tool. Players should be able to start, join, rejoin, spectate, and leave games
without seeing ports, tokens, runtime hosts, or command-line prompts.

The current terminal `seat-input` client remains valuable as a development and
diagnostic tool, but it should not define the final player experience.

## UI roles

4-Play has three distinct UI roles:

1. **Player seat UI** — kiosk-style interface for starting, joining, rejoining,
   spectating, and playing.
2. **Spectator UI** — media-first mode for watching without reserving a player
   slot or sending input.
3. **Operator/admin UI** — management interface for sessions, catalog metadata,
   artwork, diagnostics, and system health.

Player and admin workflows should be separate applications:

- **Seat Client UI** — player/spectator kiosk app at the table.
- **Admin/Producer UI** — operations, bookkeeping, game library management,
  tournament orchestration, and live-production control.

The seat UI should stay controller-friendly and safe for public use. The
admin/producer UI can be form-heavy, information-dense, mouse/keyboard friendly,
and appropriate for a booth, desk, tablet, or browser.

## Future deployment vision

The long-term goal is not just a single personal cabinet. 4-Play should be
deployable in a real venue, such as a barcade, where the operator may have a
mix of existing PCs, mini PCs, tablets, phones, TVs, streaming machines, and
network gear.

The architecture should therefore preserve these deployment properties:

- the control plane can run on one reliable machine on the venue LAN;
- runtime hosts can be added wherever MAME/emulation hardware is available;
- seat clients can run on Windows PCs first, then other device classes later;
- admin/producer can run from a browser on a laptop, tablet, or booth machine;
- spectator/production feeds can be opened from OBS or a streaming workstation;
- tokens and runtime grants stay internal to trusted clients and services;
- public/player-facing UIs should not expose ports, tokens, or infrastructure
  details once native packaging exists;
- network setup should be explainable in venue terms: server, runtime host,
  seat devices, display/streaming receiver.

Mobile/tablet clients are a future revision, not part of the current solidify
phase. *Later:* touch-first browser clients were built ahead of this plan
(Clients V2–V5 with multi-touch controls); V5 awaits physical-device
validation. The likely shape is a touch-first seat/spectator client that can show an
on-screen control overlay and send input over the same authenticated input
protocol. That future client should reuse the same control-plane APIs and public
runtime handoff model, while using a device-appropriate input source instead of
terminal keyboard capture.

For now, the priority is proving the core venue model with:

- one control plane;
- one Linux runtime host;
- one or more Windows seat clients;
- browser admin/producer;
- spectator feeds suitable for OBS;
- safe public/private handoff boundaries.

## Seat startup flow

```text
Seat app starts
  ↓
Load local seat identity
  ↓
Connect to control plane
  ↓
Fetch active sessions, catalog, seat state
  ↓
Show contextual home screen
```

The app should degrade gracefully:

- if the server is unreachable, show a reconnecting state;
- if the seat identity is missing, show setup/pairing guidance;
- if the catalog is empty, show an operator-facing hint;
- if a previous slot can be rejoined, make that the primary action.

## Contextual home screen

The home screen should choose the most useful primary action based on current
state.

Examples:

| Situation | Primary action |
| --- | --- |
| No active sessions | Browse games |
| Active game with open slots | Join active game |
| This seat has a disconnected slot | Rejoin player slot |
| No open slots but sessions active | Spectate |
| Runtime host unavailable | Wait / retry connection |

Secondary actions:

- Browse games
- Active sessions
- Spectate
- Controls/help
- Operator/admin entry, protected

## Game browser

The game browser should be artwork- and metadata-forward, similar in spirit to
arcade front ends such as Batocera or RetroPie, while preserving 4-Play's
session model.

Game card/list fields:

- logo or title treatment
- screenshot, preview, or placeholder art
- display name
- year
- manufacturer
- genre
- player count
- button/control summary
- availability
- running-session indicator

Game detail actions:

- Start game
- Join existing session
- Spectate existing session
- View controls
- View game details

## Active session browser

Active sessions should expose player slots clearly.

Example:

```text
Teenage Mutant Ninja Turtles
Running on Reference Linux

P1 Leonardo      occupied by Seat 1
P2 Michelangelo  open
P3 Donatello     open
P4 Raphael       open

Actions:
  Join as P2
  Join as P3
  Join as P4
  Spectate
```

If the current seat owns a disconnected slot, rejoin should be dominant:

```text
P2 Michelangelo disconnected from this seat

Primary action:
  Rejoin as P2
```

## Gameplay mode

During gameplay, the UI should get out of the way. The media view should be the
dominant surface.

The player should still have a controller-accessible overlay for:

- Resume
- View controls
- Leave game
- Rejoin, when applicable
- Spectate, when applicable
- Report problem / diagnostics shortcut
- Protected operator menu

The development `Esc` behavior is acceptable for terminal testing, but the real
client needs an input gesture available from the table controls.

## Spectator mode

Spectator mode is media-first and non-interactive with the game. It should be
visually distinct from a player slot.

Base spectator view:

```text
Spectating: Teenage Mutant Ninja Turtles
No controls are active
```

The action menu should be an overlay, not a permanent panel. When the spectator
moves the joystick or presses any button, the overlay should appear with a
slight slide animation:

- slide up from the bottom, or
- slide down from the top.

After a few seconds without input, the overlay should slide away again.

Suggested spectator overlay actions:

- Join open slot
- View controls
- Leave spectator mode
- Report problem

Rules:

- spectator input must not be forwarded as gameplay input;
- opening the overlay must not reserve a player slot;
- if a slot becomes available while spectating, joining should be explicit;
- the overlay animation should be subtle and quick enough not to distract from
  gameplay.

## Controls/help screen

Every game should have a controls/help surface derived from catalog metadata.

For a two-button beat 'em up:

```text
Move: Stick / D-pad
Button 1: Attack
Button 2: Jump
Attack + Jump: Special
Start: Start
Coin: Credit
```

For a six-button fighter:

```text
Punches:
  Quick / Medium / Fierce

Kicks:
  Quick / Medium / Fierce
```

This page should be available before launch, while joined, and while
spectating.

## Admin/producer workflow

Admin/producer should be separate from normal player flow.

The admin app is not merely a settings screen. It is the site orchestration
console and production booth for a location running 4-Play.

Admin/producer responsibilities:

- orchestrate sessions and seats;
- keep the game catalog and metadata healthy;
- manage game/ROM updates and visibility;
- bookkeep tournaments, matches, and player assignments;
- spectate active sessions;
- provide clean spectator feeds for OBS or other streaming software;
- monitor health and recover stale sessions;
- run diagnostics and acceptance checks.

Admin/producer sections:

- Dashboard
- Active sessions
- Runtime hosts
- Seats
- Game library
- Metadata editor
- Artwork/media manager
- ROM validation/import
- Diagnostics and acceptance checks
- Tournaments
- Match queue
- Production/spectator feeds
- Stream/recording notes

Admin actions:

- stop stale sessions
- run smoke/acceptance checks
- inspect diagnostics artifacts
- hide/show games
- edit game metadata
- set preferred ROM variant
- manage artwork paths
- review missing assets
- create tournament brackets or match queues
- assign players/seats to tournament matches
- launch a match session
- spectate a selected match
- expose a clean producer/spectator view for OBS capture
- record match results
- annotate stream notes or match metadata

## Tournament and live-production workflow

4-Play should support a location hosting events such as Street Fighter, Mortal
Kombat, Killer Instinct, or beat 'em up exhibitions. In this mode, the
admin/producer app acts like a lightweight tournament desk and production
controller.

Example flow:

```text
Create event
  ↓
Select game / rule set
  ↓
Create match queue or bracket
  ↓
Assign players/seats
  ↓
Launch match session
  ↓
Open production spectator feed
  ↓
Feed OBS / streaming software
  ↓
Record winner, notes, clip markers
  ↓
Advance next match
```

The production spectator view is different from a normal seat spectator:

- it should be clean and capture-friendly;
- it should avoid player/admin controls in the captured region;
- it should support predictable sizing/aspect ratio;
- it should make audio/video sync and stability a priority;
- it should be able to follow a selected session or match;
- it should optionally show stream-safe overlays later, such as player names,
  round labels, or bracket context.

Initial production requirements:

- admin can see all active sessions;
- admin can open a spectator feed for any active session;
- that feed can be captured by OBS or similar software;
- admin can stop/recover sessions without affecting unrelated matches;
- admin can record match result notes manually.

Future production requirements:

- tournament bracket integration;
- player profiles;
- match result persistence;
- stream overlay output;
- automatic VOD/clip metadata;
- scheduled events and game rotations;
- multi-table/multi-host event dashboard.

## Error and recovery UX

The UI should explain what happened and what the player can do next.

Examples:

| Error | Player-facing response |
| --- | --- |
| Control plane unavailable | Reconnecting to 4-Play server… |
| Runtime host offline | Games temporarily unavailable |
| Slot already occupied | Choose another open slot or spectate |
| Session launch failed | Game could not start; return to browser |
| Media receiver failed | Retry media, leave session, or report problem |
| Seat disconnected from slot | Rejoin player slot |

Error screens should include a short operator code or diagnostics reference, but
not raw stack traces.

## Derived technology requirements

The eventual UI technology should support:

- full-screen/kiosk operation;
- controller/keyboard navigation;
- animated overlays;
- local seat identity/configuration;
- HTTP API calls to the control plane;
- media playback or controlled launch of an external media receiver;
- low-latency input capture;
- clear packaging for Windows seats;
- future artwork-rich browsing;
- future admin/operator surfaces, either in the same app or a separate app.

The first implementation does not need to embed video playback if launching the
existing media path is faster and safer. The first goal is to replace terminal
selection prompts with a graphical workflow while preserving the proven runtime,
input, and media pipeline.

## Suggested UI milestones

Status (2026-12-24): v0 exists as the packaged native seat UI
([ADR-0005](../adr/ADR-0005-packaged-native-seat-client.md)) and the browser
`/client`. From v1, artwork-backed cards and spectator overlay animation exist,
but controller-first library navigation does not. From v2, embedded media
(WebRTC in browser clients) and an attract/idle mode (Client V5) exist. Most of
v3 is the browser Admin/Producer console; the diagnostics browser and
acceptance artifact viewer are not built.

Update (2026-12-31): the browser client is now only `/play` (Client V6,
`docs/design/CLIENT-V6.md`), which has controller-first navigation and its own
idle attract. `/client` and Client V2 to V5 were removed and redirect to
`/play`, and V5's attract mode went with them (ADR-0012). Mentions of
`/client` below describe the removed prototype.

### UI v0 — graphical shell

- full-screen home
- game list
- active session list
- start game
- join open slot
- rejoin disconnected slot
- spectate
- launch existing media/input path
- clean player-facing errors

The first checked-in client UI slice is served by the control plane at:

```text
/client
```

It is intentionally dependency-free and browser-based for fast iteration. This
slice provides:

- local seat ID and bearer-token settings stored in browser local storage;
- contextual home state based on active sessions and the configured seat ID;
- catalog browsing from `/api/v1/games`;
- active-session browsing from `/api/v1/active-sessions`;
- game detail, control notes, and running-session awareness;
- player-slot display with open/disconnected states;
- real start-game session requests through `POST /api/v1/sessions`;
- real join/rejoin flow through the player-slot reserve/connect APIs;
- real leave/disconnect flow for slots owned by the current seat;
- real spectator grant creation with receiver URL/ffplay command output.
- copyable receiver URL and `ffplay` command output for started, joined, and
  spectator sessions.

The remaining placeholders are deliberate. The proven `seat-input.exe` path
remains the gameplay path until the graphical client owns media receiver launch
and input forwarding.

The browser-served client also includes the first browser-native media
integration seam:

- a home-screen WebRTC readiness indicator based on
  `/api/v1/experimental/webrtc/status`;
- a hidden in-page `<video>` receiver surface;
- an `Open in browser player` action when a player or spectator handoff includes
  token-safe `webrtc_signaling` metadata;
- offer/answer signaling through the protected per-session WebRTC endpoint;
- FFplay/UDP receiver commands remain visible as the fallback.

This path is intentionally dormant for normal sessions until runtime hosts
advertise real session WebRTC publishers. It lets us wire the UI now without
changing the proven gameplay media path.

The next client UI increment should wire those buttons to existing control-plane
APIs and either launch or coordinate the existing media/input path.

### Packaged seat client direction

The browser-served `/client` surface is a prototype and diagnostic UI. The real
cabinet/table client should become a packaged Windows seat application with:

- a web-style frontend for the arcade UI;
- a local Rust backend for native responsibilities;
- persistent local seat configuration;
- control-plane API calls;
- FFplay/media receiver process launch and supervision;
- low-latency keyboard/gamepad capture;
- UDP input forwarding;
- leave/rejoin cleanup.

The current JavaScript routes control-plane calls through a `clientApi` adapter.
In the browser build, that adapter calls HTTP endpoints directly. In the future
packaged build, the same UI should call a local Rust/WebView backend through the
same conceptual methods:

```text
loadCatalog()
loadActiveSessions()
startGame(gameId, seatId, destinationAddress)
reservePlayerSlot(sessionId, playerNumber, seatId)
connectPlayerSlot(sessionId, playerNumber, seatId)
disconnectPlayerSlot(sessionId, playerNumber, seatId)
spectate(sessionId, seatId, destinationAddress)
```

This keeps the UI flow portable while moving native process and input work out
of the browser sandbox.

The first Rust foundation for this direction is `clients/seat-client-core`.
It intentionally has no desktop-framework dependency yet. It defines:

- validated seat-client configuration;
- user-facing seat actions;
- media receiver plans and low-latency FFplay arguments;
- input forwarding plans derived from control-plane connection grants;
- public runtime handoff DTOs that intentionally omit session input tokens;
- a `SeatRuntimeBackend` trait for the future native process/input owner.

The first companion binary is `clients/seat-client-runtime`. Its initial command
owns local media receiver launch:

```powershell
cargo run -p seat-client-runtime -- media --port 41000 --ffplay-path .\path\to\ffplay.exe
```

This is deliberately small: it proves the native companion can consume the same
media plan as the browser UI before we add input forwarding, process supervision
APIs, or WebView packaging.

It also includes a narrow input plumbing command for validating authenticated UDP
controller-state delivery without launching the full terminal `seat-input`
client:

```powershell
cargo run -p seat-client-runtime -- input --destination 192.168.20.68:42000 --token <session-token> --player 1 --seconds 3 --stop
```

By default that command sends neutral controller-state packets at the normal
input cadence and can optionally send the stop flag. It can also hold diagnostic
state for the duration:

```powershell
cargo run -p seat-client-runtime -- input --destination 192.168.20.68:42000 --token <session-token> --player 2 --seconds 1 --buttons attack,jump --axis-x 1
```

Supported diagnostic button names are `action1` through `action6`, `b1` through
`b6`, `attack`, `jump`, `coin`, `select`, and `start`. This is a
diagnostic/building-block command, not final keyboard or gamepad capture. The
next native-client increment should turn this primitive into supervised input
forwarding owned by the packaged seat client.

The runtime companion also has an initial terminal keyboard-forwarding command:

```powershell
cargo run -p seat-client-runtime -- keyboard --destination 192.168.20.68:42000 --token <session-token> --player 1 --debug-input
```

This uses the same development key map as `seat-input`: `W/A/S/D` movement,
`J/K/L/M/,/.` actions, `1` coin, `2` start, and `Esc` to send stop and exit.
It is intentionally still a low-level runtime command. The packaged client
should eventually own this process invisibly, then replace terminal keyboard
capture with the appropriate kiosk/window/gamepad input source.

Validation note, 2026-10-10: this command was manually tested from the Windows
development machine against a live Linux-hosted session and successfully drove
gameplay through the authenticated input path. For that manual test, the session
token had to be fetched from the admin-only session detail endpoint. That is
acceptable for diagnostics, but not for the player UX. The packaged client must
receive and use connection grants internally after start/join/rejoin without
displaying or requiring the operator to copy tokens.

The browser-facing `/client` UI must only use a public runtime handoff shape:

```text
mode
session_id
game_id
media receiver details
optional input endpoint/player number
token_required = true
```

It must not render, copy, or persist the input token. The native packaged-client
backend may hold the private `Session`/`ConnectionGrant` in memory long enough
to start media and input forwarding, but it should expose only sanitized runtime
status back to the web UI.

### Native backend foundation

`clients/seat-client-native` is now the Version 1 packaged-client backend
foundation. It remains desktop-shell agnostic, so it can be bound to Tauri, Wry,
WebView2, or another wrapper after the Rust boundary stabilizes.

The current native backend provides:

- a token-safe local config file for non-secret seat settings: control-plane URL,
  seat ID, seat media destination IP, and ffplay path;
- runtime token overlay from a safer runtime source such as environment,
  pairing, or future OS credential storage;
- control-plane browsing/start/join/rejoin/spectate/leave calls;
- local ffplay-compatible media process supervision;
- in-process authenticated UDP input forwarding, keeping input tokens out of
  child process arguments;
- controller-state tracking for graphical keyboard/gamepad events, including
  simultaneous buttons, axis clamping, and neutralize behavior;
- a native input heartbeat while playing, so held directions/buttons continue
  to be transmitted even when the graphical UI only emits key/button transitions;
- stop handling that sends the runtime stop flag and tears down the supervised
  local media receiver, preventing frozen ffplay windows after `Esc`;
- configurable FFplay window scaling for the external media receiver. The
  Windows launcher defaults to `3x`, making arcade-native resolutions playable
  on modern displays while keeping the browser UI focused for keyboard input;
- safe JSON view models for games, active sessions, joinable slots, spectator
  counts, previews, and current runtime status.
- a localhost `serve-ui` bridge that serves the native UI scaffold and forwards
  JSON commands to the Rust backend session.

Development smoke commands:

```powershell
cargo run -p seat-client-native -- init-config `
  --config .\tmp\seat-native.json `
  --control-plane http://192.168.20.68:8080 `
  --seat-id windows-seat-1 `
  --destination-ip 192.168.20.10 `
  --ffplay-path .\path\to\ffplay.exe

$env:FOURPLAY_SEAT_API_TOKEN = "<provisioned-seat-token>"
cargo run -p seat-client-native -- snapshot --config .\tmp\seat-native.json

cargo run -p seat-client-native -- serve-ui --config .\tmp\seat-native.json
```

The config file intentionally does not contain `FOURPLAY_SEAT_API_TOKEN` or any
session input token. This is a deliberate security boundary. A later packaging
slice should add pairing or OS credential storage instead of plaintext token
persistence.

The current media receiver should remain windowed during Version 1 testing.
Fullscreen FFplay may steal focus from the browser-hosted UI, which would stop
keyboard events from reaching the JavaScript input bridge. Fullscreen or
borderless player video should wait until gameplay input is captured by the
native Rust client rather than by the browser page. Until then, scaled windowed
FFplay is the safe compromise.

`serve-ui` is an operational development bridge, not the final desktop package.
It binds to localhost by default, serves the static native UI scaffold, and
accepts `NativeUiCommand` JSON at `POST /native-command`. A future packaged shell
should reuse this command contract while replacing the browser/localhost wrapper
with direct WebView-to-Rust IPC.

`seat-client-runtime` includes diagnostic handoff-preview commands that read
private JSON from files and print only the public/sanitized handoff:

```powershell
cargo run -p seat-client-runtime -- handoff-player --session-json .\session.json --player 1
cargo run -p seat-client-runtime -- handoff-spectator --session-json .\session.json --spectator-grant-json .\grant.json
```

These commands are not a final IPC design. They are a testable bridge that
keeps the public/private boundary explicit while we develop the packaged client
backend.

### UI v1 — arcade browser

- artwork-backed game cards/details
- controls/help screen
- active slot map
- controller-first navigation
- spectator overlay animation

### UI v2 — kiosk polish

- embedded or tightly managed media playback
- attract/idle mode
- local settings/pairing
- startup integration
- polished transitions

### UI v3 — operator/admin

- dashboard
- metadata editor
- artwork manager
- ROM import/validation
- diagnostics browser
- acceptance artifact viewer
