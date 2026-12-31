# Admin/Producer UI

The Admin/Producer UI is a separate application from the seat client. It is the
operations console, bookkeeper, game-library manager, tournament desk, and
production booth for a 4-Play site.

## Goals

- Operate the site without SSH or terminal commands.
- Keep sessions, seats, runtime hosts, and catalog state understandable.
- Manage game metadata, artwork, visibility, and preferred ROM variants.
- Support tournaments and match queues.
- Open spectator feeds suitable for OBS or other streaming software.
- Record match results and operational notes.
- Run diagnostics, cleanup, smoke, and acceptance workflows.

## Non-goals for the first version

- Fully automated bracket management.
- Embedded OBS control.
- Automated VOD publishing.
- Multi-site fleet operations.
- Replacing the player seat UI.

These can come later once the admin/producer workflow is proven.

## Primary surfaces

This is the target layout. The implemented console groups the built parts into
five views; see *Current console*. Events and most of Production and
Diagnostics are not built.

```text
Dashboard
  ├─ Site health
  ├─ Active sessions
  ├─ Runtime hosts
  ├─ Seat status
  └─ Recent diagnostics / acceptance

Sessions
  ├─ Active sessions
  ├─ Player slots
  ├─ Spectator feeds
  ├─ Stop / cleanup
  └─ Failure history

Library
  ├─ Visible games
  ├─ Hidden/quarantined games
  ├─ Metadata editor
  ├─ Artwork/media manager
  └─ ROM validation/import

Events
  ├─ Tournaments
  ├─ Match queue
  ├─ Player/seat assignment
  ├─ Match result entry
  └─ Notes

Production
  ├─ Open spectator feed
  ├─ Follow active match
  ├─ OBS capture target
  ├─ Stream notes
  └─ Future overlays

Diagnostics
  ├─ Run cleanup
  ├─ Run strict smoke
  ├─ Run acceptance check
  ├─ View artifacts
  └─ Export support bundle
```

## Current console

The Admin/Producer UI is dependency free. The control plane serves its embedded
static assets at:

```text
/admin
```

The **Connect** dialog tests the bearer token before saving it in local
storage; today that is the seat API token (see [SECURITY](../../SECURITY.md)).
The producer/OBS destination IP is also kept in local storage. Navigation is
split into five views, each addressable by URL hash (for example
`/admin#library`):

| View | Contents |
|---|---|
| **Overview** | health, runtime-host, active-session, and game counts; WebRTC readiness; live sessions |
| **Sessions** | active sessions and player-slot state; a details and production panel; session diagnostics |
| **Library** | game grid with a filter; **Add game** import; a game details dialog for metadata, artwork, TheGamesDB, and deletion |
| **Access** (User access) | tester invitations: create, list, and revoke |
| **System** | runtime hosts; the copyable operations runbook; a recent API snapshot |

The Sessions details and production panel creates and releases production
spectator grants, prints receiver URLs and ffplay commands for OBS or producer
machines, opens the clean capture helper, keeps producer notes, copies a JSON
session summary, and stops the session after confirmation. Its diagnostics
summarize active, stopping, failed, and stale sessions and can request stop or
graceful stale cleanup.

Disruptive controls are gated behind confirmation. Production spectator grants
remain non-disruptive because they do not reserve player slots.

## Outstanding Admin/Producer backlog

The Admin/Producer console is useful enough for current Phase 3 operation, but
these features remain before calling it a complete production module:

1. **Event and match bookkeeping**
   - persistent events/tournaments;
   - matches tied to games, players, seats, sessions, and results;
   - winner/result entry;
   - match notes promoted from ad hoc session notes;
   - production spectator feed association.
2. **Script-backed operations**
   - run cleanup, diagnostics, strict smoke, and acceptance checks from the
     console;
   - return structured results instead of raw terminal output;
   - keep disruptive actions behind confirmation prompts.
3. **Artifact browser**
   - list latest diagnostics, smoke, soak, and acceptance artifacts;
   - show pass/fail summaries;
   - link or download raw logs/support bundles.
4. **Session recovery polish**
   - retry/review failed launches;
   - mark failures reviewed;
   - release stale spectator grants;
   - explain runtime failures in operator-friendly language.
5. **Catalog and media management**
   - drag/drop asset upload;
   - bulk metadata import/export from the browser;
   - hide/show games;
   - preferred ROM variant/region management.

   Audited ROM import and safe game deletion are implemented; see *Game
   import* and *Game deletion*.
6. **Production and OBS polish**
   - stream-safe overlay templates;
   - player labels, match names, round labels, and score fields;
   - active feed health;
   - copy/open OBS-oriented URLs per feed;
   - clean capture surfaces tied to event/match records.

