# Client V6: one player page for phones and venue screens

- Status: In progress. Steps 1 (browse), 2 (focus mode) and 3 (the play
  screen) are built at `/play`. Since 2026-12-31 it is the only browser
  client and the site root opens it (ADR-0012); acceptance on phones and a TV
  remains
- Date: 2026-12-27
- Replaced: Client V5 (`/client-v5`) and every earlier client page, removed on
  2026-12-31; their addresses redirect to `/play`

## Why

Client V5 has a good art-first game grid and a two-tap path to play, but it
serves its users poorly in four ways. This proposal comes from a review of the
code and of the live LAN page rendered at 1440×900 and at 390×844 with mobile
emulation (2026-12-27).

1. **Live play is nearly invisible.** Joining or watching a game in progress is
   the product's social hook, yet a live game is marked only by a thin red card
   outline. V5 hides the "LIVE" label and the player count that V4 showed.
2. **No browsing structure.** The 66-game library is one flat grid with no
   grouping or sort; genre sits behind a Filters menu.
3. **The play screen is a test page.** Its toolbar still says "Experimental /
   Browser-native media", offers "Reconnect media" and "Play / resume", and
   shows receiver diagnostics. V5 hides these only on phones held sideways.
4. **No controller navigation.** Gamepads work in game and for spectator
   actions, but nothing lets a controller move through the library, so a venue
   seat or TV needs a keyboard or touch. Controller-first library navigation is
   still listed as not built in [CLIENT-UI-WORKFLOW](CLIENT-UI-WORKFLOW.md).

Smaller defects: the details panel reads "1 players"; the search placeholder is
cut off on a phone; the Filters toggle shows a ▶ arrow that looks like a play
button; a faint empty box sits beside Start; a placeholder logo
("Donkey Kong (US set 1) 4-Play placeholder LOGO") reaches a card.

V5 is also hard to change. It is not its own page: the server takes the
original seat-client markup and adds the V2, V3, V4 and V5 layers in order
(`control-plane/server/src/browser_seats.rs`), and each layer moves, hides or
re-wraps the previous layer's elements and wraps `FourPlayV2.updateCovers`
again. V4, for example, moves the original header, including its seat-token
field, into a hidden container. A redesign done as another layer would fight
all four.

## Who it is for

Both of these, from one page:

- **Phone over WAN.** Invited friends at home. They browse upright, play
  sideways with touch controls, and mostly want to start or join quickly.
- **Venue seat or TV.** A screen with a gamepad, left idle between players. It
  needs to be readable from a few metres away and usable with a controller
  alone, and it shows attract mode when idle.

Desktop browsers are served by the same layout as the TV, driven by mouse and
keyboard.

## Principles

- **Adapt to input, not device.** Touch or pointer input gets tap targets and
  scrolling rows. The first gamepad press, a `?seat=` address or `?mode=tv`
  switches to *focus mode*: a visible focus ring, D-pad movement and larger
  type. Any touch or mouse input switches back. No user-agent sniffing.
- **Live first.** Games people are playing right now, and the seats open in
  them, come before the catalog.
- **Every card answers "can I play this now, with whom?"** Players (1P–4P),
  live state and open seats are visible without opening anything.
- **The play screen is for playing.** Leave and Fullscreen only; problems
  appear when they happen; diagnostics only with `?debug=1`.
- **Same security and data boundaries.** V6 uses the V2 cookie session, the
  `/client-v2/api` proxy and the existing WebRTC, input and spectator paths. It
  adds no new API and never handles tokens.

## Layout

### Home

Rows, top to bottom; a row with nothing to show is left out:

1. **Playing now.** One card per active session: the game's art, who holds
   which slot, open seats, and *Join* (if a seat is open) and *Watch*.
2. **Best with friends.** Games with 2+ players, live ones first.
3. **One row per genre**, ordered by size, then name.
4. **All games.** The full grid, with search, a genre filter and a sort
   (library order, A–Z, year).

On a phone the rows scroll sideways and *All games* is a two-column grid.
Search stays at the top. In focus mode the D-pad moves within and between
rows, the focused row scrolls into view, and **A** opens, **B** goes back,
**Start** starts the focused game, and **Y** opens search. Search is a short
on-screen letter picker, since a TV has no keyboard.

