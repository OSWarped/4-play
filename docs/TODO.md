# 4-Play TODO

Last updated: 2026-12-24

This is the working execution backlog for 4-Play. Use
[ROADMAP.md](ROADMAP.md) for milestone direction and [STATUS.md](STATUS.md) for
the detailed implementation record. Keep this file concise: tasks should be
removed, moved, or checked off as decisions are made.

## Current

### Touch controls (V5's floating layout, now used by `/play`)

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

### Client V5 rollout

- [x] V5 quick fixes from [CLIENT-V6.md](design/CLIENT-V6.md) (2026-12-27):
  "1 player" wording, player count and LIVE chips on cards, a shorter search
  placeholder, a caret for Filters, no shadow box beside Start, and the play
  screen's heading and receiver statistics only with `?debug=1`.
- [ ] Replace the placeholder Donkey Kong (US set 1) logo in Admin.
- [x] ~~Keep Client V4 available as the fallback during V5 testing.~~
  Superseded: V4 and V5 were removed on 2026-12-31 (ADR-0012).
- [x] ~~Record V5 acceptance results and remaining usability issues.~~
  Superseded by `/play` acceptance below.
- [x] Decide whether V5 should replace V4 as the preferred client. On
  2026-12-26 the public site root and the tester sign-in page were switched to
  `/client-v5`; `/client-v4` is still served for older links.
- [x] Add the `/client-v5` routes to the edge acceptance checks.
  `tools/test-wan-nginx.py` checks that the root redirects to `/client-v5` and
  that `/client-v5` is proxied; `tools/check-local-wan-edge.py` also checks
  that V5 and its assets load, that the root redirects there, and that an
  unknown V5 path is a 404.

### Client V6 proposal

- [ ] Review [CLIENT-V6.md](design/CLIENT-V6.md): one standalone page for
  phones over WAN and for venue seats or TVs with a gamepad, with live
  sessions first, player and live chips on cards, controller navigation and a
  player-facing play screen. Decide its remaining open questions (focus mode
  on desktop; an Admin touch flag). The address is decided: `/play`.
- [x] Step 1, V6 browse at `/play` (2026-12-27): home rows, cards, details,
  search and the edge routes; actions hand off to V5.
- [x] Deploy V6 browse and activate its edge routes (2026-12-29).
- [ ] Check `/play` on a phone over cellular (there is no hand-off to V5 any
  more).
- [x] Home mockups for comparison (2026-12-30): `/play/lab/floor` and
  `/play/lab/spotlight`, LAN-only.
- [x] Owner feedback on the floor and spotlight (2026-12-30): spotlight
  preferred; keep the genre aisles; the floor wastes space. Added
  `/play/lab/arcade`, combining them with a wall view.
- [x] Rebuild the `/play` home as the arcade and remove the mockups
  (2026-12-30), after the owner tried it on a phone and a desktop.
- [x] Deploy the arcade home (2026-12-30): live at `/play` through the public
  edge.
- [ ] Check the arcade home through the public edge on a phone over cellular
  and on a TV.
- [ ] Fill in the 22 missing genres and the placeholder Donkey Kong marquees in
  Admin, so games stand in the right aisle.
- [x] Step 2, focus mode (2026-12-30): `?mode=tv`, `?seat=` or the first
  gamepad press; TV type sizes, full-screen card, D-pad navigation in dialogs,
  Start to play, the search letter picker, and the seat passed on to V5.
- [ ] Try focus mode with a real gamepad on a TV.
- [ ] Consider letting browsers cache artwork (it is served `no-store`), so
  reloads and other devices behind one address do not spend the public edge's
  request allowance again; Admin uploads reuse paths, so it needs a version in
  the URL or revalidation. A control-plane and ADR change.
- [x] Step 3, play screen in `/play` (2026-12-30): Play, Join, Rejoin and
  Watch run the game on the page, with the menu bar, the trouble banner,
  `?debug=1` statistics and the portrait prompt; nothing hands off to V5.
