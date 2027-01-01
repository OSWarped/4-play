# 4-Play engineering handoff

Refreshed: 2026-12-31  
Base: `main` at `2f85ce8` (Merge pull request #84 from OSWarped/record-card-admin-deploy)

This is the first document Claude should read. It describes the current
working state, not just the last completed milestone. Verify it with
`git status`, `git branch -a`, and the commands under
[Validation](#validation) before relying on it.

## Executive state

4-Play is well beyond its original feasibility prototype. The current system has:

- a Rust/Axum/SQLite control plane with authenticated, versioned APIs;
- Linux runtime-host discovery, registration, heartbeat, allocation, supervision,
  and failure reporting;
- isolated MAME session runtimes with raw A/V capture, FFmpeg encoding, virtual
  controllers, authenticated UDP input, previews, and cleanup;
- shared-session player slots, reconnect leases, spectators, and session summaries;
- browser-native WebRTC play, LAN/WAN browser enrollment, tester invitations,
  and one browser client, `/play` (Client V6), with touch, keyboard and
  gamepad play; the earlier client pages and V5's configurable attract mode
  were removed by #79 (ADR-0012);
- native/terminal seat clients and Windows launchers;
- an Admin/Producer UI for catalog metadata, artwork, imports, tester access,
  sessions, and system visibility;
- reference Linux/systemd, nginx protected-edge, coturn, firewall, smoke, soak,
  and physical-table operational material.

Phase 1 (feasibility, isolation, orchestration) and Phase 2 (shared-session MVP)
are accepted. Phase 3 reference-table closeout and `/play` physical-device
validation remain open.

**All work from 2026-12-24 to 2026-12-31 is merged into `main`** through pull
requests #12 to #84; no pull request from that work is open. The planning
documents (ROADMAP, STATUS, REQUIREMENTS, TODO) were refreshed against the
vision on 2026-12-31; the ROADMAP opens with where the project stands. The GitHub CLI is
installed on the Windows workstation. The Linux reference host (`blake-web`,
`192.168.20.68`) runs the control plane built from `main` at `a70bbf7` (since
2026-12-31 13:59:10), and the public site `https://arcade.blakemilam.com/`
opens `/play`; the old client pages redirect there (ADR-0012). Several merged
changes still need validation on the reference host or on physical devices;
see below.

## Merged since 2026-12-24

Each item below is in `main`. "Remaining" is validation not yet done.

### Session reconciliation (#28) and reconnect grace (#35)

Sessions that nobody would stop (a vanished browser, a stuck launch, an
unacknowledged stop) are reconciled by the control plane itself. Policy and
rationale: `docs/adr/ADR-0007-session-reconciliation-and-presence-leases.md`;
lease table: `docs/design/PLAYER-SLOTS.md`.

- One participant rule, `session_has_participants` in `store.rs`, for explicit
  leave and periodic reconciliation. Unexpired reconnect grace counts as present.
- Browser players get a 60-second presence lease, renewed on each WebRTC player
  offer and 20-second input-lease renewal (`renew_player_presence` in `lib.rs`).
  A lapsed lease becomes `disconnected` with the reconnect grace. Native seats
  keep no lease.
- Runs in-process every 30 s (`spawn_session_reconciler`). Stuck
  `requested/allocating/starting/ready` sessions stop after 120 s; unacknowledged
  `stopping` becomes `terminated` after 120 s; `unhealthy` is never timed out.
- `PRAGMA user_version = 1` migration clears old, unenforced creator-slot leases.
- Settings: `FOURPLAY_SESSION_RECONCILE_SECONDS`,
  `FOURPLAY_SESSION_TRANSITION_TIMEOUT_SECONDS` (keep above the host's
  `FOURPLAY_STARTUP_MEDIA_TIMEOUT_SECONDS`), `FOURPLAY_SESSION_STOPPING_TIMEOUT_SECONDS`,
  and `FOURPLAY_RECONNECT_GRACE_SECONDS` (1 to 3600 seconds, default 300, the
  grant lifetime).

Remaining: on the reference host, abandon a browser player mid-game and confirm
the session reaches `stopped` and MAME/FFmpeg are reaped; soak a native seat.
Follow-up: a native-seat control-plane presence heartbeat. Until then a native
seat that vanishes without disconnecting keeps its game running.

### Protected WAN Admin (#23), V5 at the root (#34), testers to V5 (#36)

Publishes the Admin console, and only the raw `/api/v1` routes it calls, at
the TLS edge. Decision: `docs/adr/ADR-0008-remote-admin-through-protected-edge.md`.

- `control-plane/server/src/remote_admin.rs`: edge-marked `/api/v1` requests
  must present the optional `FOURPLAY_ADMIN_API_TOKEN`; seat and runtime-host
  tokens are refused there. Unset token means remote Admin is disabled.
- `deploy/nginx/arcade-public.conf.example`: the `/admin` page keeps the
  server-level headers; the Admin API location repeats the full header set,
  because any `proxy_set_header` in a location discards inherited ones. It
  allows 11m bodies, adds the TheGamesDB stage route, and redirects `/` to
  `/client-v5`.
- `deploy/nginx/activate-protected-edge.py` accepts earlier configs as upgrade
  sources.
- After an invitation is accepted, `client-v2/tester-access.js` opens
  `/client-v5`; the WAN tester docs point at `/client-v5`.
- `tools/test-wan-nginx.py`, including the isolated nginx test, passed on the
  reference host on 2026-12-26; its throwaway nginx keeps request bodies in its
  own temp folder so it runs without root.
- `tools/check-local-wan-edge.py` checks that V5 and its assets load, that the
  root redirects to `/client-v5`, and that an unknown V5 path is a 404.
  `tools/test-local-wan-edge.py`, including its real disposable-nginx test,
  passed on the reference host on 2026-12-26.
- A 2026-12-26 run of `sudo python3 tools/check-local-wan-edge.py --run` was
  reported as passing, but no output was kept, and it cannot have passed: the
  check's first step (`verify_host`) stops unless `4play-turn.service` and
  `4play-turn-egress.service` are active, and neither had run since the host
  booted on 2026-12-05. The same check is the gate inside
  `activate-protected-edge.py --apply`, which failed for this reason on
  2026-12-27.
- On 2026-12-27, `sudo python3 deploy/systemd/start-local-only-turn.py --apply`
  started the guarded relay host-only (09:08 local). Its namespace ingress test,
  local UDP and TCP payload and allocation-release checks, and the non-root,
  no-capability confinement check all passed. Both TURN units stay disabled at
  boot and Debian coturn stays masked, so **the relay must be started again
  after every reboot** before the edge check can run. The boot start below
  now does this (confirmed by a reboot on 2026-12-27).
- `sudo python3 tools/check-local-wan-edge.py --run` then passed in full on
  2026-12-27, with every line of output a `PASS:`. It covered the
  application setup, active application/TURN services and guard tables, the
  invitation database and enrollment files; the V5 root redirect and assets,
  Admin, and blocked runtime routes; refusal of the seat and runtime-host
  tokens and of forged trust headers; a real invitation sign-in, then rejection
  straight after revocation. Live nginx, the control plane and the firewall
  were unchanged afterwards.
- That check's throwaway nginx, started as root, handed `/var/lib/nginx`'s
  temp folders to `nobody` (09:09:43), so the live `www-data` workers failed
  on large responses and uploads until `chown -R www-data` restored them
  (09:29). The fixture now keeps its temp folders private (#53).
- **TURN egress defect (ADR-0009).** The relay's `inet fourplay_turn` egress
  table, loaded with TURN, dropped packets that any process sent after closing
  its socket, stalling TCP host-wide; Admin's 200 KB `/api/v1/sessions`
  response stopped at about 114 KB through the edge. TURN was stopped and that
  table deleted the same morning; closed-socket transfers then completed and
  Admin refreshed. The ingress guard table `inet fourplay_turn_local_only` is
  still loaded and is harmless. The fixed policy matches the relay user
  positively (#54).
- Later on 2026-12-27, `upgrade-turn-egress-policy.py --apply` moved both
  staged bundles to the fixed policy, the ingress table was removed, and
  `start-local-only-turn.py --apply` started TURN again (10:07:14) with the new
  egress table loaded. With TURN running, closed-socket loopback transfers
  completed 10/10 (9 of 10 had stalled under the first policy) with no
  retransmit failures or output discards. `tools/check-local-wan-edge.py --run`
  was then rerun: the operator reported every check passing. No output was kept;
  the invitation database shows two test invitations created at 10:07:25 and
  10:08:26, each used once and then revoked, so both runs reached the
  sign-in and revocation steps that follow the TURN and host checks. The
  `/var/lib/nginx` temp folders were left untouched (#53).

Live state, 2026-12-27: the live nginx site
(`/etc/nginx/sites-available/4play-arcade-staging`) is byte-for-byte
`deploy/nginx/arcade-public.conf.example`. Before that it held the earlier
draft Admin block (the activation script's `admin_draft` upgrade source). That
draft's Admin API location set its own `proxy_set_header`, which dropped the
edge headers, so the control plane treated internet Admin API calls as LAN
calls and would have accepted the seat token. A tokenless request showed the
inner seat-token check answering, not the remote gate.

How the template was installed: `--apply` failed at the gate, and
`--apply --restore-staging` then replaced the working site with the 503 page
(about three minutes down). The template was installed with the script's own
`switch(candidate(), verify_public)`, which skips only the local fixture
rehearsal. Every live post-check passed: V4, the tester sign-in page,
`/client/app.js` and `/admin` returned 200; runtime routes returned 404; the
Admin API returned 401 and refused the seat and runtime-host tokens; bootstrap
and the client API required tester access. Afterwards `/` redirected to
`/client-v5`, V5 and its assets loaded, `/client-v5/unknown` returned 404, and
`/api/v1/games` answered "remote administration requires the Admin API token".
`FOURPLAY_ADMIN_API_TOKEN` was then set in `/etc/4play/4play.env` (and replaced
once after it was exposed), and the control plane restarted; an Admin sign-in
through the public hostname from the home network worked and the catalog
refreshed once the egress table was gone. The file from
before the 2026-12-26 hand edit is still beside it as
`4play-arcade-staging.pre-v5`.

Remaining: the phone browser check in `docs/operations/WAN-PROTECTED-EDGE-ACTIVATION.md`; Admin
login, an artwork upload and a game-import chunk over cellular.

The template's Admin allowlist gained `/api/v1/attract` (#56). On 2026-12-27 at
10:17:49 `sudo python3 deploy/nginx/activate-protected-edge.py --apply` upgraded
the live site to it, with TURN running: its gate ran the edge check (its test
invitation was used and revoked), and afterwards the live file equalled the
template (`bf40e9f6…`), `/api/v1/attract` returned the remote gate's 401, and
`/`, `/client-v5`, `/admin` and the runtime-route block behaved as before.

TURN boot start (ADR-0010): `deploy/systemd/install-turn-boot-start.py --apply`
copies the 17 files the guarded start loads into a root-owned
`/usr/local/lib/4play-turn-boot` and enables `4play-turn-boot.service`, which
runs `start-local-only-turn.py --apply` at boot with all its checks, retrying
only while nothing has been changed on the host. The relay units stay disabled.
`tools/test-turn-boot-start.py` and `systemd-analyze verify` of the unit pass on
the reference host. It was installed there at 12:09 on 2026-12-27 (17 files,
each matching its receipt and `7151bf2`). On the reboot at 12:16 the unit failed
within a second: the wrapper's `run()` always passed `timeout=60` and the
attempt passed `timeout=300`, a `TypeError` raised before the first attempt
(confirmed in the unit's journal), so no table was loaded and TURN stayed off.
The test had replaced `run()` with a stub; the fix (#59) lets callers set the
timeout and tests through `subprocess.run`. TURN was then started by hand (12:21:15) with
`start-local-only-turn.py --apply`, every check passing.

After #59 the copy was reinstalled (21:32:54; 17 files matching their receipt
and `8a57a56`) and the host rebooted (up at 21:33:36). The unit's journal shows
attempts 1 and 2 (21:33:41, 21:33:51) failing at the listener check with
`Cannot assign requested address` (the LAN address was not up yet, and nothing
had been loaded), then attempt 3 (21:34:01) passing every commissioning check.
TURN and its egress unit were active at 21:34:04 and the unit exited 0 at
21:34:05; `4play-turn.service` is still disabled. `sudo python3
tools/check-local-wan-edge.py --run` then passed in full, and the
`/var/lib/nginx` temp folders stayed owned by `www-data`. **TURN now starts by
itself after a reboot.**

### Browser back navigation (#15)

- `client/app.js`: browser back and mobile swipe-back leave the game (one
  history entry, consumed once); `pagehide` sends best-effort keepalive
  release/spectator-delete requests.
- `tools/test-browser-media-lifecycle.cjs` loads the real history helpers and
  covers the history behavior; it no longer hangs.

Remaining: iOS Safari and Android Chrome back/swipe-back, background/foreground,
rotation, input release, repeated enter/leave, and back/forward-cache restore
(`pagehide` also fires there and may release the slot of a page that returns).

### Client V5 touch layout (#16)

`client-v5/styles.css` fixes the joystick to an 8.5rem zone, puts system
buttons in a three-column grid, and gives portrait controls their own row. The
browser player's "Leave game" becomes "Back to games". `browser_seats.rs` asset
tests pin the CSS. Remaining: phone sizes, safe areas, and both orientations.
Client V4 stays served as the fallback.

### Client V6 proposal (#63) and V5 quick fixes

- `docs/design/CLIENT-V6.md` proposes one standalone player page for phones
  and venue screens; its open questions await the owner.
- V5 quick fixes: cards show player count and LIVE chips again; the details
  line says "1 player" (shared `client/app.js`, so every client); the search
  placeholder is "Search"; Filters shows a caret; the shadow box beside Start
  is gone; the play screen's heading and receiver statistics show only with
  `?debug=1`. `tools/test-client-v5-quick-fixes.cjs` covers them; they were
  also checked in headless Chrome against the live LAN page.
- Deployed 2026-12-27: the previous binary (built from `81753aa`) was saved as
  `~/4play-backups/control-plane-server-main-81753aa`; a release build from
  `05e8cf3` passed a loopback test-start on port 8091 against a copy of the
  database with throwaway tokens, and `4play-control-plane.service` was
  restarted at 22:15:18. On port 8080 and through the public edge the V5
  stylesheet, script and `client/app.js` carry the fixes, and the live page
  rendered them at phone and desktop sizes.

### Client V6 home mockups (`/play/lab/`)

- After trying `/play`, the owner asked for something richer and less
  overwhelming. Two LAN-only mockups compare the result of that brainstorm:
  `/play/lab/floor` (an arcade floor of cabinets as home) and
  `/play/lab/spotlight` (one big game as home, with the floor one tap away).
  See "Home mockups" in `docs/design/CLIENT-V6.md`. `?demo=live` shows two
  labelled pretend sessions.
- Deployed on 2026-12-30: the previous binary (built from `e82996e`) was saved
  as `~/4play-backups/control-plane-server-main-e82996e`, a release build from
  `1a60c16` passed a loopback test-start on port 8091, and the service was
  restarted at 10:31:47. The edge is unchanged, so the mockups are LAN-only.
- The owner preferred the spotlight, liked the floor's genre aisles, and found
  the floor's space wasted. A third mockup, `/play/lab/arcade`, combines them:
  spotlight art on top, genre filters, a row of cabinets, and a wall view.
- Deployed on 2026-12-30: the previous binary (built from `1a60c16`) was saved
  as `~/4play-backups/control-plane-server-main-1a60c16`, a release build from
  `11ad4b9` passed a loopback test-start on port 8091, and the service was
  restarted at 11:11:41. `/play/lab/arcade` rendered from the live server on a
  TV and on a phone held upright and sideways, in row and wall views; it
  returns 404 through the public edge.
- The owner liked the arcade much better and asked for A–Z by default with
  other orders. The arcade now has a Sort menu (A–Z, Most played, Newest,
  Oldest, Most players). "Most played" reads a new catalog field,
  `recent_sessions`, counted by the control plane over 30 days of sessions
  that started (ADR-0011). It is 0 until the control plane is rebuilt, so
  that order reads A–Z on an older server.
- The owner preferred the wall, so the wall is now the main view, beside a
  spotlight panel (a band on top on upright phones). Seeded placeholder art,
  meaning SVGs that say "4-Play placeholder", is hidden in favour of the
  generated marquees.
- Deployed on 2026-12-30 from the `play-lab-sort` branch (`7e9fa23`). It was
  built in a box worktree, `~/src/4-play-lab`, into the shared target. The
  previous binary was saved as
  `~/4play-backups/control-plane-server-main-11ad4b9`. The service was
  restarted at 15:02:58.
- The panel then became a fact sheet: the arcade flyer (artwork image, full
  size on tap), a spec list from the metadata and runtime profile, characters
  from the player slots, and the control notes. The card repeats it for phones.
- Deployed on 2026-12-30 from the branch at `253f5b6` (backup
  `control-plane-server-play-lab-sort-7e9fa23`, restarted at 15:29:34).
  Then: a full-height panel with a large flyer (the original image on wide
  screens), the flyer on sideways phones, fades at the wall's edges, and
  "Seat open" badges.
- Deployed on 2026-12-30 from the branch at `16c3931`. The previous binary
  (built from `253f5b6`) was saved as
  `~/4play-backups/control-plane-server-play-lab-sort-253f5b6`. A release build
  passed a loopback test-start on port 8091, and the service was restarted at
  15:46:44. It runs sha256 `47a44816…`. The branch merged as `843b5e4` (#72)
  with no code change after `16c3931`, so the running binary matches `main`;
  `~/src/4-play` is at `843b5e4` and the build worktree was removed. The lab
  pages still return 404 through the public edge.
- The owner tried it on an iPhone and a desktop and asked for the `/play` home
  to be rebuilt to match. Done on the `play-arcade-home` branch: `/play` is now
  the arcade (see "Home rebuilt as the arcade" in `docs/design/CLIENT-V6.md`),
  and `/play/lab/` and its tests are gone. The edge already allows `/play` and
  its two assets, so deploying the control plane makes the arcade public.
- Deployed on 2026-12-30 from the branch at `b7973a6`. The previous binary
  (built from `16c3931`, the same code as `603743b`) was saved as
  `~/4play-backups/control-plane-server-main-603743b`. A release build, made in
  a box worktree (`~/src/4-play-arcade`) into the shared target, passed a
  loopback test-start on port 8091 against a copy of the database with
  throwaway tokens. The service was restarted at 16:39:44 and runs sha256
  `ed2612e1…`. On port 8080 and through the public edge, `/play` serves the
  arcade and the new script, `/play/lab/*` returns 404 and `/client-v5` still
  returns 200; the journal shows no errors. The branch merged as `a74f727`
  (#74) with no code change after `b7973a6`, so the running binary matches
  `main`; `~/src/4-play` is at `a74f727` and the build worktree was removed.
- Next: check `/play` through the public edge on a phone over cellular and on
  a TV.
- V6 step 2, focus mode, merged in #76 (see "Step 2 as
  built" in `docs/design/CLIENT-V6.md`): `?mode=tv`, a `?seat=` address or
  the first gamepad press switch to TV type sizes, a full-screen card, D-pad
  movement inside dialogs, Start to play and a letter picker for search; a
  tap or click switches back. It needs a control-plane deploy and a check with
  a real gamepad on a TV.
- Deployed on 2026-12-30 from that branch at `49d1a08`: the previous binary
  (built from `b7973a6`, the same code as `a7f81a0`) was saved as
  `~/4play-backups/control-plane-server-main-a7f81a0`, a release build passed
  a loopback test-start on port 8091, and the service was restarted at
  17:13:20 (sha256 `a67c5e7b…`). Through the public edge the owner then saw
  artwork fail with 429 Too Many Requests: the edge's limit (10 a second per
  address, burst 120) and `no-store` artwork, with no retry in the page. The
  same branch now paces and retries artwork (see "Artwork and the edge's
  request limit" in `docs/design/CLIENT-V6.md`); that needs another deploy.
- Deployed on 2026-12-31 from that branch at `83bda00` (the artwork fix): the
  running `49d1a08` binary was saved as
  `~/4play-backups/control-plane-server-play-focus-mode-49d1a08`, a release
  build passed a loopback test-start on port 8091, and the service was
  restarted at 07:39:02 (sha256 `2bdfb11f…`). `/play` and its assets answered
  200 on port 8080 and through the public edge; the journal had no errors.
- V6 step 3, the play screen, merged in #77 (see "Step 3 as built" in
  `docs/design/CLIENT-V6.md`): Play, Join, Rejoin and Watch run the game on
  `/play` through an injectable `createPlayer`, ported from the seat client's
  media path, with its lifecycle guarantees in `tools/test-client-v6-play.cjs`.
  It needs no edge change.
- Deployed on 2026-12-31 from `main` at `f4926b7` (#76 and #77 merged): the
  running `83bda00` binary was saved as
  `~/4play-backups/control-plane-server-play-artwork-pace-83bda00`, a release
  build passed a loopback test-start on port 8091 (a copy of the database,
  throwaway tokens; the page, scripts, browser-seat bootstrap, games, active
  sessions and media configuration answered, no log errors), and the service
  was restarted at 08:27:14 (sha256 `c05b16d3…`). On port 8080 and through
  the public edge `/play` serves the play screen and the shared `/client/`
  scripts; the journal had no errors. The first build went to
  `~/src/4play-target`, but the unit runs
  `~/src/4-play/target/release/control-plane-server`, so an 08:24:02 restart
  came back on `83bda00`; build into `~/src/4-play/target`. No real game has
  been played through the play screen yet.
- Decided by the owner on 2026-12-30: remove every client page but Admin and
  `/play`. On 2026-12-31 they chose to drop V5's attract mode rather than
  port it. Done in #79 (ADR-0012, "The old client
  pages removed" in `docs/design/CLIENT-V6.md`):
  - `/`, `/client`, `/client-v2` to `/client-v5` and `/webrtc-test` answer
    `302` to `/play`, keeping only a valid `game`, `seat` and `mode=tv`; the
    old files answer 404.
  - `/play` loads its own `input.js`, `media.js`, `spectator.js`,
    `carousel.js`, `seat.js` (the V2 adapter's useful part) and logo. The
    browser-seat API keeps its `/client-v2/` paths and cookie path.
  - V5's attract is gone: `FOURPLAY_ATTRACT_*` is no longer read,
    `/api/v1/attract` and Admin's panel and per-game priority are removed,
    and `attract_priority` left `GameMetadata` (stored values still read).
    The `attract_settings` table is left in place, unread.
  - The edge template opens `/play` at the root and routes its scripts;
    `activate-protected-edge.py` accepts the installed site (`4b2e33e6…`,
    matched against `/etc/nginx/sites-available` on 2026-12-31) as an
    upgrade source.
  - **Deploy order:** restart the control plane, then run the edge `--apply`
    at once; public `/play` cannot load its scripts in between. See
    `docs/operations/WAN-PROTECTED-EDGE-ACTIVATION.md`.
- Deployed on 2026-12-31 from `main` at `9990b02` (#79 merged). The first
  attempt went wrong: the service was restarted at 09:04:27 before the new
  build existed, so it came back on `f4926b7`, and the edge `--apply` refused
  because the running control plane did not serve `/play/seat.js`; nothing
  changed. Then the running `f4926b7` binary was saved as
  `~/4play-backups/control-plane-server-play-screen-f4926b7`, a release build
  into `~/src/4-play/target` passed a loopback test-start on port 8091 (a
  copy of the database, throwaway tokens: `/play` and its assets 200, the
  root and old pages `302` to `/play` with only `game`, `seat` and `mode=tv`,
  old files 404, bootstrap, games, active sessions and media configuration
  answered, the attract proxy 403, no log errors), the service was restarted
  at 09:12:29 (sha256 `60c218bc…`) and the edge `--apply` installed the
  template at 09:12:34 (sha256 `ca4c7fdd…`, equal to the repository's).
  Through the public edge `/` and `/client-v5?seat=lobby&game=tmnt` answer
  `302` to `/play` (keeping the seat and game), `/play` and its eight assets
  200, and the old files and `/api/v1/attract` 404; the journal had no
  errors. The previous site is not kept as a file in `sites-available`;
  `before_removal()` in `activate-protected-edge.py` rebuilds it byte for
  byte.
- First real games through `/play`, 2026-12-31 (owner's report and the
  runtime host's session logs, `/tmp/4play/host-agent/<session>.log`):
  - An iPad on `192.168.10.0/24`, which the control plane treats as a WAN
    seat, played Mortal Kombat with no audio, video or input lag. That session
    was capped to 256×164 (`apply_wan_streaming_limit`) and MAME reported
    100% speed.
  - The Windows workstation on `192.168.20.0/24` (a LAN seat, native size)
    heard significant audio lag in several games. MAME's own average speed
    shows why for the larger frames: Kid Niki at 384×256 ran at 70.33% and
    Mortal Kombat at 400×254 at 81.04%; the publisher then reanchored the
    late audio clock 259 and 207 times (each about 100 ms). Every game at
    320×224 or smaller ran at 98.6–100% with no reanchors, audio and video
    starting 6–23 ms apart and no dropped audio. The workstation was also
    heavily loaded (four weeks' uptime, many background apps), which may
    explain lag in the full-speed games.
  - Cause, found 2026-12-31: not the workstation (the slowdown returned after
    its reboot) and not host CPU (MAME used about half a core). The session
    runtime's FIFO reader slept 2 ms whenever the video pipe was empty, while
    MAME filled the default-size pipe and blocked, up to about eight times per
    384×256 frame. Smaller frames needed fewer refills, so the WAN cap hid it.
  - Fix (#86): the reader in `media_bridge.rs` waits with `poll`
    and asks for a video pipe that holds a whole frame. Old and fixed runtimes
    compared on the reference host in private native-size sessions of about 30
    seconds, by MAME's average speed: Kid Niki 80.81% to 100.00%, Mortal
    Kombat 89.48% to 99.30%, Die Hard 70.23% to 97.66%. Those runs had no
    browser publisher.
  - Deployed 2026-12-31 without a service restart: only
    `target/release/session-runtime` was replaced (sha256 `91fbc618…`); the
    old binary is `~/4play-backups/session-runtime-before-pipe-fix-3b79100`.
    The owner then played Kid Niki at 384×256 from the workstation as a LAN
    seat: 55.04 fps against a 55.02 target, no audio clock reanchors and no
    dropped audio in over 100 seconds (39 fps and over 400 reanchors before).
    Mortal Kombat and Die Hard still need the same LAN replay.
- The details card and touch controls (#82) and the Admin image board and
  TheGamesDB saving (#83), deployed 2026-12-31 from `main` at `a70bbf7`: the
  running `9990b02` binary was saved as
  `~/4play-backups/control-plane-server-remove-old-clients-9990b02`, a release
  build passed a loopback test-start on port 8091 (a copy of the database,
  throwaway tokens: the new `/play` card and touch code, `/admin/image-board.js`
  and the import-on-save code served; `/play`, the redirects, bootstrap, the
  76-game catalog, active sessions and media configuration answered; no log
  errors), and the service was restarted at 13:59:10 (sha256 `88ddef27…`).
  Through the public edge `/play`'s new stylesheet and `/admin/image-board.js`
  are served without an edge change; the journal had no errors. Not yet tried
  by the owner: the card on this PC and the iPad, and a real TheGamesDB import
  through the new editor.

### Client V6 browse at `/play`

- Step 1 of `docs/design/CLIENT-V6.md`: a standalone page at `/play` with home
  rows (Playing now, Best with friends, genres), cards with LIVE, player and
  "Touch OK" chips, a details panel or bottom sheet, search, and an All games
  grid with genre and sort. It reuses the V2 adapter unchanged for sign-in and
  API paths. Start, Join and Watch hand off to `/client-v5?game=<id>`, which
  opens that game's details in V5; the site root still opens V5.
- The edge template and `activate-protected-edge.py` add the four exact
  `/play` routes; the live site (`bf40e9f6...`) is an accepted upgrade source.
  `tools/check-local-wan-edge.py` checks they load and that `/play/unknown` is
  a 404.
- The control plane serving `/play` was deployed on 2026-12-29: the previous
  binary (built from `05e8cf3`) was saved as
  `~/4play-backups/control-plane-server-main-05e8cf3`, a release build from
  `e82996e` passed a loopback test-start on port 8091, and the service was
  restarted at 18:44:50. `/play` returns 200 on port 8080.
- The first `--apply` that day rolled back: its readiness wait polled
  `/client-v4`, which both configurations serve, so an old nginx worker
  answered the `/play` check with 404. The wait now polls `/play` (#67).
- Rerun with that fix, `--apply` installed the template at 19:08:35 on
  2026-12-29 (live site sha256 `4b2e33e6...`, equal to the template). Through
  the edge, `/play` and its assets return 200 with `no-store` and
  `X-Frame-Options: DENY`; `/play/unknown` and runtime routes return 404; the
  root still redirects to `/client-v5`; the raw Admin API returns 401 without
  the Admin token; and the client API and bootstrap return 401
  `tester_access_required` until an invitation is redeemed.
- Remaining: try `/play` on a phone over cellular, including Start landing on
  the game's details in V5.

### Controller support in `/play` (#87, deployed 2027-01-01)

- One chosen gamepad per page, a Controllers panel with a live test view, and
  connection messages; see "Controllers" in `docs/design/CLIENT-V6.md`. Only
  existing `/play` files changed, so the public edge needed no change.
- Deployed on 2027-01-01 from `main` at `b718277`: the running binary was saved
  as `~/4play-backups/control-plane-server-before-controllers-e5accc7`, a
  release build passed a loopback test-start on port 8091 (a copy of the
  database, throwaway tokens), and the owner restarted the service at 09:41:36
  (sha256 `98ee0833…`). `/play` and its assets match `main` on port 8080 and
  through the public edge. In headless Chrome on port 8080 the panel found a
  simulated controller, lit its button and reported the disconnect.
- The host checkout is at `b718277`, so it includes the media reader fix (#86).
- Not yet tried: physical controllers, and a game played on this build.

### Connection messages in `/play` (#89, deployed 2027-01-01)

- Messages when a game's connection, controls, picture or sound comes back, a
  separate banner for a connection the browser may still recover, and a banner
  when only the sound stops; see "Trouble" in `docs/design/CLIENT-V6.md`. Only
  existing `/play` files changed, so the public edge needed no change.
- Deployed on 2027-01-01 from `main` at `9d6f100`: the running binary was saved
  as `~/4play-backups/control-plane-server-main-b718277`, a release build passed
  a loopback test-start on port 8091 (a copy of the database, throwaway
  tokens), and the owner restarted the service at 09:58:47 (sha256
  `2dbf3323…`). `/play` and its assets match `main` on port 8080 and through
  the public edge; the journal had no errors.
- Not yet tried: a game on this build, and a real network drop.

### Input-lease retry in `/play` (#91, deployed 2027-01-01)

- A lease renewal that fails on the way is retried every 5 s within the
  server's 60 s instead of dropping the controls at once; see "The controls'
  lease" in `docs/design/CLIENT-V6.md`. Only `/play/app.js` changed.
- Deployed on 2027-01-01 from `main` at `712eb41`: the running binary was saved
  as `~/4play-backups/control-plane-server-main-9d6f100`, a release build passed
  a loopback test-start on port 8091 (a copy of the database, throwaway
  tokens), and the owner restarted the service at 10:08:11 (sha256
  `e828d39e…`). `/play` and its assets match `main` on port 8080 and through
  the public edge; the journal had no errors.
- First game on this build: Golden Axe on the LAN at 60.1 fps, its renewals
  accepted, no audio reanchors. No failed renewal has been seen for real yet.
- Restarting the control plane also restarts the runtime host agent, which
  requires it, and that ends running games (`runtime_lost`). Check
  `active_sessions` in the agent's heartbeat first.
- NFL Blitz 2000 on the LAN, after the media reader fix: 55.6 fps of about 57,
  43 audio reanchors in 3 minutes. Cause: the processor governor, see below.

### Native-size WAN streams and processor setting (#93, deployed 2027-01-01)

- Streams to seats outside the LAN keep the game's size up to 640 pixels wide
  (the cap was 256), video bitrates rise from 0.7-1.4 to 2-4 Mbps for every
  seat, and `/play` enlarges the picture without smoothing. The owner's upload
  is 800 to 900 Mbps; the relay allows 3 MB/s per allocation. No edge change.
- Deployed on 2027-01-01 from `main` at `f2f8303`: the running binaries were
  saved as `~/4play-backups/control-plane-server-main-712eb41` and
  `runtime-host-agent-main-712eb41`; the new pair passed a private run together
  (database copy, throwaway tokens, one real MAME session); the owner restarted
  at 10:48:59 (sha256 `f4224ae2…` and `f3d82784…`) and enabled the unit.
- Owner's games through the public address that day (seat address
  `192.168.20.1`), all with no audio reanchors: Alien vs. Predator and Marvel
  Super Heroes vs. Street Fighter at 384x224, 100%; NFL Blitz 2000 at 640x480,
  99.98% over 101 s; Tekken 3 at 640x480, 100% over 61 s. Blitz left a third or
  more of the processor free. "Very smooth and the picture was great."
- NFL Blitz 2000 in a real match, 2027-01-01, alternating 30 s with the
  `powersave` governor's own clock (2.5-2.7 GHz) and 30 s with one spare core
  kept busy to hold it at 3.9 GHz: 96-97% speed and 9 to 11 audio reanchors
  each, against 100% and none. `4play-cpu-performance.service` sets the
  `performance` governor at boot. The owner set it by hand that day; a restart
  of the host undoes that until the unit is installed.

### Native size for every game (#94, deployed 2027-01-01)

- The catalog no longer shrinks NFL Blitz 2000, Tekken 3 and Spider-Man, which
  it did while the media reader stall and the processor governor held them
  back. The other 73 games' defaults already matched MAME. Admin's stream size
  still overrides a game.
- Deployed on 2027-01-01 from `main` at `b4040d5`: the running agent was saved
  as `~/4play-backups/runtime-host-agent-main-f2f8303`, and the owner restarted
  at 11:12:44 (sha256 `f6809104…`). All 76 defaults match MAME. Golden Axe: The
  Revenge of Death Adder (`ga2u`) still streamed at 256x138 from its saved
  Admin size. A second Tekken 3 game at 640x480 held 100% over 137 s.
- Since then Spider-Man held 100% over 75 s at 416x224 in a real game, and `ga2u`
  streams at 416x224 (its Admin size was cleared).

### Black picture on the iPhone: smaller video packets (#96, deployed 2027-01-01)

- Video RTP packets are at most 1,200 bytes instead of 1,400. VPNs and some mobile
  networks silently drop the larger ones, leaving sound and controls but no picture.
  Evidence and test: [Safari record](testing/SAFARI-BROWSER-MEDIA.md).
- Only the publisher script changed. Each new game starts it afresh from
  `~/src/4-play/tools`, so updating that checkout deploys it: no build or restart.
- Confirmed by the owner: Aliens shows its picture on the iPhone, over the same kind
  of outside address as the games that stayed black.

### Configurable attract mode (#17, #37 to #47) — removed by ADR-0012

Removed with V5 by #79 (deployed 2026-12-31); kept here as history.
Client V5's attract mode reads server settings from the page. Admin saves
overrides through `/api/v1/attract` (the `attract_settings` table), and V5
fetches them through the browser-seat proxy, `/client-v2/api/attract`, every
60 s.

- Settings: `FOURPLAY_ATTRACT_IDLE_SECONDS` (0 off, or 5 to 3600, default 45),
  `FOURPLAY_ATTRACT_SLIDE_SECONDS`, `FOURPLAY_ATTRACT_TRANSITION`,
  `FOURPLAY_ATTRACT_TRANSITION_MS`, `FOURPLAY_ATTRACT_EASING`, and
  `FOURPLAY_ATTRACT_ORDER`.
- Admin's Attract mode panel overrides those, chooses which games show, and
  sets slide priorities: per game (game editor), per seat (named with
  `?seat=<name>` in the seat URL), and in time windows with optional days and
  dates, including dates that repeat every year. A seat's priority beats a time
  window's, which beats the game's own.

Remaining: none; the editors were removed before being exercised in a real
browser.

### Admin asset upload test (#20) and doc refreshes (#12 to #14, #18, #19, #21, #22, #24 to #27, #29 to #33)

The asset upload test's fake form gained `dataset`; the test suite now passes in
full. The doc refreshes brought the README, STATUS, ROADMAP, TODO, SECURITY,
architecture, requirements, design, ADR, experiment, operations, and testing
docs up to date.

## Validation

Windows, 2026-12-26, on `main` at `4873a32`:

| Command | Result |
|---|---|
| `cargo test -p control-plane-server` | 132 + 2 + 3 pass, no warnings |
| `node --test tools/test-*.cjs` | 139/139 pass across 14 files, in about 4 seconds |
| `python tools/test-wan-nginx.py` | static tests pass; isolated nginx test skipped (needs Linux nginx) |
| `python tools/test-local-wan-edge.py` | pass; real disposable-nginx test skipped (needs Linux) |
| `cargo fmt --all -- --check` | pre-existing hunks remain in older code (`lib.rs` thumbnails, `store.rs` WAN streaming limit, `browser_seats.rs` asset test), plus drift in `runtime/host-agent` and `runtime/session-runtime`; left alone deliberately |

`cargo test --workspace` is expected to fail on Windows: `runtime/session-runtime`
uses Unix-only APIs. Run the full workspace on Linux; do not weaken runtime
behavior to make it compile on Windows.

Done on the reference host, 2026-12-26: the control plane built from `main` and
restarted; Admin, V5, the tester sign-in page, and the catalog served; and the
isolated nginx test passed. On 2026-12-27 the live nginx site was brought in
line with the template and its live post-checks passed, the guarded TURN relay
was started host-only, and `tools/check-local-wan-edge.py --run` passed in
full; TURN was then stopped because of the egress defect (ADR-0009), its
policy upgraded, and TURN restarted, after which the edge check was rerun.
The TURN boot start was installed, and after a reboot it started TURN by itself
on its third attempt; the edge check then passed in full.
Not yet done there:
`cargo test --workspace`, the reconciliation abandonment check,
real-browser or mobile-device checks, and the physical table.

Windows note: `git show <rev>:<path>` prints files with CRLF line endings on
this machine (`core.autocrlf=true`), so it can make LF blobs look like CRLF.
Use `git cat-file -p <rev>:<path>` to inspect stored bytes.

## Architecture in one pass

```text
Browser/native seat
  |  HTTPS control, enrollment, signaling
  v
Control plane (Axum + SQLite) <---- heartbeat/catalog/state ---- Runtime host agent
  |                                                            |
  | scoped allocation/grants                                   | supervises
  |                                                            v
  +---- WebRTC signaling ------------------------------> Session publisher
                                                               |
Browser seat <== WebRTC VP8/Opus + input data channel ====== (publisher)
Native seat  <== UDP MPEG-TS H.264/AAC + UDP input ======== Session runtime
                                                               |
                                      MAME <-> raw A/V FIFOs, uinput controller
```

The control plane is authoritative for catalog visibility, host liveness,
allocation, session lifecycle, slots, grants, tester access, and Admin state.
The host agent is authoritative for local capabilities and process supervision.
Each session runtime owns its MAME/FFmpeg processes, transient filesystem,
controller, ports, media bridge, and cleanup. Shared protocol crates define the
wire/domain types. Seats may render/cache/recover, but do not own game state.

Launch path: a seat calls `POST /api/v1/sessions`; the store allocates a host,
ports, an input token, and player slots (creator occupies slot 1). The host
agent polls its assignments (`runtime/host-agent/src/lib.rs`
`reconcile_sessions`), starts `session-runtime` with server-built arguments
(`runtime.rs` `ensure_started`), and reports `starting`, then `ready` and
`active` in one pass. The WebRTC publisher reads the runtime's raw media pipes;
the browser signals through `/sessions/{id}/webrtc/offer`. On `stopping` the
agent stops the runtime and reports `stopped`; it also stops any process no
longer assigned. Heartbeat loss moves sessions to `runtime_lost`.

## Code map

- `control-plane/server/src/lib.rs`: main router, API handlers, auth boundary,
  session/catalog/Admin/media endpoints, and many integration-style tests.
- `control-plane/server/src/store.rs`: SQLite schema/persistence and transactional
  allocation, lifecycle, slots, grants, reconciliation, and metadata policy.
- `control-plane/server/src/browser_seats.rs`: LAN/WAN browser enrollment,
  cookie identity, scoped proxy, `/play` and its assets, and the redirects
  from the removed client pages.
- `control-plane/server/src/remote_admin.rs`: edge Admin-token gate.
- `control-plane/server/src/{tester_access,wan_media,wan_testers,thegamesdb,game_imports}.rs`:
  bounded security-sensitive subsystems.
- `control-plane/server/static/`: embedded Admin, `/play`, and the tester
  sign-up page (`client-v2/tester-access.*`).
- `runtime/host-agent/`: Linux host capability/catalog discovery, assignment poll,
  session process supervision, previews, and WebRTC publisher integration.
- `runtime/session-runtime/`: Linux-only MAME lifecycle, media FIFOs/queues,
  encoding, network input, virtual controllers, and teardown.
- `shared/control-protocol/`: public control-plane types and lifecycle enums.
- `shared/input-protocol/`: authenticated controller-state packet format.
- `clients/seat-client-core/`: shared seat state and input logic.
- `clients/seat-client-native/`, `clients/seat-client-runtime/`, `clients/seat-input/`:
  packaged/native, terminal, and Windows development clients.
- `deploy/systemd/`, `deploy/nginx/`, `deploy/windows/`: reference deployment.
- `tools/`: smoke/soak/security checks, WebRTC publishers, catalog/import tools.

## Documentation routing

- Product intent: `docs/VISION.md`, `docs/requirements/REQUIREMENTS.md`.
- Current queue: `docs/TODO.md`; milestone history: `docs/ROADMAP.md`.
- Boundaries/model: `docs/architecture/` and accepted decisions in `docs/adr/`.
- Feature intent: `docs/design/` (especially browser media, UI workflow, input,
  Admin/Producer, catalog, player slots, and signaling).
- Deployment/operator truth: `docs/operations/` and `deploy/*/README.md`.
- Evidence and repeatable checks: `docs/testing/`; experiments: `docs/experiments/`.
- Historical summaries: `README.md`, `docs/STATUS.md`, `docs/FOUNDATION-SUMMARY.md`.

When documentation conflicts, use this priority: current code and tests; dated
accepted validation/operations record; accepted ADR; current TODO; architecture
and requirements; status/README; early foundation documents.

Known drift, not yet fixed: none recorded as of 2026-12-26. The doc refreshes
merged that day replaced the earlier list.

## Recommended continuation order

1. On the Linux reference host: full `cargo test --workspace`, the phase/WAN
   smoke tests, and the reconciliation abandonment check.
2. The live nginx site matches the template, and the full local edge check
   passed again with the upgraded TURN egress policy (2026-12-27). Run the
   phone browser check in
   `docs/operations/WAN-PROTECTED-EDGE-ACTIVATION.md` and test remote Admin
   over cellular. TURN starts by itself after a reboot (ADR-0010); if the edge
   check reports it inactive, read `sudo journalctl -b -u
   4play-turn-boot.service`. After pulling TURN tool changes, rerun
   `sudo python3 deploy/systemd/install-turn-boot-start.py --apply`.
3. The old-page removal (ADR-0012) is deployed (2026-12-31). The iPad played
   Mortal Kombat cleanly on 2026-12-31; still play through `/play` on a phone
   over cellular and with a gamepad on a TV, check the back-navigation and
   Rejoin paths. Replay Mortal Kombat and Die Hard at native size from a LAN seat
   with the deployed pipe-reader fix (see "First real games through `/play`").
4. Record `/play` acceptance (V4 and V5 are gone; there is no fallback page).
5. Complete the Phase 3 physical checklist, family/party soak, and closeout record.
6. Follow-up: native-seat control-plane presence heartbeat (ADR-0007).

## Known sharp edges

- The control-plane binary embeds static assets; changing JS/CSS requires rebuild
  and service restart, followed by a hard refresh.
- WebRTC/session port relationships and firewall ranges are configuration-coupled;
  read comments in `deploy/systemd/4play.env.example` before changing pools.
- The protected edge intentionally exposes a narrow route set. A regex change can
  accidentally publish runtime or operator capabilities, and any
  `proxy_set_header` in a location silently drops the server-level header set.
- Browser credentials, server API bearer tokens, the Admin API token, tester
  invitations/admissions, TURN credentials, and per-session grants are distinct
  security domains.
- MAME catalog/runtime metadata is host-discovered and allowlisted; presentation
  metadata must not become an arbitrary launch channel.
- Preview failure must never block start/join/play.
- The TURN boot start runs a root-owned copy of the TURN tools, not the
  checkout. After pulling TURN tool changes or upgrading the bundle, rerun
  `install-turn-boot-start.py --apply`, or TURN stays stopped after the next
  reboot (ADR-0010).
- Explicit leave, temporary disconnect, presence-lease expiry, spectator
  presence, host loss, and stuck lifecycle transitions have different shutdown
  semantics (ADR-0007).
- Browser tests evaluate slices of `static/client/app.js` and
  `static/admin/app.js`; a helper added outside a slice must be loaded or faked
  by the test.
- Game assets and imports are path-, type-, and size-bounded. Preserve traversal,
  MIME/signature, overwrite, and staging safeguards.

## Definition of a safe handoff from here

Before declaring work complete: tests for its policy pass; Linux and
browser/device behavior is validated where required; operational/security docs
match deployed routes and environment variables; no secrets or copyrighted game
content appear in the diff; unrelated working-tree changes remain intact; and
the next engineer can identify the exact accepted commit and remaining TODOs.
