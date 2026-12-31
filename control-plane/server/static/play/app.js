/* Client V6 (/play): the arcade.
   A wall of cabinets beside a spotlight panel for the chosen game: its arcade flyer,
   facts from the catalog, characters and controls. Genre filters and sorting (A-Z by
   default, most played, newest, oldest, most players) narrow the wall; a row view is
   one switch away. Touch, pointer, keyboard and standard gamepads all work, and left
   alone the page walks the wall by itself (attract mode).
   It reuses the V2 adapter (browser-seat sign-in, API paths) and FourPlayCarousel's
   artwork loader. Nothing here starts a game: until the V6 play screen exists, Play,
   Join and Watch hand off to Client V5 (/client-v5?game=<id>). */
(function (root) {
  "use strict";
  const Carousel = root.FourPlayCarousel || (typeof require === "function" ? require("../client/carousel.js") : null);

  // ---- Pure helpers (tested in tools/test-client-v6-browse.cjs) ----------------------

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
  // Play hands off to V5. A venue seat's name rides along, so V5 keeps its seat priorities.
  function playLink(id, seat = null) {
    return `/client-v5?game=${encodeURIComponent(id)}${seat ? `&seat=${encodeURIComponent(seat)}` : ""}`;
  }

  // Focus mode: a visible focus ring, D-pad movement and TV type sizes. It starts with
  // ?mode=tv or a ?seat=<name> address (a venue seat) and otherwise with the first
  // gamepad press; any touch or click switches back. No user-agent sniffing.
  const SEAT_NAME = /^[A-Za-z0-9 ._-]{1,64}$/;
  function launchOptions(search) {
    const params = new URLSearchParams(search || "");
    const seat = (params.get("seat") ?? "").trim();
    const named = SEAT_NAME.test(seat) ? seat : null;
    return { tv: params.get("mode") === "tv" || Boolean(named), seat: named };
  }

  // The on-screen letter picker for search, since a TV has no keyboard.
  const PICKER_KEYS = [..."ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789", "space", "delete", "clear"];
  const PICKER_LABELS = { space: "Space", delete: "Delete", clear: "Clear" };
  const MAX_SEARCH = 32;
  function pickerApply(value, key) {
    const current = String(value || "");
    if (key === "clear") return "";
    if (key === "delete") return current.slice(0, -1);
    const next = key === "space" ? (current && !current.endsWith(" ") ? " " : "") : String(key).toLowerCase();
    return (current + next).slice(0, MAX_SEARCH);
  }

  // Spatial navigation: from one box, the nearest box in a direction. Any box that shares
  // the row (or column) wins over every box off to the side. Returns an index, or -1.
  function nearest(from, boxes, direction) {
    const across = direction === "left" || direction === "right";
    const sign = direction === "right" || direction === "down" ? 1 : -1;
    const middle = box => [(box.left + box.right) / 2, (box.top + box.bottom) / 2];
    const [fx, fy] = middle(from);
    let best = -1, bestScore = Infinity;
    boxes.forEach((box, at) => {
      const [x, y] = middle(box);
      if ((across ? x - fx : y - fy) * sign <= 1) return;
      const gap = across ? Math.max(0, sign > 0 ? box.left - from.right : from.left - box.right)
        : Math.max(0, sign > 0 ? box.top - from.bottom : from.top - box.bottom);
      const off = across ? Math.max(0, box.top - from.bottom, from.top - box.bottom)
        : Math.max(0, box.left - from.right, from.left - box.right);
      const score = (off > 0 ? 1e6 : 0) + gap + off * 3 + Math.abs(across ? y - fy : x - fx) / 100;
      if (score < bestScore) { bestScore = score; best = at; }
    });
    return best;
  }

  // Artwork requests are paced to stay inside the public edge's request limit (nginx
  // limit_req: 10 a second per client, burst 120, for every request), leaving room for
  // the page itself and a second device behind the same address.
  const ART_PACE = { burst: 30, perSecond: 6 };
  // A token bucket: wait(now) takes a token and says how long to wait for it, in ms.
  function createPacer({ burst, perSecond }, start = 0) {
    let tokens = burst, at = start;
    return {
      wait(now) {
        tokens = Math.min(burst, tokens + ((now - at) / 1000) * perSecond);
        at = now;
        tokens -= 1;
        return tokens >= 0 ? 0 : Math.ceil((-tokens / perSecond) * 1000);
      },
    };
  }
  // After a 429: the server's Retry-After (in seconds, at most a minute), or 2 s
  // doubling with each refusal in a row, up to 30 s.
  function retryDelay(strikes, retryAfter) {
    const seconds = Number(retryAfter);
    if (retryAfter !== null && retryAfter !== undefined && String(retryAfter).trim() !== "" && Number.isFinite(seconds) && seconds >= 0) {
      return Math.min(seconds, 60) * 1000;
    }
    return Math.min(2000 * 2 ** Math.max(0, strikes - 1), 30000);
  }

  // Standard-mapping gamepad buttons, by what they do here.
  const PAD = { select: 0, back: 1, toggle: 2, search: 3, prevFilter: 4, nextFilter: 5, sort: 8, start: 9, up: 12, down: 13, left: 14, right: 15 };

  // On a touch screen the on-screen controls show at most six buttons (client/input.js).
  function touchText(game) {
    const value = profile(game).buttons_per_player;
    if (!Number.isInteger(value) || value < 0) return null;
    return value <= MAX_PANEL_BUTTONS ? "On-screen controls work" : "Needs a controller";
  }
  // Each seat of a live session, in player order: "P1 playing", "P2 open".
  function seatList(session) {
    return [...(session?.player_slots || [])]
      .filter(slot => Number.isInteger(slot?.player_number))
      .sort((a, b) => a.player_number - b.player_number)
      .map(slot => `P${slot.player_number} ${slot.state === "open" ? "open" : "playing"}`);
  }

  const api = { AISLES, SORTS, IDLE_MS, ATTRACT_STEP_MS, MAX_PANEL_BUTTONS, aisleOf, aisles, shortTitle, playerCount, buttonCount,
    liveSessions, openSeats, takenSeats, joinable, liveText, facts, arcadeFilters, sortGames, undatedFrom, sortId, recentPlays,
    filterGames, playLink, mayBePlaceholder, isPlaceholderSvg, withoutArt, screenText, controlsText, playsText, specRows,
    characters, flyerPath, touchText, seatList, launchOptions, PICKER_KEYS, pickerApply, MAX_SEARCH, nearest, PAD,
    ART_PACE, createPacer, retryDelay };
  if (typeof module !== "undefined" && module.exports) module.exports = api;

  // ---- The page ----------------------------------------------------------------------

  if (root.document?.body?.dataset.clientGeneration !== "6") return;
  const document = root.document, adapter = root.FourPlayV2;
  const reducedMotion = root.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
  const coarse = Boolean(root.matchMedia?.("(pointer: coarse)").matches);
  const state = { games: [], sessions: [], byId: new Map(), lastInput: Date.now(), lastStep: 0 };
  const $ = selector => document.querySelector(selector);
  const launch = launchOptions(root.location?.search);
  const playHref = id => playLink(id, launch.seat);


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

  // Artwork fetches go through one gate: paced (ART_PACE), and paused after a 429 until
  // the edge lets us back in. While paused, requests are answered here with a 429
  // instead of going out, so the loader's original-image fallback costs nothing.
  const pacer = createPacer(ART_PACE, Date.now());
  let pausedUntil = 0, strikes = 0;
  const sleep = ms => new Promise(resolve => root.setTimeout(resolve, ms));
  async function artFetch(path, options) {
    if (Date.now() < pausedUntil) return new Response(null, { status: 429 });
    const wait = pacer.wait(Date.now());
    if (wait) await sleep(wait);
    if (Date.now() < pausedUntil) return new Response(null, { status: 429 });
    const response = await adapter.artworkEnvironment.fetch(path, options);
    if (response.status === 429) {
      strikes += 1;
      pausedUntil = Math.max(pausedUntil, Date.now() + retryDelay(strikes, response.headers.get("Retry-After")));
    } else if (response.ok) strikes = 0;
    return response;
  }
  const rateLimited = Symbol("rate limited");

  // Artwork: one load per game and role, four at a time. Urgent loads (the panel) go
  // first, then the most recently asked for, which is what is on screen now.
  const artwork = new Map(), urgentQueue = [], queue = [];
  let loading = 0, pumpTimer = 0;
  // Each SVG path is read once to see whether it is a seeded placeholder. A refused
  // read is forgotten, so it is tried again.
  const placeholderChecks = new Map();
  function isPlaceholder(path) {
    if (!mayBePlaceholder(path)) return Promise.resolve(false);
    if (!placeholderChecks.has(path)) {
      placeholderChecks.set(path, artFetch(Carousel.assetUrl(path), { headers: adapter.headers })
        .then(response => {
          if (response.status === 429) throw rateLimited;
          return response.ok ? response.text() : "";
        })
        .then(isPlaceholderSvg)
        .catch(error => {
          if (error !== rateLimited) return false;
          placeholderChecks.delete(path);
          throw error;
        }));
    }
    return placeholderChecks.get(path);
  }
  const cleaned = new Map();
  function cleanGame(game) {
    if (!cleaned.has(game.id)) {
      const paths = ART_FIELDS.map(field => game.metadata?.[field]).filter(mayBePlaceholder);
      const check = Promise.all(paths.map(path => isPlaceholder(path).then(fake => (fake ? path : null))))
        .then(fakes => withoutArt(game, fakes.filter(Boolean)));
      cleaned.set(game.id, check.catch(error => { cleaned.delete(game.id); throw error; }));
    }
    return cleaned.get(game.id);
  }
  function pump() {
    if (Date.now() < pausedUntil) {
      // Wait out the pause, then carry on.
      if (!pumpTimer) pumpTimer = root.setTimeout(() => { pumpTimer = 0; pump(); }, pausedUntil - Date.now() + 50);
      return;
    }
    while (loading < 4 && (urgentQueue.length || queue.length)) {
      const job = urgentQueue.length ? urgentQueue.shift() : queue.pop();
      loading += 1;
      let url = null, limited = false;
      const env = { ...adapter.artworkEnvironment, fetch: (path, options) => artFetch(path, options).then(response => {
        if (response.status === 429) limited = true;
        return response;
      }) };
      cleanGame(job.game)
        .then(game => (job.role === "flyer"
          ? new Carousel.ArtworkLoader(env).load(
            { ...game, metadata: { artwork_path: flyerPath(game) } }, adapter.headers, value => { url = value; }, "photo")
          : new Carousel.ArtworkLoader(env).load(game, adapter.headers, value => { url = value; }, job.role)))
        .catch(error => { if (error === rateLimited) limited = true; })
        .finally(() => {
          loading -= 1;
          // Refused, not missing: back in the queue for after the pause.
          if (!url && limited) (job.urgent ? urgentQueue : queue).push(job);
          else job.resolve(url);
          pump();
        });
    }
  }
  function art(game, role, urgent = false) {
    const key = `${game.id}\n${role}`;
    if (!artwork.has(key)) {
      artwork.set(key, new Promise(resolve => {
        const job = { game, role, urgent, resolve };
        (urgent ? urgentQueue : queue).push(job);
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
        live.length ? el("p", { className: `live-line${canJoin ? " joinable" : ""}`, textContent: `● ${liveText(live)}` }) : null,
        ...live.map(session => el("p", { className: "card-seats" }, seatList(session).map(seat =>
          el("span", { className: seat.endsWith("open") ? "seat open" : "seat", textContent: seat })))),
        el("dl", { className: "specs card-specs" }, rowsFor(game).flatMap(([label, value]) => [el("dt", { textContent: label }), el("dd", { textContent: value })])),
        characters(game).length ? el("p", { className: "muted card-cast", textContent: `Play as ${characters(game).map(({ player, name }) => `${name} (P${player})`).join(", ")}` }) : null,
        el("div", { className: "instructions" }, [
          el("h3", { textContent: "How to play" }),
          el("p", { textContent: how }),
          metadata.description?.trim() ? el("p", { className: "muted", textContent: metadata.description.trim() }) : null,
        ]),
        el("div", { className: "actions" }, [
          el("a", { className: "coin", href: playHref(game.id), textContent: canJoin ? "Join game" : "Play" }),
          live.length ? el("a", { className: "ghost", href: playHref(game.id), textContent: "Watch" }) : null,
          flyerPath(game) && flyer ? el("button", { className: "ghost", type: "button", textContent: "View flyer", onclick: () => openFlyer(game) }) : null,
          el("button", { className: "ghost", type: "button", textContent: "Back", onclick: () => card.close() }),
        ]),
        el("p", { className: "muted small", textContent: "Play opens the game in the arcade player." }),
      ]),
    ].filter(Boolean));
    fill(photo, game, "photo", { urgent: true });
    fill(logo, game, "logo", { urgent: true, missing: () => logo.remove() });
    logo.addEventListener("load", () => heading.classList.add("visually-hidden"));
    if (!card.open) card.showModal();
    card.querySelector(".coin").focus({ preventScroll: true });
  }
  card.addEventListener("click", event => { if (event.target === card) card.close(); });

  // ---- Search -------------------------------------------------------------------------

  const search = $("#search"), searchInput = $("#search-input"), results = $("#search-results");
  const picker = $("#picker");
  picker?.replaceChildren(...PICKER_KEYS.map(key => el("button", {
    type: "button", className: `key${PICKER_LABELS[key] ? " wide" : ""}`, textContent: PICKER_LABELS[key] || key,
    onclick: () => { searchInput.value = pickerApply(searchInput.value, key); renderResults(); },
  })));
  function openSearch() {
    searchInput.value = "";
    renderResults();
    search.showModal();
    // In focus mode the picker takes focus, so a TV does not raise its own keyboard.
    if (focusMode && picker) picker.querySelector(".key").focus(); else searchInput.focus();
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
  // when shown big: in the viewer, or in the panel on a wide screen. A refused fetch is
  // forgotten, so the next look tries again.
  const originals = new Map();
  function originalArt(path) {
    if (!originals.has(path)) {
      originals.set(path, artFetch(Carousel.assetUrl(path), { headers: adapter.headers })
        .then(response => {
          if (response.status === 429) originals.delete(path);
          return response.ok ? response.blob() : null;
        })
        .then(blob => (blob?.type.startsWith("image/") ? root.URL.createObjectURL(blob) : null))
        .catch(() => { originals.delete(path); return null; }));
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
  // The dialog on top: the flyer opens over the card.
  function topDialog() { return flyer?.open ? flyer : search.open ? search : card.open ? card : null; }
  function noteInput() {
    state.lastInput = Date.now();
    document.body.classList.remove("attract");
  }
  for (const type of ["pointerdown", "keydown", "wheel", "touchstart"]) root.addEventListener(type, noteInput, { passive: true });

  let focusMode = false;
  const attractNote = $(".attract-note");
  function setFocusMode(on) {
    if (on === focusMode) return;
    focusMode = on;
    document.documentElement.classList.toggle("focus-mode", on);
    if (attractNote) attractNote.textContent = on ? "Press any button" : "Attract mode · touch to browse";
    // Cabinet sizes depend on the type size, so the chosen one is brought back into view.
    root.requestAnimationFrame(() => handlers.refocus?.());
  }
  setFocusMode(launch.tv);
  root.addEventListener("pointerdown", () => setFocusMode(false), { passive: true });
  root.addEventListener("wheel", () => setFocusMode(false), { passive: true });

  // Moves focus inside a dialog to the nearest control in a direction. With nothing
  // there, a tall dialog scrolls instead, so long notes can still be read.
  function moveIn(dialog, direction) {
    const controls = [...dialog.querySelectorAll('a[href], button:not([disabled]), input, select, [tabindex="0"]')]
      .filter(node => node.getClientRects().length > 0);
    const active = dialog.contains(document.activeElement) && controls.includes(document.activeElement) ? document.activeElement : null;
    if (!active) { controls[0]?.focus(); return; }
    const at = nearest(active.getBoundingClientRect(), controls.map(node => node.getBoundingClientRect()), direction);
    if (at >= 0) controls[at].focus();
    else if (direction === "up" || direction === "down") dialog.scrollBy({ top: (direction === "down" ? 1 : -1) * dialog.clientHeight * 0.4 });
  }
  // A on a dialog presses the focused control, or the card's main button.
  function pressIn(dialog) {
    const active = document.activeElement;
    if (dialog.contains(active) && active !== dialog && active.matches("a[href], button")) active.click();
    else if (dialog === card) card.querySelector(".coin")?.click();
  }

  let handlers = {};
  const ARROWS = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down" };
  root.addEventListener("keydown", event => {
    if (search.open) {
      const inInput = event.target === searchInput;
      // Typing on a picker key still types: the text goes to the search box. Space and
      // Enter are left alone, so they press the focused key or result.
      const typed = event.key.length === 1 && event.key !== " ";
      if (!inInput && !event.ctrlKey && !event.metaKey && !event.altKey && (typed || event.key === "Backspace")) {
        event.preventDefault();
        searchInput.value = pickerApply(searchInput.value, event.key === "Backspace" ? "delete" : event.key);
        renderResults();
        return;
      }
      const direction = ARROWS[event.key];
      if (direction && (!inInput || direction === "down" || direction === "up")) { event.preventDefault(); moveIn(search, direction); }
      return;
    }
    if (card.open && !flyer?.open && ARROWS[event.key]) { event.preventDefault(); moveIn(card, ARROWS[event.key]); return; }
    const name = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down", Enter: "select", " ": "select",
      "[": "prevFilter", "]": "nextFilter", w: "toggle", W: "toggle", s: "sort", S: "sort" }[event.key];
    if (event.key === "/" && !anyDialogOpen()) { event.preventDefault(); openSearch(); return; }
    if (!name || card.open || event.target.closest?.("input, select, textarea")) return;
    if (name === "select" && event.target.closest?.("a, button:not(.cabinet):not(.thumb)")) return;
    event.preventDefault();
    handlers[name]?.();
  });
  // One gamepad action. Dialogs come first: the D-pad moves between their controls,
  // A presses, B closes. Start plays the chosen game from anywhere but search.
  function padAction(name) {
    const dialog = topDialog();
    if (name === "back") { dialog?.close(); return; }
    if (dialog === flyer) { if (name === "select" || name === "start") flyer.close(); return; }
    if (dialog) {
      if (["up", "down", "left", "right"].includes(name)) moveIn(dialog, name);
      else if (name === "select") pressIn(dialog);
      else if (name === "start" && dialog === card) card.querySelector(".coin")?.click();
      return;
    }
    if (name === "search") openSearch();
    else if (name === "start") { if (state.current) root.location.assign(playHref(state.current.id)); }
    else handlers[name]?.();
  }
  // Standard-mapping gamepads: d-pad or left stick moves, A selects, B backs out.
  const padState = new Map();
  function pollPads() {
    for (const pad of root.navigator.getGamepads?.() || []) {
      if (!pad) continue;
      const button = name => Boolean(pad.buttons[PAD[name]]?.pressed);
      const pressed = Object.fromEntries(Object.keys(PAD).map(name => [name, button(name)]));
      pressed.up ||= pad.axes[1] < -0.6; pressed.down ||= pad.axes[1] > 0.6;
      pressed.left ||= pad.axes[0] < -0.6; pressed.right ||= pad.axes[0] > 0.6;
      // Any button at all wakes the page and switches to focus mode.
      if (pad.buttons.some(item => item.pressed) || Object.values(pressed).some(Boolean)) { noteInput(); setFocusMode(true); }
      for (const [name, down] of Object.entries(pressed)) {
        const key = `${pad.index}:${name}`, last = padState.get(key);
        const now = performance.now();
        // The first press acts at once; holding repeats after a pause, then faster.
        if (down && (!last || now - last.time > (last.repeat ? 140 : 380))) {
          padState.set(key, { time: now, repeat: Boolean(last) });
          padAction(name);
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

  // ---- A cabinet: marquee, screen, control panel and name plate --------------------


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

  // ---- The panel: logo, flyer, facts and Play -----------------------------------------

  // The arcade's panel: a flyer beside a spec list, the characters and the control notes.
  // The fact sheet, plus whether the on-screen controls are enough on a touch screen.
  function rowsFor(game) {
    const rows = specRows(game);
    const touch = coarse ? touchText(game) : null;
    return touch ? [...rows, ["Touch", touch]] : rows;
  }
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
    const rows = rowsFor(game);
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
        el("a", { className: "coin", href: playHref(game.id), textContent: canJoin ? "Join game" : "Play" }),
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

  // ---- The arcade: genre filters, sorting, the wall and the row ------------------------

  function startArcade() {
    const signs = $("#signs"), row = $("#row"), info = $("#info"), toggle = $("#wall-toggle"), sorter = $("#sort");
    const SORT_KEY = "4play.play.sort", VIEW_KEY = "4play.play.view";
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
      if (!list.length) {
        info.replaceChildren();
        $("#hint").textContent = state.games.length ? "No games here." : "No games in the arcade yet.";
        return;
      }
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
      refocus: () => { if (list.length) select(index, "instant"); },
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
      // The public edge refuses bursts with 429; the page tries again every 15 seconds.
      if (response.status === 429) throw Error("The arcade is busy. Trying again shortly…");
      throw Error(body.message || "The arcade could not be reached.");
    }
    return body;
  }
  function notice(message) {
    const node = $("#notice");
    node.hidden = !message;
    node.replaceChildren();
    if (message) node.append(el("span", { textContent: message }), el("button", { type: "button", className: "ghost small", textContent: "Try again", onclick: () => root.location.reload() }));
  }

  if (!adapter || !Carousel) { notice("This page could not start. Reload to try again."); return; }
  const page = startArcade();
  let signature = "", started = false;
  async function load() {
    const first = !started;
    try {
      const [games, sessions] = await Promise.all([first ? getJson("/api/v1/games") : null, getJson("/api/v1/active-sessions")]);
      if (games) {
        state.games = games.games || [];
        state.byId = new Map(state.games.map(game => [game.id, game]));
      }
      const live = sessions.sessions || [];
      const next = JSON.stringify(live);
      if (!first && next === signature) return;
      signature = next;
      state.sessions = live;
      notice("");
      $("#loading")?.remove();
      page.render(first);
      started = true;
    } catch (error) {
      failed(error.message || "The arcade could not be reached.");
    }
  }
  // The notice says what went wrong; "Opening the arcade…" would say it is still trying.
  function failed(message) {
    notice(message);
    $("#loading")?.remove();
  }
  adapter.bootstrap().then(load).catch(error => failed(error.message || "This seat could not connect."));
  root.setInterval(() => { if (!document.hidden && !anyDialogOpen()) load(); }, 15000);
  root.setInterval(attractTick, 1000);
})(typeof window !== "undefined" ? window : globalThis);