- [ ] Play a real game through `/play` over the public edge: start, join from
  a second device, watch, switch from watching to playing, reconnect, leave;
  on a phone (touch controls, portrait prompt) and with a gamepad (the
  Guide or LT + RT menu).
- [x] Remove every client page but Admin and `/play` (owner's decision,
  2026-12-30; ADR-0012, 2026-12-31): `/client`, `/client-v2` to `/client-v5`
  and `/webrtc-test` redirect to `/play` with their game, seat and TV mode;
  the site root opens `/play`; the shared modules and the logo moved into
  `/play/`. The owner chose to drop V5's attract mode rather than port it.
- [x] Deploy the removal (2026-12-31, `main` at `9990b02`): control-plane
  restart, then the edge `--apply` (see
  [WAN-PROTECTED-EDGE-ACTIVATION.md](operations/WAN-PROTECTED-EDGE-ACTIVATION.md)).
- [ ] Decide whether to delete the unused `attract_settings` table (left in
  place by ADR-0012), and whether `/play`'s fixed 25-second idle period needs
  a setting again (the requirement asks for a configurable one).
- [ ] Find why large-frame games run below full speed on the reference host
  for LAN seats (2026-12-31: Kid Niki 384×256 at 70.33%, Mortal Kombat
  400×254 at 81.04% by MAME's own average speed, with the audio clock
  reanchored hundreds of times; the same Mortal Kombat capped to 256×164 for a
  WAN seat ran at 100%). Measure per-process CPU for MAME and both encoders
  during such a session; meanwhile a per-game stream size in Admin limits LAN
  seats too. See "First real games through `/play`" in
  [HANDOFF.md](HANDOFF.md).
- [ ] Decide the future of `tools/webrtc-gst-test-pattern.py` and the
  experimental test-pattern API, whose `/webrtc-test` page is gone.

### Phase 3 closeout

- [ ] Complete the physical-table observations in
  [PHASE-3-PHYSICAL-CHECKLIST.md](testing/PHASE-3-PHYSICAL-CHECKLIST.md).
- [ ] Run a longer family/party soak and record control ergonomics, audio
  isolation, recovery behavior, and service access observations.
- [ ] Complete the Phase 3 closeout record using
  [PHASE-3-CLOSEOUT-TEMPLATE.md](testing/PHASE-3-CLOSEOUT-TEMPLATE.md).

## Next

### Desktop browser controllers

- [ ] Add visible Gamepad API connection and disconnection status to the browser
  player.
- [ ] Select the first controller that receives input and allow the player to
  choose another connected controller. Today the client uses the first
  standard-mapped gamepad.
- [ ] Add a controller test view with live direction and button indicators.
- [ ] Verify the existing standard mapping with Xbox, PlayStation,
  Switch-style, and representative generic USB/Bluetooth controllers.
- [ ] Add a test that held gamepad input clears when a controller disconnects.
  It should already: gamepad state is re-read on every send. Release on focus
  loss, hidden page, and shutdown is implemented and tested.
- [ ] Evaluate per-controller dead-zone adjustment.
- [ ] Design optional button remapping and persistent controller profiles after
  testing the default mapping.

### Client usability

- [ ] Evaluate whether touch-control placement should be user-adjustable and
  saved per device.
- [ ] Add concise, non-blocking feedback for media loss, input loss, reconnect,
  and recovery without restoring permanent diagnostic text during gameplay.
- [ ] Review keyboard, touch, and gamepad discoverability together so each input
  method has a clear activation path.

### Admin and operations

- [ ] Perform a manual acceptance pass of the redesigned Admin console on
  desktop and mobile browsers.
- [ ] Continue the detailed Admin/Producer backlog in
  [ADMIN-PRODUCER-UI.md](design/ADMIN-PRODUCER-UI.md#outstanding-adminproducer-backlog).
- [ ] Refresh [STATUS.md](STATUS.md) so it reflects the browser clients, WAN
  enrollment, Admin redesign, and current Phase 3 state.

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