### Game card

Art with the game's logo over it (as in V5). The corner chips are:

- players, from `metadata.player_count` or the runtime profile's `max_players`
  (for example "2P");
- **LIVE · 1 open seat** when a session is active;
- a touch hint ("Touch OK") on phones, when the runtime profile's
  `buttons_per_player` is 6 or fewer (the touch layout's limit).

A missing or placeholder logo falls back to the title in type, never to an
image of placeholder text.

### Details

Phone: a bottom sheet. Desktop: a side panel. Focus mode: full screen.

Shown: art, logo, then year · maker · players · genre, the description, the
controls (`metadata.control_notes`), and any live sessions with their slots.
The primary action is *Start*, or *Join* when a session has an open seat;
*Watch* is secondary. A game with nothing beyond its art says so plainly
rather than leaving space.

### Play

The video fills the screen. A slim bar, shown on tap or any controller
input and hidden after a few seconds, holds *Leave* and *Fullscreen*.
Connection trouble shows a banner with *Reconnect* only when it happens.
Receiver diagnostics move behind `?debug=1`. On a phone held upright, a prompt
suggests turning sideways. The touch layout uses the same 0–6 button controls
as V5. They show at once only where touch is the main input (a phone or
tablet, `(pointer: coarse)`); a computer that merely supports touch shows them
after the first touch on the game, and a mouse-driven desktop never does.

### Attract

`/play` has its own attract: left alone, it walks the wall. In focus mode it
says "Press any button". V5's attract, with its Admin settings (timing,
transitions, order, game, seat and time-window priorities), was not ported
and was removed with V5 on 2026-12-31 (ADR-0012).

## How it is built

A standalone page, `control-plane/server/static/play/index.html`, served at
`/play`, with its own stylesheet and modules. No DOM layering. The address is
`/play` rather than `/client-v6`, so later versions can keep it. It reuses:

- the V2 adapter's functions (`apiUrl`, `bootstrap`, `mediaConfiguration`,
  `waitForSession`, `artworkEnvironment`), now `play/seat.js`;
- `media.js`, `input.js` (including the touch controls) and `spectator.js`,
  first shared with the seat client under `/client/` and now in `play/`;
- `FourPlayCarousel.ArtworkLoader` from `play/carousel.js`.

(This list is the plan as written; the step sections below say where each
piece lives now.)

New pieces: the home rows, the card and details rendering, focus-mode
navigation, the play overlay and the search letter picker.

**The edge must allow the new path.** `/play` and its assets need adding
to `deploy/nginx/arcade-public.conf.example`; `activate-protected-edge.py`
needs the current template as an upgrade source; and `tools/test-wan-nginx.py`
and `tools/check-local-wan-edge.py` must check the new routes. Follow the
pattern of #56. Done in step 1 (see below).

### Step 1 as built

The home described here was replaced on 2026-12-30 by the arcade (see
"Home rebuilt as the arcade" below). The routes, the V2 adapter and the hand-off
to V5 are unchanged.

- `play/index.html`, `play/app.js` and `play/styles.css`, routed in
  `browser_seats.rs` at `/play`, `/play/`, `/play/app.js` and
  `/play/styles.css`. The page sets `data-client-version="2"`, so the
  existing V2 adapter (`client-v2/experience.js`) handles browser-seat sign-in
  and API paths. It loads only `client/carousel.js`, that adapter and its own
  script. Moving the adapter into a shared module waits for step 3, the first
  step that needs media; until then V5 and `/play` load the same file
  unchanged.
- Home rows: **Playing now** (active sessions, with open seats and Join or
  Watch), **Best with friends** (games for two or more, most players first),
  then one row per genre that has at least two games, largest first. Games
  with a live session come first within a row. Rows show at most 20 games;
  the full library is the **All games** grid below them, with genre and sort
  (library order, A-Z, year) controls. Search hides the rows and filters the
  grid by title, game ID, genre, maker or year.
- Cards show the cover, a logo where the catalog has one, LIVE with the open
  seat count, the player count, and "Touch OK" on touch devices for games
  that need at most six buttons. Artwork loads as cards near the viewport,
  four at a time, using thumbnails first.
