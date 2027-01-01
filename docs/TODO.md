# 4-Play TODO

Last updated: 2026-12-31

This is the working execution backlog for 4-Play. Use
[ROADMAP.md](ROADMAP.md) for milestone direction and [STATUS.md](STATUS.md) for
the detailed implementation record. Keep this file concise: tasks should be
removed, moved, or checked off as decisions are made.

## Current

### Touch controls (the floating layout `/play` inherited from V5)

- [ ] Validate the landscape layout on iOS Safari across representative phone
  sizes and safe-area/notch configurations.
- [ ] Validate the landscape layout on Android Chrome across representative
  phone sizes.
- [ ] Test the floating joystick during sustained play, rapid direction
  changes, diagonals, and fighting-game motions.
- [ ] Tune the joystick dead zone, maximum visual travel, direction thresholds,
  opacity, and default visual position from play-test feedback.
- [ ] Evaluate action-button, Coin, and Start placement and sizing across games
  with different button counts.
- [ ] Verify rotation, backgrounding, reconnect, fullscreen, and Leave Game
  always release held input and restore normal browser gestures.
- [ ] Confirm the compact gameplay toolbar remains usable without materially
  reducing the landscape video area.
- [ ] Decide whether routine control visuals should remain persistent, dim while
  idle, or fade after players learn the layout.

### `/play` acceptance (the only browser client; no fallback page)

- [ ] Try the 2026-12-31 changes: the details card on a desktop and on the
  iPad, touch controls hidden on a desktop and shown on the iPad, and a real
  TheGamesDB import in Admin (tick fields, "Use as" on images, Save, reload).
- [ ] Play a real game through `/play` over the public edge on a phone over
  cellular: start, join from a second device, watch, switch from watching to
  playing, reconnect, leave; touch controls and the portrait prompt.
- [ ] Try focus mode and play with a real gamepad on a TV (the Guide or
  LT + RT menu).
- [ ] Check iOS Safari and Android Chrome back and swipe-back,
  background/foreground, rotation and back/forward-cache restore during play.
- [ ] Record `/play` acceptance in [CLIENT-V6.md](design/CLIENT-V6.md) and
  [HANDOFF.md](HANDOFF.md).
- [ ] Decide CLIENT-V6's remaining open questions (focus mode on desktop; an
  Admin touch flag).
- [ ] Replay Mortal Kombat and Die Hard at native size from a LAN seat with the
  deployed pipe-reader fix: expect about 100% speed and few or no audio clock
  reanchors, as Kid Niki now gets. See "First real games through `/play`"
  in [HANDOFF.md](HANDOFF.md).
- [ ] Decide whether `/play`'s fixed 25-second attract idle period needs a
  setting again (the requirement asks for a configurable one), and whether to
  delete the unused `attract_settings` table (left in place by ADR-0012).
- [ ] Consider letting browsers cache artwork (it is served `no-store`), so
  reloads and other devices behind one address do not spend the public edge's
  request allowance again; Admin uploads reuse paths, so it needs a version in
  the URL or revalidation. A control-plane and ADR change.
- [ ] Decide the future of `tools/webrtc-gst-test-pattern.py` and the
  experimental test-pattern API, whose `/webrtc-test` page is gone.

### Library data

- [ ] Fill in the 22 missing genres, so games stand in the right aisle.
- [ ] Replace the placeholder Donkey Kong (US set 1) logo and marquees.

### Decisions for the project owner

- [ ] Accept or revise the deployed but *Proposed* ADRs:
  [ADR-0006](adr/ADR-0006-browser-native-media.md) (browser media over
  WebRTC, now how every browser seat plays),
  [ADR-0007](adr/ADR-0007-session-reconciliation-and-presence-leases.md)
  (session reconciliation and presence leases) and
  [ADR-0008](adr/ADR-0008-remote-admin-through-protected-edge.md) (remote
  Admin through the protected edge).

### Phase 3 closeout

- [ ] Complete the physical-table observations in
  [PHASE-3-PHYSICAL-CHECKLIST.md](testing/PHASE-3-PHYSICAL-CHECKLIST.md).
- [ ] Run a longer family/party soak and record control ergonomics, audio
  isolation, recovery behavior, and service access observations.
- [ ] Complete the Phase 3 closeout record using
  [PHASE-3-CLOSEOUT-TEMPLATE.md](testing/PHASE-3-CLOSEOUT-TEMPLATE.md).

