# ADR-0008: Remote administration through the protected WAN edge

- Status: Proposed
- Date: 2026-12-24

## Context

The protected TLS edge (`deploy/nginx/arcade-public.conf.example`) published
only invitation-gated client routes; `/admin` and the raw `/api/v1` API returned
404. Operators also need the Admin console away from the LAN.

The raw API accepts either the seat API token or the runtime-host API token
(`require_api_auth` in `lib.rs`). The seat token is shared by every native seat
and LAN browser seat configuration, so exposing the raw API with that token
would let anyone holding a seat credential, or a compromised runtime host,
administer the arcade from the internet.

The first draft of this change also had an nginx defect. Defining any
`proxy_set_header` in a `location` discards all inherited server-level
directives. The draft's Admin locations therefore stopped overwriting
`Host`, the edge key, the client IP, and forged `X-Forwarded-For`, `Forwarded`,
and `X-4Play-*` headers. It also left the 300 KB body cap in place, which blocks
asset uploads (10 MiB) and game-import chunks (4 MiB), and omitted the
TheGamesDB stage route the console calls.

## Decision

1. **Dedicated Admin credential.** Add an optional `FOURPLAY_ADMIN_API_TOKEN`
   (at least 16 characters, distinct from the seat and runtime-host tokens).
   Without it, remote administration is disabled.
2. **Edge-marked requests need it.** `with_remote_admin` wraps the whole app.
   An `/api/v1` request carrying an edge marker (`X-4Play-Edge-Key` or
   `X-4Play-Client-IP`, both always set by nginx on this surface) must present
   the Admin token. The seat and runtime-host tokens are refused there. A
   validated request continues with the server's seat token, which the inner
   handlers authorize, and with the markers removed. A marker can only make
   authorization stricter, so forging one on the LAN gains nothing.
3. **LAN behavior is unchanged.** Unmarked requests use the existing seat and
   runtime-host tokens. The Admin token is not accepted without a marker.
4. **Narrow edge surface.**
   - The `/admin` page locations use plain `proxy_pass`, so they keep the
     server-level headers and strip `Authorization`.
   - A single regex location allows exactly the raw routes the console calls,
     including the TheGamesDB stage route. It repeats the complete
     server-level header set, forwards `Authorization`, and allows 11 MiB bodies.
   - Runtime-host and signaling routes stay unreachable.
5. **Tests enforce the nginx invariants without nginx.** `tools/test-wan-nginx.py`
   checks that the only header-overriding location is the Admin API one and
   that it repeats every server-level header. It also matches the console's
   paths, and the routes that must stay blocked, against the allowlist regex,
   and reads every `/api/v1/...` path out of `static/admin/*.js` so a route
   added to Admin cannot be silently blocked by the edge. (`/api/v1/attract`,
   added for the attract-mode editor, was missed until 2026-12-27.)
   The live checks confirm the seat and runtime-host tokens are refused through
   the edge.

## Alternatives considered

- **Seat token at the edge** (the first draft): one leaked seat or host
  credential becomes internet-facing Admin access.
- **Edge-only protection (nginx basic auth or client certificates):** adds a
  second credential system and still forwards seat-token power behind it.
- **Role-based tokens throughout the API:** the right long-term model
  (Roadmap Phase 5), but a much larger change to every handler and client.

## Consequences

### Benefits

- Internet-facing Admin requires a credential no seat or host holds.
- Forged proxy headers are overwritten on every proxied route again.
- Uploads, imports, and metadata staging work remotely.

### Costs and risks

- The Admin token unlocks everything the seat token can do through the
  allowlisted routes, including creating sessions. It must be long, random,
  and stored like the other service tokens.
- The header list is duplicated in two places in the nginx config. The static
  test fails if they diverge.
- The control plane must run this change **before** the edge is activated. The
  activation script's post-check refuses (and rolls back) an edge whose
  control plane still accepts the seat token through it.

## Validation

- `cargo test -p control-plane-server` (`remote_admin` tests) and
  `python3 tools/test-wan-nginx.py` (static tests on any OS; the isolated
  nginx test needs Linux nginx and openssl).
- On the reference host: `tools/check-local-wan-edge.py --run`, then
  `deploy/nginx/activate-protected-edge.py --apply`; then a remote Admin login,
  metadata save, artwork upload, and game-import chunk over cellular.