- Details is a side panel, a bottom sheet on phones, with the screenshot,
  logo, year, maker, players, genre, description, controls and live sessions.
- Until step 3, Start, Join and Watch open the game in V5:
  `/client-v5?game=<id>` opens that game's details there, and the player
  presses Start in V5. Nothing starts from `/play` itself.
- The library refreshes every 15 seconds while the page is visible and
  details are closed.
- Tests: `tools/test-client-v6-browse.cjs` and the
  `play_page_is_standalone_and_loads_only_reviewed_scripts` Rust test. Checked
  in headless Chrome against the live LAN library at 390x844 and 1440x900,
  including the hand-off into V5.

## Data gaps

- **Curated rows** ("Tonight's picks") would need an Admin-managed list. This
  is left out of the first version: genre and player rows need no new data.
- **"Jump back in"** would need per-seat play history, which the control plane
  does not keep. Left out.
- **Touch suitability** is approximated from the button count. A game that is
  awkward on touch for other reasons would need an Admin flag later.
- Several games lack a description, year or controls text. That shows as a
  shorter details view, not as an error; Admin can fill them in.

## Home mockups (2026-12-30)

The owner tried step 1 and found rows followed by the full catalog
overwhelming. Of the directions brainstormed, they liked a spotlight on one
game, an arcade floor of cabinets, people first (live sessions), and attract
mode as a backdrop. Two clickable mockups combine them, for comparison before
the home screen is rebuilt:

- **A. Floor as home** (`/play/lab/floor`): live sessions at the entrance,
  then aisles of cabinets (*Fight corner*, *Brawler row*, *Action alley*,
  *Sports & wrestling*, *Classics wall*). Walking an aisle is a coverflow
  spotlight; the cabinet in front of you shows its marquee (or one made from
  the logo), a slowly panning screen and a control panel with the game's
  button count. The room takes a blurred wash of that game's art. Live
  cabinets glow. Stepping up opens an instruction card with Play, Join or
  Watch.
- **B. Spotlight as home** (`/play/lab/spotlight`): one game fills the screen
  over its panning art, with a "Playing now" ribbon, a strip of the next
  games, and "Explore the floor". Live games come first, then games with a
  logo, in an order that changes daily.

Both: swipe, arrows or a standard gamepad (d-pad or stick, A, B, Y for
search); search on `/` or the search button; attract mode walks the page
after 25 seconds without input. `?demo=live` adds two labelled pretend
sessions, so the people-first parts can be seen when nobody is playing.
Play hands off to V5 as in step 1. Nothing in the mockups starts a game.

The pages are served by the control plane but not proxied by the public edge
(it lists exact paths), so they are LAN-only. Catalog gaps they expose: 22 of
66 games have no genre, so they stand on the Classics wall (including Mortal
Kombat and Metal Slug); 20 have a marquee, the rest get one made from the logo
or title; and the Donkey Kong marquees are placeholders.

After trying both on a phone and TV, the owner preferred the spotlight. The
floor had potential, but too much wasted space; they liked its genre aisles
and the spotlight's backgrounds. A third mockup combines those:

