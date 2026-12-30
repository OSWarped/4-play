/* Client V6 lab: two clickable mockups of the arcade home, for the owner to compare.
   /play/lab/floor      the arcade floor is home: aisles of cabinets, walked one at a time
   /play/lab/spotlight  one big cabinet is home, with the floor one tap away
   /play/lab/arcade     the spotlight with genre filters, a row of cabinets and a wall view
   Both use the V2 adapter for sign-in and API paths, like /play. Nothing here starts
   a game: Play and Join hand off to /client-v5?game=<id>. Add ?demo=live to show two
   pretend live sessions, so the "people first" parts can be seen on a quiet night. */
(function (root) {
  "use strict";
  const Carousel = root.FourPlayCarousel || (typeof require === "function" ? require("../../client/carousel.js") : null);

  // ---- Pure helpers (tested in tools/test-play-lab.cjs) -------------------------------

  // Aisles group games by genre. Games without a genre stand on the Classics wall
  // until Admin fills one in.
  const AISLES = [
    { id: "fight", name: "Fight corner", genres: ["Fighting"] },
    { id: "brawl", name: "Brawler row", genres: ["Beat 'em up"] },
    { id: "action", name: "Action alley", genres: ["Platform", "Run and gun", "Shooter", "Flight Sim"] },
    { id: "sports", name: "Sports & wrestling", genres: ["Sports", "Wrestling"] },
    { id: "classics", name: "Classics wall", genres: null },
  ];
  const IDLE_MS = 25000, ATTRACT_STEP_MS = 7000, MAX_PANEL_BUTTONS = 6;

  function aisleOf(game) {
    const genre = typeof game?.metadata?.genre === "string" ? game.metadata.genre.trim() : "";
    return (AISLES.find(aisle => aisle.genres?.includes(genre)) || AISLES[AISLES.length - 1]).id;
  }
  function aisles(games) {
    return AISLES.map(aisle => ({ id: aisle.id, name: aisle.name, games: (games || []).filter(game => aisleOf(game) === aisle.id) }))
      .filter(aisle => aisle.games.length);
  }
  // Catalog names carry ROM set details: "Strider (USA, B-Board 89624B-2)" reads as "Strider".
  function shortTitle(game) {
    let title = [game?.metadata?.sort_title, game?.display_name, game?.id]
      .find(value => typeof value === "string" && value.trim())?.trim() || "Untitled game";
    while (/\)\s*$/.test(title) && title.lastIndexOf(" (") > 0) title = title.slice(0, title.lastIndexOf(" (")).trim();
    return title;
  }
  function profile(game) {
    return (game?.availability || []).map(entry => entry?.profile || {})[0] || {};
  }
  function playerCount(game) {
    const value = game?.metadata?.player_count || profile(game).max_players;
    return Number.isInteger(value) && value > 0 ? value : null;
  }
  function buttonCount(game) {
    const value = profile(game).buttons_per_player;
    return Number.isInteger(value) && value >= 0 ? Math.min(value, MAX_PANEL_BUTTONS) : null;
  }
  function liveSessions(sessions, gameId) {
    return (sessions || []).filter(session => session?.state === "active" && (gameId === undefined || session.game_id === gameId));
  }
  function openSeats(session) {
    return (session?.player_slots || []).filter(slot => slot?.state === "open").length;
  }
  function takenSeats(session) {
    return (session?.player_slots || []).filter(slot => slot?.state === "occupied" || slot?.state === "reserved").length;
  }
  // "2 playing · 1 seat open", for a game's live sessions together.
  function joinable(sessions) {
    return (sessions || []).some(session => openSeats(session) > 0);
  }
  function liveText(sessions) {
    if (!sessions.length) return "";
    const playing = sessions.reduce((total, session) => total + takenSeats(session), 0);
    const open = sessions.reduce((total, session) => total + openSeats(session), 0);
    const parts = [playing ? `${playing} playing` : "Live"];
    if (open) parts.push(`${open} ${open === 1 ? "seat" : "seats"} open`);
    return parts.join(" · ");
  }
  function facts(game) {
    const metadata = game?.metadata || {};
    const players = playerCount(game);
    return [metadata.release_year, metadata.manufacturer, players ? `${players} ${players === 1 ? "player" : "players"}` : null, metadata.genre]
      .filter(value => value !== undefined && value !== null && String(value).trim()).join(" · ");
  }
  // A small stable hash, so the spotlight's order changes daily but not on every visit.
  function hash(text) {
    let value = 2166136261;
    for (const character of text) value = Math.imul(value ^ character.codePointAt(0), 16777619) >>> 0;
    return value;
  }
  // Live games first, then games with a logo (they make the best spotlight), each in a
  // daily order.
  function spotlightOrder(games, sessions, day) {
    const live = new Set(liveSessions(sessions).map(session => session.game_id));
    const rank = game => (live.has(game.id) ? 0 : game?.metadata?.logo_path ? 1 : 2);
    return [...(games || [])].sort((a, b) => rank(a) - rank(b) || hash(`${day}:${a.id}`) - hash(`${day}:${b.id}`) || String(a.id).localeCompare(String(b.id)));
  }
  // Two pretend sessions for ?demo=live: one with a seat open, one full.
  function demoSessions(games) {
    const picks = (games || []).filter(game => (playerCount(game) || 0) >= 2).slice(0, 2);
    return picks.map((game, index) => ({
      id: `demo-${index}`, game_id: game.id, state: "active", demo: true,
      player_slots: Array.from({ length: Math.min(playerCount(game), 4) }, (_, slot) => ({
        player_number: slot + 1, state: index === 0 && slot === Math.min(playerCount(game), 4) - 1 ? "open" : "occupied",
      })),
    }));
  }
  // The arcade page's filters: "Playing now" first while anyone plays, then all games,
  // then the aisles that have games.
  function arcadeFilters(games, sessions) {
    const live = new Set(liveSessions(sessions).map(session => session.game_id));
    const playing = (games || []).filter(game => live.has(game.id)).length;
    return [...(playing ? [{ id: "live", name: "Playing now", count: playing }] : []),
      { id: "all", name: "All games", count: (games || []).length },
      ...aisles(games).map(aisle => ({ id: aisle.id, name: aisle.name, count: aisle.games.length }))];
  }
  // Ways to order the arcade. A-Z is the default; the others fall back to A-Z on ties.
  const SORTS = [
    { id: "az", name: "A–Z" },
    { id: "popular", name: "Most played" },
    { id: "newest", name: "Newest" },
    { id: "oldest", name: "Oldest" },
    { id: "players", name: "Most players" },
  ];
  const titleOrder = new Intl.Collator(undefined, { sensitivity: "base", numeric: true });
  function releaseYear(game) {
    const value = Number(game?.metadata?.release_year);
    return Number.isInteger(value) && value > 0 ? value : null;
  }
  function recentPlays(game) {
    const value = game?.recent_sessions;
    return Number.isInteger(value) && value > 0 ? value : 0;
  }
  function byTitle(a, b) {
    return titleOrder.compare(shortTitle(a), shortTitle(b)) || String(a.id).localeCompare(String(b.id));
  }
  // Year sorts put games without a year last, A-Z: they are not older or newer than any.
  function sortGames(games, sort) {
    const list = [...(games || [])];
    const key = {
      popular: game => -recentPlays(game),
      newest: game => (releaseYear(game) === null ? Infinity : -releaseYear(game)),
      oldest: game => releaseYear(game) ?? Infinity,
      players: game => -(playerCount(game) || 0),
    }[sort];
    return list.sort((a, b) => (key ? (key(a) === key(b) ? 0 : key(a) < key(b) ? -1 : 1) : 0) || byTitle(a, b));
  }
  // The first game without a year in a year sort, where the row marks "Year unknown".
  function undatedFrom(list, sort) {
    if (sort !== "newest" && sort !== "oldest") return -1;
    const at = list.findIndex(game => releaseYear(game) === null);
    return at > 0 ? at : -1;
  }
  function sortId(value) {
    return SORTS.some(sort => sort.id === value) ? value : "az";
  }
  function filterGames(games, sessions, filter, sort) {
    const ordered = sortGames(games, sortId(sort));
    if (filter === "live") {
      const live = new Set(liveSessions(sessions).map(session => session.game_id));
      return ordered.filter(game => live.has(game.id));
    }
    return filter === "all" ? ordered : ordered.filter(game => aisleOf(game) === filter);
  }
  // catalog-admin seed-placeholders writes media/<id>/<kind>.svg images that print
  // "4-Play placeholder" and the ROM name. Admin may also store a real SVG at that
  // path, so only the text inside tells them apart.
  const ART_FIELDS = ["marquee_path", "logo_path", "screenshot_path", "artwork_path"];
  const PLACEHOLDER_MARK = "4-Play placeholder";
  function mayBePlaceholder(path) {
    return typeof path === "string" && /\.svg$/i.test(path);
  }
  function isPlaceholderSvg(text) {
    return typeof text === "string" && text.includes(PLACEHOLDER_MARK);
  }
  // The game with placeholder art paths taken out, so the usual fallbacks apply.
  function withoutArt(game, paths) {
    const drop = new Set(paths);
    const metadata = { ...(game?.metadata || {}) };
    for (const field of ART_FIELDS) if (drop.has(metadata[field])) metadata[field] = null;
    return { ...game, metadata };
  }
  // ---- The fact sheet: everything the catalog knows about a game, in plain words ----
  function plural(count, one, many = `${one}s`) {
    return `${count} ${count === 1 ? one : many}`;
  }
  function text(value) {
    return typeof value === "string" && value.trim() ? value.trim() : null;
  }
  function screenText(game) {
    const { width, height, refresh_hz: hz, rotation_degrees: rotation } = profile(game);
    const parts = [];
    if (rotation === 90 || rotation === 270) parts.push("Vertical");
    else if (rotation === 0 || rotation === 180) parts.push("Horizontal");
    if (Number.isInteger(width) && Number.isInteger(height) && width > 0 && height > 0) parts.push(`${width}×${height}`);
    if (typeof hz === "number" && hz > 0) parts.push(`${Math.round(hz * 10) / 10}\u00a0Hz`);
    return parts.length ? parts.join(" · ") : null;
  }
  function controlsText(game) {
    const value = profile(game).buttons_per_player;
    if (!Number.isInteger(value) || value < 0) return null;
    return value ? `Joystick + ${plural(value, "button")}` : "Joystick";
  }
  function playsText(game) {
    const plays = recentPlays(game);
    return plays ? `${plural(plays, "time")} this month` : "Not yet this month";
  }
  // Label and value pairs for what is known; unknown facts are left out, not guessed.
  function specRows(game) {
    const metadata = game?.metadata || {};
    const players = playerCount(game);
    return [
      ["Released", releaseYear(game) ? String(releaseYear(game)) : null],
      ["Maker", text(metadata.manufacturer)],
      ["Genre", text(metadata.genre)],
      ["Players", players ? String(players) : null],
      ["Controls", controlsText(game)],
      ["Screen", screenText(game)],
      ["Played", playsText(game)],
    ].filter(([, value]) => value);
  }
  // Named characters from the player slots: "P1 Leonardo", in player order.
  function characters(game) {
    return (game?.metadata?.player_slots || [])
      .filter(slot => text(slot?.character) && Number.isInteger(slot.player_number))
      .sort((a, b) => a.player_number - b.player_number)
      .map(slot => ({ player: slot.player_number, name: slot.character.trim() }));
  }
  // The flyer is the artwork image, unless it is only the screenshot again.
  function flyerPath(game) {
    const metadata = game?.metadata || {};
    const path = text(metadata.artwork_path);
    return path && path !== metadata.screenshot_path ? path : null;
  }
  function playLink(id) {
    return `/client-v5?game=${encodeURIComponent(id)}`;
  }

  const api = { AISLES, SORTS, IDLE_MS, ATTRACT_STEP_MS, aisleOf, aisles, shortTitle, playerCount, buttonCount, liveSessions,
    openSeats, takenSeats, liveText, facts, spotlightOrder, arcadeFilters, sortGames, undatedFrom, sortId, recentPlays,
    filterGames, demoSessions, playLink, joinable, mayBePlaceholder, isPlaceholderSvg, withoutArt, screenText, controlsText, playsText,
    specRows, characters, flyerPath };
  if (typeof module !== "undefined" && module.exports) module.exports = api;

  // ---- Page --------------------------------------------------------------------------

  const lab = root.document?.body?.dataset.lab;
  if (lab !== "floor" && lab !== "spotlight" && lab !== "arcade") return;
  const document = root.document, adapter = root.FourPlayV2;
  const reducedMotion = root.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
  const demo = new URLSearchParams(root.location.search).get("demo") === "live";
  const state = { games: [], sessions: [], byId: new Map(), lastInput: Date.now(), lastStep: 0 };
  const today = new Date().toISOString().slice(0, 10);
  const $ = selector => document.querySelector(selector);

  function el(tag, properties = {}, children = []) {
    const node = document.createElement(tag);
    for (const [name, value] of Object.entries(properties)) {
      if (value === undefined || value === null) continue;
      if (name === "dataset") Object.assign(node.dataset, value);
      else if (name.startsWith("aria-") || name === "role") node.setAttribute(name, value);
      else node[name] = value;
    }
    node.append(...children.filter(child => child !== null && child !== undefined && child !== false));
    return node;
  }

  // Artwork: one load per game and role, four at a time; urgent loads jump the queue.
  const artwork = new Map(), queue = [];
  let loading = 0;
  // Each SVG path is read once to see whether it is a seeded placeholder.
  const placeholderChecks = new Map();
  function isPlaceholder(path) {
    if (!mayBePlaceholder(path)) return Promise.resolve(false);
    if (!placeholderChecks.has(path)) {
      placeholderChecks.set(path, adapter.artworkEnvironment.fetch(Carousel.assetUrl(path), { headers: adapter.headers })
        .then(response => (response.ok ? response.text() : "")).then(isPlaceholderSvg).catch(() => false));
    }
    return placeholderChecks.get(path);
  }
  const cleaned = new Map();
  function cleanGame(game) {
    if (!cleaned.has(game.id)) {
      const paths = ART_FIELDS.map(field => game.metadata?.[field]).filter(mayBePlaceholder);
      cleaned.set(game.id, Promise.all(paths.map(path => isPlaceholder(path).then(fake => (fake ? path : null))))
        .then(fakes => withoutArt(game, fakes.filter(Boolean))));
    }
    return cleaned.get(game.id);
  }
  function pump() {
    while (loading < 4 && queue.length) {
      const job = queue.shift();
      loading += 1;
      let url = null;
      cleanGame(job.game)
        .then(game => (job.role === "flyer"
          ? new Carousel.ArtworkLoader(adapter.artworkEnvironment).load(
            { ...game, metadata: { artwork_path: flyerPath(game) } }, adapter.headers, value => { url = value; }, "photo")
          : new Carousel.ArtworkLoader(adapter.artworkEnvironment).load(game, adapter.headers, value => { url = value; }, job.role)))
        .catch(() => {})
        .finally(() => { loading -= 1; job.resolve(url); pump(); });
    }
  }
  function art(game, role, urgent = false) {
    const key = `${game.id}\n${role}`;
    if (!artwork.has(key)) {
      artwork.set(key, new Promise(resolve => {
        const job = { game, role, resolve };
        if (urgent) queue.unshift(job); else queue.push(job);
        pump();
      }));
    }
    return artwork.get(key);
  }
  function fill(image, game, role, { urgent = false, missing } = {}) {
    art(game, role, urgent).then(url => {
      if (!url) { missing?.(); return; }
      image.onload = () => image.classList.add("ready");
      image.onerror = () => missing?.();
      image.src = url;
    });
  }

  // The room takes a blurred wash of the game in front of you.
  let backdropFront = null;
  function setBackdrop(game) {
    const layers = document.querySelectorAll(".backdrop");
    if (layers.length < 2) return;
    art(game, "photo", true).then(url => {
      if (!url || state.current?.id !== game.id) return;
      const next = layers[0] === backdropFront ? layers[1] : layers[0];
      next.style.backgroundImage = `url("${url}")`;
      next.classList.add("show");
      backdropFront?.classList.remove("show");
      backdropFront = next;
    });
  }

  function liveFor(id) { return liveSessions(state.sessions, id); }

  // ---- Step up: the instruction card -------------------------------------------------

  const card = $("#card");
  function openCard(game) {
    const metadata = game.metadata || {};
    const live = liveFor(game.id);
    const canJoin = joinable(live);
    const photo = el("img", { className: "card-photo", alt: "" });
    const logo = el("img", { className: "card-logo", alt: shortTitle(game) });
    const heading = el("h2", { id: "card-title", textContent: shortTitle(game) });
    const buttons = buttonCount(game);
    const how = metadata.control_notes?.trim()
      || [playerCount(game) ? `${playerCount(game)} ${playerCount(game) === 1 ? "player" : "players"}` : null,
        buttons !== null ? `joystick and ${buttons} ${buttons === 1 ? "button" : "buttons"}` : "joystick"].filter(Boolean).join(", ");
    $("#card-body").replaceChildren(...[
      el("div", { className: "card-media" }, [photo, logo]),
      el("div", { className: "card-text" }, [
        heading,
        live.length ? el("p", { className: "live-line", textContent: `● ${liveText(live)}` }) : null,
        el("dl", { className: "specs card-specs" }, specRows(game).flatMap(([label, value]) => [el("dt", { textContent: label }), el("dd", { textContent: value })])),
        characters(game).length ? el("p", { className: "muted card-cast", textContent: `Play as ${characters(game).map(({ player, name }) => `${name} (P${player})`).join(", ")}` }) : null,
        el("div", { className: "instructions" }, [
          el("h3", { textContent: "How to play" }),
          el("p", { textContent: how }),
          metadata.description?.trim() ? el("p", { className: "muted", textContent: metadata.description.trim() }) : null,
        ]),
        el("div", { className: "actions" }, [
          el("a", { className: "coin", href: playLink(game.id), textContent: canJoin ? "Join game" : "Play" }),
          live.length ? el("a", { className: "ghost", href: playLink(game.id), textContent: "Watch" }) : null,
          flyerPath(game) && flyer ? el("button", { className: "ghost", type: "button", textContent: "View flyer", onclick: () => openFlyer(game) }) : null,
          el("button", { className: "ghost", type: "button", textContent: "Back", onclick: () => card.close() }),
        ]),
        el("p", { className: "muted small", textContent: "Mockup: Play opens the game in the arcade player (V5)." }),
      ]),
    ].filter(Boolean));
    fill(photo, game, "photo", { urgent: true });
    fill(logo, game, "logo", { urgent: true, missing: () => logo.remove() });
    logo.addEventListener("load", () => heading.classList.add("visually-hidden"));
    if (!card.open) card.showModal();
    card.querySelector(".coin").focus({ preventScroll: true });
  }
  card.addEventListener("click", event => { if (event.target === card) card.close(); });

  // ---- Search, shared by both pages --------------------------------------------------

  const search = $("#search"), searchInput = $("#search-input"), results = $("#search-results");
  function openSearch() {
    searchInput.value = "";
    renderResults();
    search.showModal();
    searchInput.focus();
  }
  function renderResults() {
    const needle = searchInput.value.trim().toLowerCase();
    const found = state.games.filter(game => !needle || [shortTitle(game), game.id, game.metadata?.genre, game.metadata?.manufacturer]
      .filter(Boolean).join(" ").toLowerCase().includes(needle)).sort((a, b) => shortTitle(a).localeCompare(shortTitle(b)));
    results.replaceChildren(...found.map(game => el("li", {}, [el("button", { type: "button", onclick: () => { search.close(); goTo(game); } }, [
      el("span", { textContent: shortTitle(game) }),
      el("span", { className: "muted", textContent: AISLES.find(aisle => aisle.id === aisleOf(game)).name }),
    ])])));
    $("#search-count").textContent = `${found.length} ${found.length === 1 ? "game" : "games"}`;
  }
  searchInput.addEventListener("input", renderResults);
  $("#search-open").addEventListener("click", openSearch);
  search.addEventListener("click", event => { if (event.target === search) search.close(); });

  // ---- Input: touch, pointer, keyboard and gamepad -----------------------------------

  // The flyer, full size: the original image, not the thumbnail the panel shows.
  const flyer = $("#flyer");
  // Originals are large (a flyer is often near 1 MB), so each is fetched once, only
  // when shown big: in the viewer, or in the panel on a wide screen.
  const originals = new Map();
  function originalArt(path) {
    if (!originals.has(path)) {
      originals.set(path, adapter.artworkEnvironment.fetch(Carousel.assetUrl(path), { headers: adapter.headers })
        .then(response => (response.ok ? response.blob() : null))
        .then(blob => (blob?.type.startsWith("image/") ? root.URL.createObjectURL(blob) : null))
        .catch(() => null));
    }
    return originals.get(path);
  }
  const wideScreen = root.matchMedia?.("(min-width: 900px) and (min-height: 640px)");
  async function openFlyer(game) {
    const path = flyerPath(game);
    if (!flyer || !path) return;
    const image = flyer.querySelector("img");
    image.alt = `${shortTitle(game)} arcade flyer`;
    image.removeAttribute("src");
    flyer.querySelector(".flyer-title").textContent = `${shortTitle(game)} · arcade flyer`;
    if (!flyer.open) flyer.showModal();
    const url = await originalArt(path);
    if (!flyer.open) return;
    if (url) image.src = url; else flyer.close();
  }
  flyer?.addEventListener("click", () => flyer.close());
  function anyDialogOpen() { return card.open || search.open || Boolean(flyer?.open); }
  function noteInput() {
    state.lastInput = Date.now();
    document.body.classList.remove("attract");
  }
  for (const type of ["pointerdown", "keydown", "wheel", "touchstart"]) root.addEventListener(type, noteInput, { passive: true });

  let handlers = {};
  root.addEventListener("keydown", event => {
    if (search.open) return;
    const name = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down", Enter: "select", " ": "select",
      "[": "prevFilter", "]": "nextFilter", w: "toggle", W: "toggle", s: "sort", S: "sort" }[event.key];
    if (event.key === "/" && !anyDialogOpen()) { event.preventDefault(); openSearch(); return; }
    if (!name || card.open || event.target.closest?.("input, select, textarea")) return;
    if (name === "select" && event.target.closest?.("a, button:not(.cabinet):not(.thumb)")) return;
    event.preventDefault();
    handlers[name]?.();
  });
  // Standard-mapping gamepads: d-pad or left stick moves, A selects, B backs out.
  const padState = new Map();
  function pollPads() {
    for (const pad of root.navigator.getGamepads?.() || []) {
      if (!pad) continue;
      const pressed = {
        up: pad.buttons[12]?.pressed || pad.axes[1] < -0.6, down: pad.buttons[13]?.pressed || pad.axes[1] > 0.6,
        left: pad.buttons[14]?.pressed || pad.axes[0] < -0.6, right: pad.buttons[15]?.pressed || pad.axes[0] > 0.6,
        select: pad.buttons[0]?.pressed, back: pad.buttons[1]?.pressed, search: pad.buttons[3]?.pressed,
        toggle: pad.buttons[2]?.pressed, prevFilter: pad.buttons[4]?.pressed, nextFilter: pad.buttons[5]?.pressed,
        sort: pad.buttons[8]?.pressed,
      };
      for (const [name, down] of Object.entries(pressed)) {
        const key = `${pad.index}:${name}`, last = padState.get(key);
        const now = performance.now();
        // The first press acts at once; holding repeats after a pause, then faster.
        if (down && (!last || now - last.time > (last.repeat ? 140 : 380))) {
          padState.set(key, { time: now, repeat: Boolean(last) });
          noteInput();
          if (name === "back") { if (flyer?.open) flyer.close(); else if (search.open) search.close(); else if (card.open) card.close(); }
          else if (name === "search") { if (!anyDialogOpen()) openSearch(); }
          else if (name === "select" && card.open) card.querySelector(".coin")?.click();
          else if (!anyDialogOpen()) handlers[name]?.();
        } else if (!down) padState.delete(key);
      }
    }
    root.requestAnimationFrame(pollPads);
  }
  root.addEventListener("gamepadconnected", () => { if (!pollPads.started) { pollPads.started = true; pollPads(); } });

  // Attract: left alone, the page walks the floor by itself.
  function attractTick() {
    if (anyDialogOpen() || document.hidden || reducedMotion) return;
    const now = Date.now();
    if (now - state.lastInput < IDLE_MS) return;
    document.body.classList.add("attract");
    if (now - state.lastStep >= ATTRACT_STEP_MS) { state.lastStep = now; handlers.attract?.(); }
  }

  // ---- Floor-as-home ------------------------------------------------------------------

  let goTo = () => {};
  function cabinet(game, index) {
    const live = liveFor(game.id);
    const marqueeImage = el("img", { className: "marquee-art", alt: "" });
    const marqueeLogo = el("img", { className: "marquee-logo", alt: "" });
    const generated = el("div", { className: "marquee-made" }, [marqueeLogo, el("span", { className: "marquee-title", textContent: shortTitle(game) })]);
    const screen = el("img", { className: "screen-art", alt: "" });
    const buttons = buttonCount(game);
    const node = el("button", {
      type: "button", className: `cabinet${live.length ? " live" : ""}${joinable(live) ? " joinable" : ""}`, dataset: { id: game.id, index: String(index) },
      "aria-label": [shortTitle(game), playerCount(game) ? `${playerCount(game)} players` : null, live.length ? liveText(live) : null].filter(Boolean).join(", "),
    }, [
      el("div", { className: "marquee" }, [marqueeImage, generated]),
      el("div", { className: "bezel" }, [el("div", { className: "screen" }, [screen, el("span", { className: "scanlines" })])]),
      el("div", { className: "panel", "aria-hidden": "true" }, [
        el("span", { className: "stick" }),
        el("span", { className: "buttons" }, Array.from({ length: buttons ?? 2 }, (_, slot) => el("span", { className: `button b${slot}` }))),
      ]),
      el("div", { className: "plate" }, [
        el("span", { className: "plate-title", textContent: shortTitle(game) }),
        el("span", { className: "plate-meta", textContent: live.length ? `● ${liveText(live)}` : [playerCount(game) ? `${playerCount(game)}P` : null, game.metadata?.release_year].filter(Boolean).join(" · ") }),
      ]),
    ]);
    node._game = game;
    node._load = () => {
      if (node._loaded) return;
      node._loaded = true;
      fill(screen, game, "photo");
      const makeMarquee = () => { node.classList.add("made-marquee"); fill(marqueeLogo, game, "logo", { missing: () => generated.classList.add("text-only") }); };
      if (game.metadata?.marquee_path) fill(marqueeImage, game, "marquee", { missing: makeMarquee }); else makeMarquee();
    };
    return node;
  }

  function startFloor() {
    const signs = $("#signs"), track = $("#track"), entrance = $("#entrance");
    let groups = [], aisleIndex = 0, focusIndex = 0, frame = 0;
    const cabinets = () => [...track.children];

    function renderEntrance() {
      const live = liveSessions(state.sessions);
      entrance.replaceChildren(...(live.length ? [
        el("h2", { textContent: "Playing now" }),
        el("div", { className: "live-strip" }, live.map(session => {
          const game = state.byId.get(session.game_id) || { id: session.game_id, metadata: {} };
          const thumb = el("img", { alt: "" });
          fill(thumb, game, "photo");
          return el("div", { className: "live-card" }, [
            thumb,
            el("div", {}, [
              el("strong", { textContent: shortTitle(game) }),
              el("span", { textContent: `● ${liveText([session])}${session.demo ? " (demo)" : ""}` }),
              el("span", { className: "live-actions" }, [
                openSeats(session) ? el("a", { className: "coin small", href: playLink(game.id), textContent: "Join" }) : null,
                el("a", { className: "ghost small", href: playLink(game.id), textContent: "Watch" }),
                el("button", { className: "ghost small", type: "button", textContent: "Find it", onclick: () => goTo(game) }),
              ]),
            ]),
          ]);
        })),
      ] : [el("p", { className: "quiet", textContent: "Nobody's playing right now. Walk the floor and start something." })]));
    }

    function renderSigns() {
      signs.replaceChildren(...groups.map((group, index) => el("button", {
        type: "button", className: "sign", role: "tab", "aria-selected": String(index === aisleIndex),
        textContent: group.name, onclick: () => showAisle(index, 0),
      }, [el("small", { textContent: ` ${group.games.length}` })])));
      signs.children[aisleIndex]?.scrollIntoView({ block: "nearest", inline: "center", behavior: reducedMotion ? "auto" : "smooth" });
    }

    function showAisle(index, focus = 0) {
      aisleIndex = (index + groups.length) % groups.length;
      renderSigns();
      const games = groups[aisleIndex].games;
      track.replaceChildren(...games.map(cabinet));
      track.setAttribute("aria-label", groups[aisleIndex].name);
      focusIndex = -1;
      root.requestAnimationFrame(() => { scrollToIndex(focus, "instant"); layout(); });
    }

    function scrollToIndex(index, behavior = reducedMotion ? "instant" : "smooth") {
      const items = cabinets();
      if (!items.length) return;
      const target = items[Math.max(0, Math.min(items.length - 1, index))];
      track.scrollTo({ left: target.offsetLeft + target.offsetWidth / 2 - track.clientWidth / 2, behavior });
    }

    // Coverflow: each cabinet shrinks and turns with its distance from the centre.
    function layout() {
      frame = 0;
      const items = cabinets();
      if (!items.length) return;
      const centre = track.scrollLeft + track.clientWidth / 2;
      let nearest = 0, best = Infinity;
      items.forEach((item, index) => {
        const width = item.offsetWidth || 1;
        const distance = (item.offsetLeft + width / 2 - centre) / width;
        const away = Math.min(Math.abs(distance), 3);
        item.style.setProperty("--scale", String(1 - Math.min(away, 2) * 0.17));
        item.style.setProperty("--turn", `${Math.max(-38, Math.min(38, -distance * 22))}deg`);
        item.style.setProperty("--dim", String(1 - away * 0.24));
        item.style.zIndex = String(10 - Math.round(away * 2));
        if (Math.abs(distance) < best) { best = Math.abs(distance); nearest = index; }
      });
      if (nearest !== focusIndex) focus(nearest);
    }
    function focus(index) {
      const items = cabinets();
      focusIndex = index;
      items.forEach((item, position) => {
        item.classList.toggle("focus", position === index);
        item.tabIndex = position === index ? 0 : -1;
        if (Math.abs(position - index) <= 3) item._load();
      });
      const game = items[index]?._game;
      if (!game) return;
      state.current = game;
      setBackdrop(game);
      $("#hint").textContent = `${groups[aisleIndex].name} · ${index + 1} of ${items.length}`;
    }
    track.addEventListener("scroll", () => { if (!frame) frame = root.requestAnimationFrame(layout); }, { passive: true });
    root.addEventListener("resize", () => scrollToIndex(focusIndex, "instant"));
    track.addEventListener("click", event => {
      const item = event.target.closest(".cabinet");
      if (!item) return;
      const index = cabinets().indexOf(item);
      if (index === focusIndex) openCard(item._game); else scrollToIndex(index);
    });

    handlers = {
      left: () => scrollToIndex(focusIndex - 1),
      right: () => scrollToIndex(focusIndex + 1),
      up: () => showAisle(aisleIndex - 1, 0),
      down: () => showAisle(aisleIndex + 1, 0),
      select: () => { const game = cabinets()[focusIndex]?._game; if (game) openCard(game); },
      attract: () => {
        if (focusIndex < cabinets().length - 1) scrollToIndex(focusIndex + 1);
        else showAisle(aisleIndex + 1, 0);
      },
    };
    goTo = game => {
      const index = groups.findIndex(group => group.id === aisleOf(game));
      if (index < 0) return;
      const position = groups[index].games.findIndex(candidate => candidate.id === game.id);
      if (index === aisleIndex) scrollToIndex(position); else showAisle(index, position);
    };

    return {
      render(first) {
        groups = aisles(state.games);
        renderEntrance();
        if (first) {
          // Start in the aisle of the first live game, if any.
          const live = liveSessions(state.sessions)[0];
          const start = live ? Math.max(0, groups.findIndex(group => group.id === aisleOf(state.byId.get(live.game_id) || {}))) : 0;
          showAisle(start, live ? groups[start].games.findIndex(game => game.id === live.game_id) : 0);
        } else {
          for (const item of cabinets()) {
            const live = liveFor(item.dataset.id);
            item.classList.toggle("live", live.length > 0);
            item.querySelector(".plate-meta").textContent = live.length ? `● ${liveText(live)}`
              : [playerCount(item._game) ? `${playerCount(item._game)}P` : null, item._game.metadata?.release_year].filter(Boolean).join(" · ");
          }
        }
      },
    };
  }

  // ---- The big game: logo, facts and Play, shared by the spotlight and arcade pages ----

  // The arcade's panel: a flyer beside a spec list, the characters and the control notes.
  function sheetParts(game) {
    const path = flyerPath(game);
    const image = path ? el("img", { className: "flyer-art", alt: "" }) : null;
    const flyerButton = image ? el("button", {
      type: "button", className: "flyer-thumb", hidden: true, "aria-label": `${shortTitle(game)} arcade flyer, full size`, onclick: () => openFlyer(game),
    }, [image]) : null;
    if (image) fill(image, game, "flyer", { urgent: true, missing: () => flyerButton.remove() });
    image?.addEventListener("load", () => {
      flyerButton.hidden = false;
      // The thumbnail is 256 pixels wide; a wide screen shows the flyer bigger than that.
      if (wideScreen?.matches && !image.dataset.original) {
        image.dataset.original = "pending";
        originalArt(path).then(url => { if (url && image.isConnected) { image.dataset.original = "yes"; image.src = url; } });
      }
    }, { once: false });
    const rows = specRows(game);
    const cast = characters(game);
    const notes = text(game.metadata?.control_notes);
    return [
      el("div", { className: `sheet${path ? " has-flyer" : ""}` }, [
        flyerButton,
        el("dl", { className: "specs" }, rows.flatMap(([label, value]) => [el("dt", { textContent: label }), el("dd", { textContent: value })])),
      ]),
      cast.length ? el("ul", { className: "cast", "aria-label": "Characters" }, cast.map(({ player, name }) =>
        el("li", { className: `p${Math.min(player, 4)}` }, [el("span", { textContent: `P${player}` }), ` ${name}`]))) : null,
      notes ? el("p", { className: "notes" }, [el("strong", { textContent: "Controls " }), notes]) : null,
    ];
  }
  function renderInfo(container, game, extra = [], { sheet = false } = {}) {
    const live = liveFor(game.id);
    const canJoin = joinable(live);
    const logo = el("img", { className: "spot-logo", alt: shortTitle(game) });
    const title = el("h1", { className: "spot-title", textContent: shortTitle(game) });
    const description = game.metadata?.description?.trim();
    const parts = sheet ? sheetParts(game) : [];
    container.replaceChildren(...[
      el("div", { className: "spot-brand" }, [logo, title, canJoin ? el("span", { className: "seat-badge", textContent: "Seat open" }) : null]),
      facts(game) ? el("p", { className: "facts", textContent: facts(game) }) : null,
      live.length ? el("p", { className: `live-line${canJoin ? " joinable" : ""}`, textContent: `● ${liveText(live)}` }) : null,
      ...parts.slice(0, 2),
      description ? el("p", { className: "spot-description", textContent: description }) : null,
      ...parts.slice(2),
      el("div", { className: "actions" }, [
        el("a", { className: "coin", href: playLink(game.id), textContent: canJoin ? "Join game" : "Play" }),
        el("button", { className: "ghost", type: "button", textContent: "How to play", onclick: () => openCard(game) }),
        ...extra,
      ]),
    ].filter(Boolean));
    logo.addEventListener("load", () => title.classList.add("visually-hidden"));
    fill(logo, game, "logo", { urgent: true, missing: () => logo.remove() });
    container.classList.remove("enter");
    void container.offsetWidth;
    container.classList.add("enter");
  }

  // ---- Spotlight-as-home --------------------------------------------------------------

  function startSpotlight() {
    const strip = $("#strip"), ribbon = $("#ribbon");
    let order = [], index = 0;

    function renderRibbon() {
      const live = liveSessions(state.sessions);
      ribbon.hidden = !live.length;
      ribbon.replaceChildren(...(live.length ? [el("span", { className: "ribbon-label", textContent: "Playing now" }), ...live.map(session => {
        const game = state.byId.get(session.game_id) || { id: session.game_id, metadata: {} };
        return el("button", { type: "button", className: "pill", onclick: () => goTo(game) }, [
          el("strong", { textContent: shortTitle(game) }), el("span", { textContent: ` ${liveText([session])}${session.demo ? " (demo)" : ""}` }),
        ]);
      })] : []));
    }

    function renderStrip() {
      strip.replaceChildren(...order.map((game, position) => {
        const thumb = el("img", { alt: "" });
        const button = el("button", { type: "button", className: `thumb${liveFor(game.id).length ? " live" : ""}`, "aria-label": shortTitle(game), dataset: { index: String(position) },
          onclick: () => show(position) }, [thumb, el("span", { textContent: shortTitle(game) })]);
        button._load = () => { if (!button._loaded) { button._loaded = true; fill(thumb, game, "photo"); } };
        return button;
      }));
    }

    function show(position, fromAttract = false) {
      if (!order.length) return;
      index = (position + order.length) % order.length;
      const game = order[index];
      state.current = game;
      renderInfo($("#info"), game, [el("a", { className: "ghost", href: "/play/lab/floor", textContent: "Explore the floor" })]);
      setBackdrop(game);
      [...strip.children].forEach((thumb, position) => {
        thumb.classList.toggle("current", position === index);
        thumb.setAttribute("aria-current", position === index ? "true" : "false");
        if (Math.abs(position - index) <= 6) thumb._load();
      });
      const current = strip.children[index];
      current?.scrollIntoView({ block: "nearest", inline: "center", behavior: reducedMotion || fromAttract === "instant" ? "auto" : "smooth" });
      for (const next of [order[index + 1], order[index - 1]]) if (next) art(next, "photo");
      $("#hint").textContent = `${index + 1} of ${order.length}`;
    }

    // Swipe the stage to move along.
    let touch = null;
    $("#stage").addEventListener("touchstart", event => { touch = event.touches[0] ? { x: event.touches[0].clientX, y: event.touches[0].clientY } : null; }, { passive: true });
    $("#stage").addEventListener("touchend", event => {
      const end = event.changedTouches[0];
      if (!touch || !end) return;
      const dx = end.clientX - touch.x, dy = end.clientY - touch.y;
      if (Math.abs(dx) > 50 && Math.abs(dx) > Math.abs(dy) * 1.5) show(index + (dx < 0 ? 1 : -1));
      touch = null;
    }, { passive: true });

    handlers = {
      left: () => show(index - 1), right: () => show(index + 1),
      select: () => openCard(order[index]),
      down: () => strip.children[index]?.focus(), up: () => $("#info .coin")?.focus(),
      attract: () => show(index + 1, true),
    };
    goTo = game => { const position = order.findIndex(candidate => candidate.id === game.id); if (position >= 0) show(position); };

    return {
      render(first) {
        renderRibbon();
        if (first) {
          order = spotlightOrder(state.games, state.sessions, today);
          renderStrip();
          show(0, "instant");
        } else {
          [...strip.children].forEach((thumb, position) => thumb.classList.toggle("live", liveFor(order[position].id).length > 0));
        }
      },
    };
  }

  // ---- Arcade: the spotlight, genre filters, a row of cabinets and a wall view --------

  function startArcade() {
    const signs = $("#signs"), row = $("#row"), info = $("#info"), toggle = $("#wall-toggle"), sorter = $("#sort");
    const SORT_KEY = "4play.lab.arcade.sort", VIEW_KEY = "4play.lab.arcade.view";
    let filter = "all", list = [], index = 0, wall = true, sort = "az";
    try { sort = sortId(root.localStorage?.getItem(SORT_KEY)); } catch { sort = "az"; }
    // The wall is the arcade's main view; the row is one switch away and remembered.
    try { wall = root.localStorage?.getItem(VIEW_KEY) !== "row"; } catch { wall = true; }
    sorter.replaceChildren(...SORTS.map(option => el("option", { value: option.id, textContent: option.name })));
    sorter.value = sort;
    const watcher = root.IntersectionObserver
      ? new root.IntersectionObserver(entries => {
        for (const entry of entries) if (entry.isIntersecting) { watcher.unobserve(entry.target); entry.target._load(); }
      }, { rootMargin: "240px" })
      : null;
    const cabinets = () => [...row.children];

    function renderSigns() {
      const options = arcadeFilters(state.games, state.sessions);
      signs.replaceChildren(...options.map(option => el("button", {
        type: "button", className: `sign${option.id === "live" ? " live" : ""}`, role: "tab",
        "aria-selected": String(option.id === filter), onclick: () => setFilter(option.id),
      }, [option.name, el("small", { textContent: ` ${option.count}` })])));
      signs.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest", inline: "center", behavior: reducedMotion ? "auto" : "smooth" });
    }
    function setFilter(id) {
      const current = list[index];
      const options = arcadeFilters(state.games, state.sessions);
      filter = options.some(option => option.id === id) ? id : "all";
      renderSigns();
      list = filterGames(state.games, state.sessions, filter, sort);
      watcher?.disconnect();
      const undated = undatedFrom(list, sort);
      row.replaceChildren(...list.map((game, position) => {
        const node = cabinet(game, position);
        if (position === undated) node.dataset.break = "Year unknown";
        plateMeta(node);
        if (watcher) watcher.observe(node); else node._load();
        return node;
      }));
      row.setAttribute("aria-label", options.find(option => option.id === filter)?.name || "Games");
      const kept = current ? list.findIndex(game => game.id === current.id) : -1;
      select(kept >= 0 ? kept : 0, "instant");
    }
    // The plate says what the order is about: plays under Most played, else players and year.
    function plateMeta(node) {
      const game = node._game, live = liveFor(game.id), plays = recentPlays(game);
      node.classList.toggle("live", live.length > 0);
      node.classList.toggle("joinable", joinable(live));
      node.querySelector(".plate-meta").textContent = live.length ? `● ${liveText(live)}`
        : sort === "popular" ? (plays ? `${plays} ${plays === 1 ? "play" : "plays"} this month` : "Not played this month")
          : [playerCount(game) ? `${playerCount(game)}P` : null, releaseYear(game)].filter(Boolean).join(" · ");
    }
    function setSort(id) {
      sort = sortId(id);
      sorter.value = sort;
      try { root.localStorage?.setItem(SORT_KEY, sort); } catch { /* private mode: the choice lasts this visit */ }
      setFilter(filter);
      // A new order is read from the front: the most played, the newest, A.
      select(0, "instant");
    }
    function stepSort() {
      const at = SORTS.findIndex(option => option.id === sort);
      setSort(SORTS[(at + 1) % SORTS.length].id);
    }
    sorter.addEventListener("change", () => setSort(sorter.value));
    function stepFilter(direction) {
      const options = arcadeFilters(state.games, state.sessions);
      const at = options.findIndex(option => option.id === filter);
      setFilter(options[(at + direction + options.length) % options.length].id);
    }
    function select(position, behavior) {
      if (!list.length) return;
      index = (position + list.length) % list.length;
      const game = list[index];
      state.current = game;
      cabinets().forEach((node, at) => {
        node.classList.toggle("focus", at === index);
        node.tabIndex = at === index ? 0 : -1;
        node.setAttribute("aria-current", at === index ? "true" : "false");
      });
      const node = cabinets()[index];
      node._load();
      node.scrollIntoView({ block: "nearest", inline: "center", behavior: behavior === "instant" || reducedMotion ? "auto" : "smooth" });
      renderInfo(info, game, [], { sheet: true });
      setBackdrop(game);
      for (const next of [list[index + 1], list[index - 1]]) if (next) art(next, "photo");
      const sortName = SORTS.find(option => option.id === sort)?.name;
      $("#hint").textContent = `${index + 1} of ${list.length} · ${sortName}`;
    }
    // Columns in the wall, for moving up and down.
    function columns() {
      const items = cabinets();
      const top = items[0]?.offsetTop;
      const count = items.findIndex(item => item.offsetTop !== top);
      return count > 0 ? count : Math.max(items.length, 1);
    }
    function setWall(on) {
      wall = on;
      try { root.localStorage?.setItem(VIEW_KEY, on ? "wall" : "row"); } catch { /* the choice lasts this visit */ }
      document.body.classList.toggle("wall", on);
      toggle.setAttribute("aria-pressed", String(on));
      toggle.textContent = on ? "Row view" : "Wall view";
      root.requestAnimationFrame(() => select(index, "instant"));
    }
    toggle.addEventListener("click", () => setWall(!wall));
    setWall(wall);
    row.addEventListener("click", event => {
      const node = event.target.closest(".cabinet");
      if (!node) return;
      const at = cabinets().indexOf(node);
      if (at === index) openCard(list[at]); else select(at);
    });

    handlers = {
      left: () => select(index - 1), right: () => select(index + 1),
      up: () => (wall ? select(Math.max(0, index - columns())) : stepFilter(-1)),
      down: () => (wall ? select(Math.min(list.length - 1, index + columns())) : stepFilter(1)),
      prevFilter: () => stepFilter(-1), nextFilter: () => stepFilter(1),
      toggle: () => setWall(!wall),
      sort: stepSort,
      select: () => { if (list[index]) openCard(list[index]); },
      attract: () => select(index + 1),
    };
    goTo = game => {
      if (!list.some(candidate => candidate.id === game.id)) setFilter("all");
      select(list.findIndex(candidate => candidate.id === game.id));
    };

    return {
      render(first) {
        if (first || filter === "live") { setFilter(filter); return; }
        renderSigns();
        for (const node of cabinets()) plateMeta(node);
        if (list[index]) renderInfo(info, list[index], [], { sheet: true });
      },
    };
  }

  // ---- Loading ------------------------------------------------------------------------

  async function getJson(path) {
    const response = await root.fetch(adapter.apiUrl(path), { credentials: "same-origin", cache: "no-store", headers: adapter.headers });
    const body = await response.json().catch(() => ({}));
    if (!response.ok) {
      if (response.status === 401 && body.code === "tester_access_required") root.location.replace("/client-v2/tester-access");
      throw Error(body.message || "The arcade could not be reached.");
    }
    return body;
  }
  function notice(message) {
    const node = $("#notice");
    node.hidden = !message;
    node.textContent = message || "";
  }

  if (!adapter || !Carousel) { notice("This page could not start. Reload to try again."); return; }
  const page = lab === "floor" ? startFloor() : lab === "spotlight" ? startSpotlight() : startArcade();
  let signature = "", started = false;
  async function load() {
    const first = !started;
    try {
      const [games, sessions] = await Promise.all([first ? getJson("/api/v1/games") : null, getJson("/api/v1/active-sessions")]);
      if (games) {
        state.games = games.games || [];
        state.byId = new Map(state.games.map(game => [game.id, game]));
      }
      const live = (sessions.sessions || []).concat(demo ? demoSessions(state.games) : []);
      const next = JSON.stringify(live);
      if (!first && next === signature) return;
      signature = next;
      state.sessions = live;
      notice("");
      $("#loading")?.remove();
      page.render(first);
      started = true;
    } catch (error) {
      notice(error.message || "The arcade could not be reached.");
    }
  }
  adapter.bootstrap().then(load).catch(error => notice(error.message || "This seat could not connect."));
  root.setInterval(() => { if (!document.hidden && !anyDialogOpen()) load(); }, 15000);
  root.setInterval(attractTick, 1000);
})(typeof window !== "undefined" ? window : globalThis);