## Next

### Desktop browser controllers

- [ ] Try the deployed controller support (see "Controllers" in
  [CLIENT-V6.md](design/CLIENT-V6.md)) with one and two physical controllers,
  including unplugging one while a button is held.
- [ ] Verify the existing standard mapping with Xbox, PlayStation,
  Switch-style, and representative generic USB/Bluetooth controllers.
- [ ] Evaluate per-controller dead-zone adjustment.
- [ ] Design optional button remapping and persistent controller profiles after
  testing the default mapping.

### Client usability

- [ ] Evaluate whether touch-control placement should be user-adjustable and
  saved per device.
- [ ] Try the deployed connection messages (see "Trouble" in
  [CLIENT-V6.md](design/CLIENT-V6.md)) in a real game by cutting the network
  briefly and for longer.
- [ ] Deploy native-size WAN streams and `4play-cpu-performance.service`, then
  compare a wide game and NFL Blitz 2000 from outside the LAN.
- [ ] Test sending keyframes less often than every 15 frames: it improves the
  picture at the same bitrate, but recovery after packet loss must still work.
- [ ] Try NFL Blitz 2000 at its own 640x480 instead of 288x216.
- [ ] Consider a low-data choice for players on slow connections; the bitrate is
  fixed and does not adapt.
- [ ] Review keyboard, touch, and gamepad discoverability together so each input
  method has a clear activation path.

### Admin and operations

- [ ] Perform a manual acceptance pass of the redesigned Admin console on
  desktop and mobile browsers.
- [ ] Continue the detailed Admin/Producer backlog in
  [ADMIN-PRODUCER-UI.md](design/ADMIN-PRODUCER-UI.md#outstanding-adminproducer-backlog).
- [ ] Upload validation: reject a file whose content does not match its
  extension (a BMP renamed to `.gif` is accepted today).
- [ ] Fix the Admin dialog's sticky close button overlapping text.

## Later

- [ ] Stabilize the emulator-adapter interface and add additional runtime hosts
  and emulators as described in Roadmap Phase 4.
- [ ] Define save, storage, package-validation, and package-import policies.
- [ ] Add fleet health, role-based administration, rollout/rollback, telemetry
  retention, and commercial hardening from Roadmap Phase 5.

## Deferred measurements

These measurements remain useful but do not currently block product work.

- [ ] Measure local and remote button-to-photon latency.
- [ ] Record median, 95th-percentile, and 99th-percentile latency.
- [ ] Measure rendered desktop-browser player CPU, GPU, and memory plateaus.

## Recently completed

- [x] Refresh the planning documents (ROADMAP, STATUS, REQUIREMENTS, TODO and
  the VISION evidence) against the vision (2026-12-31).
- [x] `/play` (Client V6) built in three steps and deployed (2026-12-27 to
  2026-12-31): the arcade home chosen from three mockups, focus mode for TVs
  and gamepads, and the play screen; then every other client page removed and
  redirected to `/play`, with V5's attract mode dropped (ADR-0012).
- [x] The details card fits every screen; touch controls stay off desktops
  (2026-12-31).
- [x] Admin's library editor shows every image at once, and TheGamesDB
  choices are saved with the game (2026-12-31).
- [x] The protected edge is live at the public hostname with remote Admin;
  the TURN relay's egress policy was fixed and it starts at boot (ADR-0009,
  ADR-0010; 2026-12-27).

- [x] Publish Client V5 through the protected WAN proxy and make it resilient
  on cellular WAN; fix mobile V5 control access.
- [x] Tune WebRTC sessions for constrained WAN links, add per-game streaming
  performance controls, and offload session H.264 encoding to VAAPI.
- [x] Serve cached artwork thumbnails to browser clients and load catalog logos
  with bounded concurrency.
- [x] Add a safe game deletion workflow and streamline the Admin library.
- [x] Add Admin-managed user invitations with configurable and non-expiring
  lifetimes.
- [x] Redesign the Admin console around Overview, Sessions, Library, Access, and
  System workflows.
- [x] Suppress zoom, selection, callouts, dragging, and browser gestures during
  active mobile gameplay while preserving normal browsing behavior.
- [x] Add Client V5 as an isolated landscape-control experiment while retaining
  Client V4.
- [x] Add the Client V5 floating touch-origin joystick, overlaid action controls,
  compact toolbar, and larger landscape touch targets.