- **C. Arcade** (`/play/lab/arcade`): the spotlight's full-screen art, logo,
  facts and Play on top. Below it, the aisles become genre filters ("Playing
  now" glows first while anyone plays, then *All games* and the aisles), and
  the thumbnail strip becomes a row of small cabinets standing side by side:
  all full size, the chosen one stepping forward. A **Wall view** toggle
  turns the row into a full-screen grid of every cabinet in the filter,
  several rows deep, over the same background. Up and down change filter in
  the row and move between rows on the wall; `[` and `]` or a gamepad's
  shoulder buttons change filter, and `W` or the gamepad's X switches views.

The owner liked the arcade much better and asked for games A–Z by default,
with other orders on offer. A **Sort** menu beside Wall view offers:

- **A–Z**, the default, by the short title, ignoring case, with numbers in
  number order.
- **Most played**: sessions that reached ready or active in the last 30 days,
  from the catalog's new `recent_sessions` field (ADR-0011). Plates show
  "N plays this month".
- **Newest** and **Oldest**, by release year. Games without a year come last,
  A–Z, after a "Year unknown" marker (28 of 67 games have a year today).
- **Most players**.

Every order falls back to A–Z on ties. Live games no longer jump the queue;
they glow in place and have the "Playing now" filter. `S` or the gamepad's
Back/Select button cycles the order. The choice is remembered on that device
(local storage), and a new order starts from the front. On phones the
filters take their own line, with the sort menu and Wall view beneath.

Shown the deployed page on an iPhone 16 and a desktop, the owner preferred the
wall to the row, but the wall hid the chosen game. The **wall is now the main
view**, beside a spotlight panel with the game's logo, facts, description,
Play and How to play. On a TV or desktop the panel is a left column, about a
quarter of the width, centred beside six cabinets a row. On a phone held
upright it is a short band on top (logo, facts, Play), with two cabinets a
row beneath. On a phone held sideways it is a narrow column under a
full-width filter bar. The row view is still one switch away, and the page
remembers the choice on that device.

Placeholder art is hidden. `catalog-admin seed-placeholders` writes
`media/<id>/<kind>.svg` images that print the ROM name and "4-Play
placeholder". The page reads each SVG art path once, and drops it if it
carries that text. The usual fallbacks then apply: a marquee made from the
logo or title, or the artwork instead of a screenshot. A real SVG uploaded in
Admin is stored at the same path, so it is the text, not the path, that
decides. The Alien vs. Predator, Altered Beast, Donkey Kong, Donkey Kong 3,
Punisher, Simpsons, both Turtles and WrestleMania marquees are placeholders
today.

The panel is now a **fact sheet** built from whatever the catalog knows,
leaving out what it does not:

- the logo;
- the arcade flyer (the `artwork_path` image, 66 of 72 games), tilted like a
  pinned-up flyer, which opens full size;
- beside the flyer, a spec list:
  - Released, Maker, Genre and Players, from the metadata;
  - Controls ("Joystick + 3 buttons") and Screen ("Vertical · 224×256 ·
    60.6 Hz"), from the runtime profile;
  - Played ("2 times this month"), from `recent_sessions`;
- named characters from the player slots, as coloured P1–P4 chips (Simpsons
  and both Turtles games today);
- the description, the control notes, Play and How to play.

The upright-phone band stays compact. There, the How to play card carries the
same spec list, the characters and a View flyer button. Save-state support is
in the profile but left out: players cannot use it from the page.

Refinements after the owner's iPhone and desktop screenshots:

- **The panel runs from the filter bar to the bottom.** The flyer, above the
  specs, takes whatever height is left, and Play stays pinned at the bottom.
  On a TV the flyer is about 350 to 450 pixels wide, roughly twice its earlier
  size. Thumbnails are only 256×360, so on screens at least 900 by 640 the
  page swaps in the original once the thumbnail shows. Each original is fetched
  once and shared with the full-size viewer; phones keep the thumbnail.
- **Phones held sideways** get the flyer in the panel, and Join or Play and
  How to play side by side.
- **The wall fades** for 28 pixels under the filter bar and above the hint,
  instead of slicing cabinets off.
- **An open seat is a call to action.** A glowing "Seat open" badge sits on
  the panel's logo and on the cabinet's marquee, and the live line becomes a
  glowing pill.

### Home rebuilt as the arcade (2026-12-30)

The owner settled on mockup C, so `/play` is now the arcade and the mockups,
their `/play/lab/` routes and their tests are gone (those paths return 404).
The edge already allowed `/play`, `/play/app.js` and `/play/styles.css`, so
the arcade is public once the control plane is rebuilt; nginx is unchanged.

- Same files and routes as step 1: `play/index.html`, `play/app.js`,
  `play/styles.css`. It loads `client/carousel.js`, the V2 adapter and its own
  script, and reads only `/api/v1/games` and `/api/v1/active-sessions`.
- Everything in mockup C as last deployed: the wall by default beside the
  full-height fact sheet panel, the row view, genre filters, the Sort menu,
  search, the flyer viewer, "Seat open" badges, attract mode, and gamepad and
  keyboard control. The chosen sort and view are remembered in the browser
  (`4play.play.sort`, `4play.play.view`).
- Carried over from the step 1 home: on a touch screen the panel and card add
  "Touch: On-screen controls work" (at most six buttons) or "Needs a
  controller"; the card lists each live session's seats (P1 playing, P2 open);
  a failed load offers Try again.
- Dropped from the mockups: the floor and spotlight pages, the mockup switcher,
  and `?demo=live`'s pretend sessions.
- Play, Join and Watch still hand off to V5 (`/client-v5?game=<id>`).
- Tests: `tools/test-client-v6-browse.cjs` (the arcade's helpers and the page)
  and `play_page_is_standalone_and_loads_only_reviewed_scripts`, which also
  checks that the `/play/lab/` paths are gone.

### Step 2 as built: focus mode (2026-12-30)

The arcade already moved with the D-pad, the stick and the arrow keys (see
mockup C). Step 2 makes a controller enough on its own and sizes the page for
a TV.

- **When it is on.** `?mode=tv`, a `?seat=<name>` address, or the first press
  of any gamepad button. Any tap, click or mouse wheel switches back. A seat
  name is 1 to 64 letters, digits, spaces, dots, dashes or underscores;
  anything else is ignored, and the page neither enters focus mode for it nor
  passes it on. The keyboard alone does not switch modes: arrows, Enter, `/`,
  `[`, `]`, `W` and `S` work in both.
- **What changes.** The root type size grows with the screen (about 20 px
  instead of 16 on a 1920-wide TV), the wall's panel widens, and the chosen
  cabinet gets a thick coin-coloured (green when live) ring. Every focused
  control gets the same ring. A legend of the gamepad buttons replaces the
  position hint. The game card fills the screen. Attract mode says "Press any
  button".
- **Gamepad (standard mapping).** On the page: D-pad or left stick moves,
  **A** opens the card, **Start** plays the chosen game, **Y** opens search,
  **X** switches row and wall, **LB**/**RB** change filter, **Select** cycles
  the sort. Every button counts as input that ends attract mode. In a dialog
  the D-pad moves focus to the nearest control in that direction, **A**
  presses it, **B** closes the dialog (the flyer first, then the card), and
  **Start** in the card is Play. With nothing further down, Down scrolls a
  tall card instead. Filters, sort and views do not change behind an open
  dialog.
- **Search letter picker.** In focus mode search shows A–Z, 0–9, Space, Delete
  and Clear above the results, and opens with focus on **A**, so a TV does
  not raise its own keyboard. Space is not doubled, and a query stops at 32
  characters. A keyboard still types: keys pressed while a picker key has
  focus go into the search box, and arrows move between the box, the picker
  and the results.
- **Seats.** With `?seat=<name>`, Play, Join and Watch carried the seat on to
  V5 (`/client-v5?game=<id>&seat=<name>`), so V5 kept that seat's Admin
  attract priorities. Since step 3 the game runs on `/play` itself, and a seat
  name only turns on focus mode (see "Step 3 as built").
- Tests: `tools/test-client-v6-browse.cjs` (launch options, the picker,
  spatial navigation, the button map and the page wiring) and the Rust page
  test, which also checks for the picker. Checked in headless Chrome with a
  scripted standard gamepad at 1920×1080: the card, flyer, search, row view,
  attract, Start's hand-off, a seat address, an unsafe seat name and leaving
  focus mode with a click. Phones are unchanged.
- **Artwork and the edge's request limit.** Tried through the public edge,
  the wall's artwork drew 429s: the edge allows 10 requests a second per
  address (burst 120) for everything, artwork is served `no-store`, and every
  reload, scroll and device behind the same address spends the same allowance.
  A refused thumbnail also made the shared loader try the original at once,
  and nothing retried, so those cabinets stayed blank. `/play` now sends all
  artwork through one gate: paced at 6 a second after a burst of 30; after a
  429 it pauses (the server's `Retry-After`, else 2 s doubling to 30 s) and
  answers requests locally while paused, so the original fallback costs
  nothing; refused images, placeholder checks and originals are retried rather
  than remembered as missing. Urgent art (the panel) goes first, then the most
  recent request, which is what is on screen. A refused catalog says "The
  arcade is busy" and the 15-second refresh retries it. Reproduced in headless
  Chrome with the edge's rule simulated: a load, a full-wall scroll and two
  reloads went from 264 refusals and 23 permanently blank cabinets to none of
  either. `client/carousel.js`, which V5 shares, is unchanged.
- Still to do: try it with a real gamepad on a TV. The open question below
  (focus mode by default on desktop) is unchanged: today a desktop gets it
  only from a gamepad or `?mode=tv`.

### Controllers (2026-12-31)

- **Which controller plays.** `PadChoice` in `play/input.js`, one per page,
  shared by the arcade, the game and the spectator menu. In the arcade the last
  standard-mapped gamepad pressed is chosen, so the one that starts a game
  plays it. During a game the choice is kept and other gamepads are ignored.
  When the chosen one disconnects, its input ends on the next send (every
  20 ms) and the next one pressed takes over. If another is already held, that
  one takes over at once.
- **Controllers panel.** Opened by the 🎮 button, **Controller** in the game
  menu, or **LT + RT** held in the arcade. It lists connected gamepads and
  lights up what the game would receive (directions, 1 to 6, Coin, Start).
  Pressing a button, or clicking a name, chooses that gamepad. Buttons do
  nothing else there, and the game receives nothing while it is open. Done,
  Escape or LT + RT closes it. An unrecognised layout is listed but cannot be
  chosen, as games read only the standard mapping.
- **Messages.** Connecting, disconnecting and switching show a five-second
  message, inside the play screen during a game so fullscreen shows it. The
  buttons get a green ring while a controller is in use. Phones and tablets
  show them only once a controller is connected.
- Tests: `tools/test-browser-input.cjs` and `tools/test-client-v6-play.cjs`.
  Also driven in headless Chrome with two simulated gamepads, a fake API and a
  fake peer connection. Not yet tried with physical controllers.

### Step 3 as built: the play screen (2026-12-30)

Play, Join and Watch now run the game on `/play`; nothing hands off to V5.

- **One controller, injected.** `createPlayer` in `play/app.js` claims a slot
  or grant, opens WebRTC media and input, and gives everything back on Leave.
  It is a port of the seat client's media path (`client/app.js`), taking its
  timers, history, RTC classes, API and screen as arguments, so
  `tools/test-client-v6-play.cjs` runs it with fakes. It reuses
  `client/input.js` (keyboard, gamepad and the floating touch controls),
  `client/media.js` (receiver statistics and credential renewal) and
  `client/spectator.js` (the menu's show/hide and gamepad handling, and the
  spectator's join). The seat stays thin: the runtime host owns the game.
- **What each button does.** *Play* starts a session as player 1. *Join game*
  reserves and connects the lowest open slot of the first live session.
  *Rejoin* appears when this browser still holds a slot (reserved,
  disconnected, or occupied after a reload) and connects it without a new
  reservation, which the store allows for the seat's own slot. *Watch* takes a
  spectator grant on the first live session; its menu lists the open seats,
  and joining one switches media over before the grant is given back. Start
  on a gamepad does what the card's main button says.
- **The screen.** The picture fills the screen (`object-fit: contain`),
  enlarged without smoothing (`image-rendering: pixelated`), since games are
  only 224 to 512 pixels wide. The
  menu bar along the top holds the title, the open seats when watching,
  *Fullscreen*, *Leave* and a controls hint; it shows while the game starts
  and on a tap or mouse movement, and hides itself after 3.5 s. Taps on the
  touch controls do not wake it. A gamepad player's buttons all belong to the
  game, so the menu opens with buttons the game never receives: the Guide
  button, or **LT + RT** held for 0.6 s. Then the D-pad moves between its
  buttons, **A** presses and **B** goes back to the game. Esc on a keyboard
  leaves, as in V5 (in fullscreen the first Esc leaves fullscreen).
- **Trouble.** One banner at the bottom shows the worst current problem with
  the button that fixes it: the connection dropped or the controls were
  disconnected (*Reconnect*, which reopens media for the same slot without a
  new reservation), the browser blocked autoplay (*Resume*), or the picture
  stalled. A failed start says why. Every banner has *Leave*. Since 2027-01-01
  three things are added:
  - An interrupted connection, which the browser may still recover by itself,
    reads differently from one that has failed. *Reconnect* works in both.
  - Sound that stops on its own for 3 s while the picture runs is trouble too,
    the least serious. It is judged by received packets, so a quiet game is
    not trouble, and a game that never had sound is never reported.
  - When all trouble is over, a five-second message names the worst of it:
    the connection, controls, picture or sound "is back". It waits for new
    frames and, for a player, open controls, and survives *Reconnect*. First
    connections, scheduled renewals and *Resume* say nothing. New trouble
    removes the message.
- **The controls' lease.** The server keeps a browser player's controls for
  60 s after each renewal and then closes that peer for good. The page renews
  every 20 s. A renewal that fails on the way (no answer within 10 s, a network
  error, 408, 425, 429 or 5xx) is retried every 5 s while the lease lasts, and
  the player sees nothing. Any other refusal, or 60 s without a renewal, drops
  the controls and shows the banner.
- **Leaving.** Leave works at any point. While the start request or the
  warm-up is still running it cancels them and gives back whatever was
  claimed; a reservation that never connected is let go at once. Afterwards it
  releases the slot (never just disconnects it) and any grant, returns to the
  arcade and refreshes it. A failed release keeps the screen so Leave can be
  pressed again. Back navigation leaves too, and the screen adds exactly one
  history entry across reconnects and renewals. On pagehide, keepalive
  requests release what the seat holds; the server's browser lease remains
  the fallback.
- **While a game runs** the arcade's keyboard and gamepad handling, attract
  mode and the 15-second refresh stand aside, and the arcade itself is not
  displayed (`display: none !important`, because the wall and focus layouts
  set the arcade's display with more specific rules).
- **`?debug=1`** shows the receiver statistics line. On a phone held upright,
  a small prompt suggests turning it sideways; it never blocks the picture.
- **`?game=<id>`** opens that game's card once the catalog loads (1 to 64
  letters, digits, dots, dashes or underscores; anything else is ignored).
- **No edge change.** The page loaded `/client/input.js`, `/client/media.js`
  and `/client/spectator.js`, which the public edge already served, and its
  API calls go through the same `/client-v2/api/` facade as V5's. (Since
  2026-12-31 those scripts are served from `/play/`; see below.)
- Not ported from V5: its attract mode with the Admin settings (idle and
  slide times, transitions, order, game, seat and time-window priorities).
  `/play` has its own attract, which walks the wall. While V5 exists the Admin
  settings still apply there.
- Tests: `tools/test-client-v6-play.cjs` carries over every guarantee of the
  seat client's lifecycle tests and adds start, join, watch, cancel and
  give-back cases; `tools/test-client-v6-browse.cjs` checks the buttons, the
  API paths and the page wiring; the Rust page test checks the scripts and the
  player's elements.
  A headless-Chrome run against a faked API and a canvas video (desktop,
  TV gamepad, watch then join, phone portrait and landscape, leave while
  connecting) checked the screen end to end; a real game is still to try.

### The old client pages removed (2026-12-31)

`/play` and Admin are the only pages the control plane serves (ADR-0012).

- **Gone:** `/client`, `/client-v2` to `/client-v5` and `/webrtc-test`, with
  their files, and V5's attract mode: its `FOURPLAY_ATTRACT_*` settings,
  Admin's attract panel and per-game attract priority, and
  `/api/v1/attract`.
- **Redirects.** Those addresses and the site root answer `302` to `/play`,
  carrying over only a valid `game`, `seat` and `mode=tv`, so
  `/client-v5?seat=lobby` becomes `/play?seat=lobby`. Anything else in the
  query, such as a credential pasted into an old link, is dropped.
- **Moved into `/play/`:** `input.js`, `media.js`, `spectator.js`,
  `carousel.js` and the logo (`/play/app-logo.png`, also Admin's), and
  `seat.js`, the part of the V2 adapter `/play` used. The page body no
  longer needs `data-client-version="2"`. Tests: `tools/test-play-seat.cjs`
  (the adapter's tests, carried over), and the module tests now load the
  files from `play/`.
- **Kept:** the browser-seat API under `/client-v2/` (bootstrap, media
  configuration, the `/client-v2/api/` facade, the tester sign-up page,
  which now has its own stylesheet and opens `/play`).
- **Edge.** The template opens `/play` at the root, routes its scripts by
  exact path, still proxies `/client-v4` and `/client-v5` so they can
  redirect, and no longer routes the old files or `/api/v1/attract`. The
  control-plane restart and the edge `--apply` must run back to back, or
  public `/play` breaks in between (see
  `docs/operations/WAN-PROTECTED-EDGE-ACTIVATION.md`).
- **Deployed** on 2026-12-31 from `main` at `9990b02`: control plane at
  09:12:29, edge template at 09:12:34. Through the edge the root and the old
  pages redirect to `/play` and the old files answer 404.

### The card fits every screen (2026-12-31)

The owner found the instruction card needing a little scrolling to reach its
buttons. Measured in headless Chrome, it scrolled at every size: about 20 px on
desktops and tablets, because the photo was styled with both `height: 100%`
and a 4:3 aspect ratio and grew past its column, and far more on phones (the
whole card in one column). Now:

- The card is a flex column never taller than the window (`92dvh`; the whole
  screen on phones, upright or sideways, and in focus mode) and never scrolls
  as a whole.
- The photo fills its column (`position: absolute`, `object-fit: cover`)
  instead of setting the height.
- Only the text scrolls, and only when it does not fit; the buttons and the
  "Leave, or Esc…" line sit in a footer pinned below it (`.card-footer`).

The same pass stopped the touch controls appearing on desktop browsers: they
had shown wherever `maxTouchPoints > 0` or any pointer was coarse, which many
Windows desktops report (see Play above).

Merged as #82 and deployed on 2026-12-31 from `main` at `a70bbf7`.


## Plan

0. **Optional quick fixes to V5,** useful while V6 is built:
   - correct "1 players";
   - show the player count and "LIVE" chips again;
   - hide the play screen's diagnostics on every layout;
   - shorten the search placeholder;
   - replace the Filters arrow.

   Done on 2026-12-27, together with removing the faint shadow box beside
   Start; `?debug=1` brings the heading and receiver statistics back.
   Remaining for V6: on touch devices held sideways, V5 also hides the media
   status line, so error messages do not show there; and any device with a
   coarse pointer, such as a touch-screen laptop, gets that sideways layout.
   The placeholder Donkey Kong logo is catalog data, fixed in Admin.
1. **V6 browse:** home rows, cards, details and search for touch and pointer,
   at `/play`, with the edge changes. The root still opens V5. Built on
   2026-12-27 (see "Step 1 as built") and live on the public site since
   2026-12-29. The home was rebuilt as the arcade on 2026-12-30. A phone
   check over cellular is still to do.
2. **Focus mode:** gamepad and keyboard navigation, the letter picker and TV
   type sizes. Built on 2026-12-30 (see "Step 2 as built"); a check with a
   real gamepad on a TV is still to do.
3. **Play screen:** overlay bar, problem banner, `?debug=1` diagnostics and
   the portrait prompt. Built on 2026-12-30 (see "Step 3 as built"); Play,
   Join and Watch no longer open V5. A real game over the public edge, on a
   phone and with a gamepad, is still to try.
4. **Acceptance:** physical checks on iOS and Android phones, and on a TV or
   seat with a standard gamepad. The owner decided on 2026-12-30 not to keep
   V5 as a fallback: the old pages were removed and the root points at
   `/play` (2026-12-31, ADR-0012), ahead of these checks.

Each step lands with Node tests in `tools/test-*.cjs`, as the earlier clients
do. Steps 1 to 3 also get a real-browser check with synthetic fixtures.

## Open questions for the project owner

- Should focus mode also be the default on desktop browsers, or only after a
  gamepad press?
- Is a per-game Admin flag for touch suitability wanted now, or is the button
  count enough to start?
- ~~Keep the "V6" name in the address, or move to a stable path?~~ Decided on
  2026-12-27: `/play`.