These items are intentionally separate from the player client UI.

## Game metadata workflow

Selecting a game card in the Library view opens a game details dialog with a
metadata form for:

- sort title;
- genre;
- manufacturer;
- release year;
- player count;
- description;
- control notes;
- an **Images** board (`admin/image-board.js`) showing the screenshot,
  artwork/flyer, marquee and logo at once, each with its preview, path,
  **Upload…**, **Remove** and **Undo**, and a note of where `/play` uses it.
- optional per-player slot labels, positions, character names, and artwork paths.
- an optional TheGamesDB search and reviewed import (see below), whose chosen
  images appear on the board as pending until Save metadata imports them.
- a **Delete game** entry point (see *Game deletion*).

Closing the dialog with unsaved changes asks for confirmation.

Saving uses the existing catalog metadata endpoint:

```text
PUT /api/v1/games/{game_id}/metadata
```

Asset uploads use the protected asset endpoint:

```text
PUT /api/v1/assets/{relative_asset_path}
```

The upload body is the raw file bytes, up to 10 MiB. The path must be relative
and cannot contain traversal. An upload goes to the slot's own
`media/<game>/<slot>.<extension>` path and fills that slot; the operator then
saves metadata to keep the reference.
Before upload, the UI checks whether the target asset path already exists. If
it does, the operator must confirm replacement before the file is overwritten.

Catalog cards preview the first available path in this order: screenshot,
artwork, marquee, logo. The editor's board previews all four.
Image previews are fetched by Admin/Producer JavaScript with the stored bearer
token and rendered as browser-local blob URLs. This keeps the asset API
authenticated while still allowing previews inside image elements.
If the metadata path exists but the file has not been uploaded yet, the UI
shows a deliberate missing-media placeholder instead of a broken image.

## Game import

**Add game** opens a three-step dialog. **Inspect** takes a MAME game name and
plans the files it needs, including BIOS, CHD, and sample dependencies.
**Upload & audit** uploads only the matching selected files, in chunks, and
audits them with MAME. **Install** publishes the audited game, and **Discard**
abandons the staged job without removing installed files. Imports run through
`/api/v1/admin/game-imports` and a co-located worker that is off unless
`FOURPLAY_GAME_IMPORT_ENABLED=1` is set. The browser never supplies executable
or root paths. See [the import record](../testing/ADMIN-GAME-IMPORT.md).

## Game deletion

**Delete game** first fetches a deletion plan
(`GET /api/v1/admin/games/{game_id}/deletion`), then deletes with
`DELETE` on the same path. The operator must type the exact game ID. Deletion
is refused for a game not installed on the import-managed runtime host, and
for a game with any active session.

## User access

The Access view issues revocable tester invitations through
`/api/v1/admin/tester-invitations`. Each has a label, a lifetime from 24 hours
to one year or no expiry, and a limit of one to eight browser enrollments. The
invitation code is shown once and stored only as a hash.

## Production spectator feed

The production spectator feed should be intentionally capture-friendly:

- clean window or browser surface;
- predictable aspect ratio and resolution;
- no accidental admin controls in the capture area;
- stable media endpoint;
- audio suitable for stream capture;
- clear session/match identity outside or around the captured area;
- optional future overlay region for player names, scores, round labels, or
  bracket context.

The first version uses the same underlying spectator media grants already
supported by the control plane. OBS receives gameplay through the generated UDP
Media Source URL. The admin console also provides a clean `/admin/capture`
helper page that can be opened in a separate window or OBS Browser Source for
session identity, setup instructions, and future stream overlays.

### Validated OBS workflow

On 2026-10-09, the then-current Admin/Producer console successfully created a production
spectator grant for an active `tmnt2` session. OBS on the Windows producer
machine consumed the generated UDP MPEG-TS URL as a Media Source and displayed
the live gameplay feed.

Validated operator flow (view names updated for the current console):

1. Open `/admin`.
2. Connect with the bearer token.
3. Enter the producer/OBS machine IP.
4. Open **Sessions** and select an active session.
5. Click **Create production spectator feed**.
6. Copy the generated `udp://0.0.0.0:<port>?fifo_size=1000000&overrun_nonfatal=1`
   URL into an OBS Media Source with **Local File** unchecked.
7. Optionally open **Open clean production capture helper** for a clean
   producer/overlay surface tied to the generated media port.
8. When the production source is no longer needed, click
   **Release production spectator feed** in the Admin/Producer console.

This validates the first real Admin/Producer production use case: opening a
separate spectator feed suitable for live-stream capture without consuming a
player slot. The release action returns the dedicated media port to the
runtime host pool.

