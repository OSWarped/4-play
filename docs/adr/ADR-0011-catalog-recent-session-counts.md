# ADR-0011: Report each game's recent session count in the catalog

- Status: Accepted
- Date: 2026-12-30

## Context

The V6 arcade home lists games A–Z by default and lets players sort them
another way. The owner asked for a "most popular" order next to year and
player count. Seats cannot work that out themselves: they see only the
sessions that are live now. The control plane already keeps every session
with the time it was created (`sessions.created_unix_ms`) and its state
history (`session_events`), so popularity can come from real play rather
than from a hand-kept list.

`/api/v1/games` returns `CatalogGameList`, defined in the shared
`control-protocol` crate and read by the browser clients, the native seat,
`seat-input` and `catalog-admin`. Adding a field changes the versioned API
boundary.

## Decision

`CatalogGame` gains `recent_sessions: u32`. It counts the game's sessions
created in the last 30 days (`RECENT_SESSIONS_WINDOW_MS`) that reached
`ready` or `active` at some point. Failed allocations and launches, and
requests abandoned before the runtime came up, do not count. The control
plane computes it in `RuntimeHostStore::list_catalog` with one grouped query,
so `/api/v1/games` and `/api/v1/games/{id}` agree. The field is
`#[serde(default)]`: a client reading an older control plane sees 0, and
older clients ignore the new field, since none of them denies unknown fields.

A schema index, `session_events(session_id, state)`, keeps the check cheap as
the history grows. It is created with `IF NOT EXISTS` alongside the other
tables, so existing databases gain it at start-up with no migration step.

The count is an aggregate: it says how often a game was played, never by
which seat, from which address or when.

## Alternatives considered

- **A separate `/api/v1/games/popularity` endpoint.** It keeps
  `CatalogGame` unchanged, but every client would need a second request and
  the public edge, which lists exact paths, would need a new route.
- **All-time counts.** They are simpler, but early test sessions would
  outweigh recent play forever. The owner chose a 30-day window.
- **Counting every session row.** It would count launch failures and retries
  as plays, so a broken game would rise to the top.
- **A popularity list kept in Admin.** It is manual work that goes stale.

## Consequences

### Benefits

- A "Most played" sort with no extra request, which works through the edge
  as it stands.
- One definition of a play, tested in the store, for every client.

### Costs and risks

- Seats learn coarse usage numbers for the catalog. They reveal nothing about
  who played. If that ever matters, the field can be dropped to 0 without
  breaking clients.
- The catalog request does a grouped count over 30 days of sessions. At this
  deployment's scale that is trivial. A much busier one might cache it.
- The count includes owner and tester sessions, which is fine for a small
  arcade but may want a filter later.

## Validation

`store::deletion_tests::catalog_counts_recent_sessions_that_started` covers:

- sessions inside and outside the window;
- a launch failure, a request that never started, and a game with no plays;
- the single-game endpoint;
- the JSON field;
- reading a response from an older control plane, which has no
  `recent_sessions` field.

`tools/test-client-v6-browse.cjs` covers the client-side orders that use the
field. (They were first tested in `tools/test-play-lab.cjs`, removed when the
arcade mockup became the `/play` home.)
