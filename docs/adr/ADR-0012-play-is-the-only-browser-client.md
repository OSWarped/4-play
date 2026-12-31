# ADR-0012: `/play` is the only browser client; Client V5's attract mode is removed

- Status: Accepted
- Date: 2026-12-31

## Context

The browser client grew in layers: the seat client at `/client`, then V2 to V5
at `/client-v2` … `/client-v5`, each adding scripts over the one before, plus
the `/webrtc-test` diagnostics page. Client V6 (`/play`) was written as a
standalone page and, since #77, runs the game itself (see
`docs/design/CLIENT-V6.md`). On 2026-12-30 the owner decided to keep only
Admin and `/play`, send the old addresses to `/play`, and open `/play` at the
site root. On 2026-12-31 they decided not to port V5's attract mode.

V5's attract mode was more than a page feature. It had six
`FOURPLAY_ATTRACT_*` environment variables read at startup, an Admin editor
(`admin/attract.js`), `GET`/`PUT /api/v1/attract` (readable by browser seats
through the facade), an `attract_settings` table, and a per-game
`attract_priority` in `GameMetadata` in the shared `control-protocol` crate.
None of it has a use without V5. `/play` has its own idle attract, which walks
the wall and has no settings.

## Decision

1. **Pages.** The control plane serves `/play` and Admin only. `/play` loads
   its own copies of the shared modules (`/play/input.js`, `media.js`,
   `spectator.js`, `carousel.js`), the arcade logo (`/play/app-logo.png`, also
   Admin's), and `/play/seat.js`: the part of the V2 adapter it used
   (browser-seat sign-in, API paths, media configuration, artwork fetch,
   session wait). Everything else under `static/client*` and
   `static/webrtc-test` is deleted.
2. **Redirects.** `/`, `/client`, `/client-v2` … `/client-v5` and `/webrtc-test`
   (with or without a trailing slash) answer `302` to `/play`. Only `game` (a
   game ID: letters, digits, `_ . -`, up to 64), `seat` (the same plus spaces)
   and `mode=tv` carry over; any other key or value, repeats included, is
   dropped, so a credential in an old link never reaches `/play`. The old
   pages' own files answer 404.
3. **The browser-seat API keeps its paths.** `/client-v2/bootstrap`,
   `/client-v2/webrtc-config`, `/client-v2/api/*` and
   `/client-v2/tester-access` are unchanged; the seat cookie stays scoped to
   `Path=/client-v2`. The tester page gets its own stylesheet
   (`/client-v2/tester-access.css`) and sends testers to `/play`.
4. **Attract removed.** The environment variables are no longer read (a value
   left in `/etc/4play/4play.env` is ignored), `/api/v1/attract` and the Admin
   editor are gone (the facade refuses `attract` like any other unlisted
   path), and `attract_priority` leaves `GameMetadata`. `GameMetadata` does
   not reject unknown fields, so stored metadata that still names a priority
   reads normally and loses it on its next save. The store no longer creates
   or reads `attract_settings`; an existing table and its row are left in
   place, untouched. Deleting them is a separate, destructive step that has
   not been taken.
5. **Public edge.** `arcade-public.conf.example` opens `/play` at the root,
   routes `/play`'s scripts and logo and the tester stylesheet by exact path,
   proxies the formerly public `/client-v4` and `/client-v5` addresses only
   so the control plane can redirect them, and drops the old pages' files,
   the shared `/client/` scripts and `attract` from the Admin API allowlist.
   `activate-protected-edge.py` accepts the site installed until now (sha256
   `4b2e33e6…`, matched against `/etc/nginx/sites-available` on 2026-12-31)
   as an upgrade source, ahead of the earlier history.

## Alternatives considered

- **Keep the old pages unlinked.** Leaves about 3,000 lines of client code, an
  attract API and edge routes to keep secure and tested for no user.
- **Port V5's attract to `/play`.** The owner chose not to.
- **Move the browser-seat API to `/play/api`.** Changes a security-relevant
  cookie path and the edge allowlist for no user-visible gain.
- **301 redirects.** Browsers cache them indefinitely; a `302` keeps the old
  paths free to reuse.
- **Drop the `attract_settings` table in a migration.** Irreversible, and
  nothing reads it; left for an explicit decision.

## Consequences

### Benefits

- One browser client to test and secure. The edge routes fewer paths, and
  browser seats can no longer read Admin's attract settings.
- Old bookmarks and `?seat=` TV addresses keep working through the redirect.

### Costs and risks

- **Deploy order.** The new `/play` loads `/play/seat.js` and the other moved
  scripts, which the current edge does not route, and the new edge no longer
  routes the `/client/` scripts the current `/play` loads. Public `/play` is
  broken from the first of the two steps (control-plane restart, edge
  `--apply`) until the second, so they run back to back. LAN `/play` on port
  8080 needs only the control plane.
- Admin's attract settings and per-game priorities are lost from the UI; the
  stored copies remain unread.
- `tools/webrtc-gst-test-pattern.py` and the experimental test-pattern API
  remain, but the `/webrtc-test` page that used them is gone.
- Test records under `docs/testing/` that exercise `/client` … `/client-v5`
  are now history. Removed tests: `test-admin-attract.cjs`,
  `test-browser-media-lifecycle.cjs` (ported to `test-client-v6-play.cjs` in
  #77), `test-client-v2.cjs` (its adapter tests moved to
  `test-play-seat.cjs`), `test-client-v3.cjs`, `test-client-v5-attract.cjs`,
  `test-client-v5-quick-fixes.cjs` and `check-client-coverflow-browser.cjs`.

## Validation

- `browser_seats.rs`: the redirect rules (`play_location`), every old address
  answering `302` to `/play` with only valid keys, the old files answering
  404, the attract path refused to browser seats, and every `/play` script,
  the logo and the tester stylesheet served without the server secret.
- `lib.rs`: the bare control plane no longer serves `/client` or
  `/webrtc-test`; Admin's logo still loads.
- `control-protocol`: stored metadata with `attract_priority` still reads.
- `tools/test-protected-edge-activation.py`: the site installed until now is
  the newest upgrade source and the earlier history is unchanged;
  `test-wan-nginx.py` and `check-local-wan-edge.py`: the routes above, and
  the root and old V4/V5 addresses redirecting to `/play`.
- On the reference host after the deploy: `/play` and its scripts through the
  edge, `/` and `/client-v5?seat=…` redirecting, the old files 404, and a real
  game through `/play`.