## Tournament workflow

Initial tournament support can be lightweight and manual.

```text
Create event
  ↓
Choose game
  ↓
Create match queue
  ↓
Assign players to seats
  ↓
Launch/open match session
  ↓
Open production spectator feed
  ↓
Record winner and notes
  ↓
Advance queue
```

Minimum event fields:

- event name
- game
- date/time
- player names or handles
- match status
- assigned session
- result
- notes

## Admin safety

Admin actions can affect multiple players, so destructive or disruptive actions
should be explicit:

- stopping an active session requires confirmation and should explain that all
  connected players and spectators will be disconnected;
- hiding a game should explain that players will no longer see it;
- ROM import/validation should not automatically publish broken games;
- cleanup should distinguish stale/non-terminal sessions from normal history;
- production spectator mode should not reserve player slots.

## Session stop workflow

The console exposes a **Stop session** action in the Sessions details and
production panel for a selected active session. The action uses the existing
control-plane endpoint:

```text
POST /api/v1/sessions/{session_id}/stop
```

The browser confirmation is intentionally plain and explicit: stopping a
session ends gameplay for every connected player and spectator. The API moves
the session to `stopping`; the runtime host then shuts down the emulator and
releases runtime resources.

## Producer notes

The production panel includes producer notes for a selected session. Notes are
stored on the control plane through:

```text
GET /api/v1/sessions/{session_id}/notes
PUT /api/v1/sessions/{session_id}/notes
```

The browser still keeps a local fallback copy so producers can keep typing if
the session note endpoint is unavailable.

Future persisted notes should attach to an event/match/session record and
become part of the Admin/Producer bookkeeping workflow.

The production panel can also copy a JSON session summary containing the
session identity, selected game, player slots, media/input ports, current
producer notes, and any remembered production spectator grants. This gives
producers a lightweight export for stream notes, bug reports, or future match
records without requiring the full tournament/event schema yet.

## Diagnostics summary

The Admin/Producer console summarizes session health above the raw API
snapshot. The first diagnostic view is read-only and derived from existing
session APIs:

- non-terminal sessions;
- sessions in `stopping`;
- failed/terminal sessions that need review;
- non-terminal sessions with no updates for more than ten minutes.

This gives an operator a quick triage view before reaching for cleanup tools.
For stale non-terminal sessions, the diagnostics list exposes **Request stop**,
which uses the same confirmed stop-session workflow as the production panel.
The console also exposes **Request stale cleanup**, which calls:

```text
POST /api/v1/sessions/cleanup-stale
```

The endpoint gracefully requests `stopping` for every non-terminal session older
than the configured threshold and returns structured requested/skipped results.
It does not kill processes directly; the runtime host remains responsible for
orderly emulator, encoder, virtual-controller, and temporary-resource cleanup.

## Phase 3 operations runbook

The System view includes a copyable Phase 3 runbook for the commands that are
still intentionally executed over SSH:

- cleanup with smoke;
- strict idle smoke;
- diagnostics bundle;
- soak monitor;
- acceptance check with soak artifacts.

This gives operators one place to find the canonical commands while preserving a
safe boundary: the browser shows and copies commands, but does not yet run shell
scripts on the server. Future script-backed endpoints should return structured
artifacts and should keep destructive or disruptive operations behind explicit
confirmation prompts. The client-served runbook must use placeholders such as
`<seat-api-token>` instead of embedding live bearer tokens.

## Relationship to existing tools

The optional [TheGamesDB provider](THEGAMESDB-METADATA-PROVIDER.md) now adds
server-side arcade search, operator-reviewed descriptive metadata and image
staging to the game editor. Existing overrides remain unchecked, Save metadata
imports the ticked values and chosen images and then publishes, and the provider
key is server-only. Live API
acceptance awaits private key setup; fixture validation is automated.

The admin app can initially wrap existing APIs and scripts:

- control-plane game/session/runtime-host APIs;
- catalog-admin metadata and asset workflows;
- Phase 3 cleanup;
- Phase 3 diagnostics;
- Phase 3 smoke and acceptance checks;
- spectator grants for production feeds.

Over time, script-backed operations should become first-class API endpoints
with structured results. The browser console should be a control surface, not a
shell emulator.

## Technology implications

The admin/producer app likely has different technology requirements than the
seat client:

- rich tables/forms;
- authenticated operator access;
- file/artwork upload;
- long-running job status;
- artifact/log browsing;
- multiple monitor/window layouts;
- production feed windows suitable for OBS capture.

This reinforces keeping the admin/producer UI separate from the seat client UI.
