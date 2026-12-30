/* Client V6 (/play), browse. A standalone page: no layering over earlier clients.
   It reuses the V2 adapter (browser-seat sign-in, API paths) and FourPlayCarousel's
   titles and artwork loader. Until the V6 play screen exists, Start, Join and
   Watch open the game's details in Client V5 (/client-v5?game=<id>). */
(function (root) {
  "use strict";
  const Carousel = root.FourPlayCarousel || (typeof require === "function" ? require("../client/carousel.js") : null);

  // The touch layout shows at most six action buttons (client/input.js).
  const MAX_TOUCH_BUTTONS = 6;
  // A genre needs this many games for its own row; every game is in All games.
  const MIN_GENRE_ROW = 2;
  const ROW_LIMIT = 20;

  const title = game => Carousel.displayTitle(game);
  const profile = game => game?.availability?.[0]?.profile || {};

  function playerCount(game) {
    const value = game?.metadata?.player_count || profile(game).max_players;
    return Number.isInteger(value) && value > 0 ? value : null;
  }
  function playerText(count) {
    return count ? `${count} ${count === 1 ? "player" : "players"}` : null;
  }
  function touchReady(game) {
    const buttons = profile(game).buttons_per_player;
    return Number.isInteger(buttons) && buttons >= 0 && buttons <= MAX_TOUCH_BUTTONS;
  }
  function liveSessions(sessions, gameId) {
    return (sessions || []).filter(session => session?.state === "active" && (gameId === undefined || session.game_id === gameId));
  }
  function openSeats(session) {
    return (session?.player_slots || []).filter(slot => slot?.state === "open").length;
  }
  function slots(session) {
    return [...(session?.player_slots || [])]
      .filter(slot => Number.isInteger(slot?.player_number))
      .sort((a, b) => a.player_number - b.player_number)
      .map(slot => ({ number: slot.player_number, open: slot.state === "open" }));
  }
  function genres(games) {
    return [...new Set(games.map(game => game.metadata?.genre?.trim()).filter(Boolean))]
      .sort((a, b) => a.localeCompare(b));
  }
  function matches(game, query) {
    const needle = (query || "").trim().toLowerCase();
    if (!needle) return true;
    return [game.display_name, game.metadata?.sort_title, game.id, game.metadata?.genre,
      game.metadata?.manufacturer, game.metadata?.release_year]
      .filter(value => value !== undefined && value !== null && value !== "")
      .join(" ").toLowerCase().includes(needle);
  }
  const byTitle = (a, b) => title(a).localeCompare(title(b), undefined, { numeric: true, sensitivity: "base" });
  function sortGames(games, order) {
    const list = [...games];
    if (order === "az") return list.sort(byTitle);
    if (order === "year") {
      const year = game => Number.isInteger(game.metadata?.release_year) ? game.metadata.release_year : Infinity;
      return list.sort((a, b) => year(a) - year(b) || byTitle(a, b));
    }
    return list;
  }
  function filterGames(games, query, genre) {
    return games.filter(game => matches(game, query) && (!genre || game.metadata?.genre?.trim() === genre));
  }
  // Games with a live session first; each sort is stable.
  function liveFirst(games, sessions) {
    const live = new Set(liveSessions(sessions).map(session => session.game_id));
    return [...games].sort((a, b) => Number(live.has(b.id)) - Number(live.has(a.id)));
  }

  // The home rows above All games. A row with nothing to show is left out.
  function homeRows(games, sessions) {
    const rows = [];
    const live = liveSessions(sessions);
    if (live.length) rows.push({ id: "live", title: "Playing now", sessions: live });
    const friends = games.filter(game => (playerCount(game) || 0) >= 2)
      .sort((a, b) => playerCount(b) - playerCount(a));
    if (friends.length) rows.push({ id: "friends", title: "Best with friends", games: liveFirst(friends, sessions).slice(0, ROW_LIMIT) });
    const byGenre = new Map();
    for (const game of games) {
      const genre = game.metadata?.genre?.trim();
      if (!genre) continue;
      if (!byGenre.has(genre)) byGenre.set(genre, []);
      byGenre.get(genre).push(game);
    }
    [...byGenre].filter(([, list]) => list.length >= MIN_GENRE_ROW)
      .sort((a, b) => b[1].length - a[1].length || a[0].localeCompare(b[0]))
      .forEach(([genre, list]) => rows.push({ id: `genre:${genre}`, title: genre, games: liveFirst(list, sessions).slice(0, ROW_LIMIT) }));
    return rows;
  }
  function facts(game) {
    const metadata = game?.metadata || {};
    return [metadata.release_year, metadata.manufacturer, playerText(playerCount(game)), metadata.genre?.trim()]
      .filter(Boolean).join(" · ");
  }
  function playLink(gameId) {
    return `/client-v5?game=${encodeURIComponent(gameId)}`;
  }
  function cardLabel(game, sessions) {
    const live = liveSessions(sessions, game.id);
    const open = live.reduce((total, session) => total + openSeats(session), 0);
    return [title(game), playerText(playerCount(game)),
      live.length ? (open ? `live, ${open} open ${open === 1 ? "seat" : "seats"}` : "live") : null]
      .filter(Boolean).join(", ");
  }

  const api = { MAX_TOUCH_BUTTONS, MIN_GENRE_ROW, ROW_LIMIT, playerCount, playerText, touchReady, liveSessions,
    openSeats, slots, genres, matches, sortGames, filterGames, liveFirst, homeRows, facts, playLink, cardLabel };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  if (root.document?.body?.dataset.clientGeneration !== "6") return;

  // ---- The page ----
  const document = root.document, adapter = root.FourPlayV2;
  const $ = selector => document.querySelector(selector);
  const rowsElement = $("#rows"), grid = $("#grid"), empty = $("#empty"), loading = $("#loading");
  const search = $("#search"), genreSelect = $("#genre"), orderSelect = $("#order");
  const notice = $("#notice"), details = $("#details"), detailsBody = $("#details-body");
  const coarse = Boolean(root.matchMedia?.("(pointer: coarse)").matches);
  const state = { games: [], sessions: [], byId: new Map(), signature: "", genreKey: "" };
  let opener = null;

  function el(tag, properties = {}, children = []) {
    const node = document.createElement(tag);
    for (const [name, value] of Object.entries(properties)) {
      if (name === "dataset") Object.assign(node.dataset, value);
      else if (name.startsWith("aria-")) node.setAttribute(name, value);
      else node[name] = value;
    }
    node.append(...children.filter(child => child !== null && child !== undefined && child !== false));
    return node;
  }

  // Artwork is fetched once per game and role, four at a time, when it scrolls into view.
  const artwork = new Map(), queue = [];
  let loadingArt = 0;
  function pump() {
    while (loadingArt < 4 && queue.length) {
      const { game, role, resolve } = queue.shift();
      loadingArt += 1;
      let url = null;
      new Carousel.ArtworkLoader(adapter.artworkEnvironment).load(game, adapter.headers, value => { url = value; }, role)
        .catch(() => {})
        .finally(() => { loadingArt -= 1; resolve(url); pump(); });
    }
  }
  function art(game, role) {
    const key = `${game.id}\n${role}`;
    if (!artwork.has(key)) artwork.set(key, new Promise(resolve => { queue.push({ game, role, resolve }); pump(); }));
    return artwork.get(key);
  }
  const observer = root.IntersectionObserver
    ? new root.IntersectionObserver(entries => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        observer.unobserve(entry.target);
        for (const show of entry.target._show || []) show();
        entry.target._show = null;
      }
    }, { rootMargin: "300px" })
    : null;
  // Shows the game's artwork in `image` once loaded; `ready` runs after it decodes.
  // With `near`, loading waits until that element nears the viewport. The image
  // itself cannot be watched: it stays hidden, so it never intersects.
  function lazyImage(image, game, role, ready, near) {
    const show = () => art(game, role).then(url => {
      if (!url || !image.isConnected) return;
      image.onload = () => { image.hidden = false; ready?.(); };
      image.onerror = () => { image.hidden = true; };
      image.src = url;
    });
    if (!near || !observer) { show(); return; }
    if (!near._show) { near._show = []; observer.observe(near); }
    near._show.push(show);
  }

  function chips(game) {
    const live = liveSessions(state.sessions, game.id);
    const open = live.reduce((total, session) => total + openSeats(session), 0);
    const count = playerCount(game);
    return el("span", { className: "chips", "aria-hidden": "true" }, [
      live.length ? el("span", { className: "chip live", textContent: open ? `LIVE · ${open} open` : "LIVE" }) : null,
      count ? el("span", { className: "chip", textContent: `${count}P` }) : null,
      coarse && touchReady(game) ? el("span", { className: "chip touch", textContent: "Touch OK" }) : null,
    ]);
  }

  function gameCard(game) {
    const card = el("button", { type: "button", className: "card", "aria-label": cardLabel(game, state.sessions) });
    card.dataset.gameId = game.id;
    card.setAttribute("role", "listitem");
    const picture = el("img", { className: "card-art", alt: "", hidden: true });
    const logo = el("img", { className: "card-logo", alt: "", hidden: true });
    card.append(picture, el("span", { className: "card-shade" }), logo,
      el("span", { className: "card-title", textContent: title(game) }), chips(game));
    if (liveSessions(state.sessions, game.id).length) card.classList.add("is-live");
    lazyImage(picture, game, "cover", null, card);
    lazyImage(logo, game, "logo", () => card.classList.add("has-logo"), card);
    card.addEventListener("click", () => openDetails(game, card));
    return card;
  }

  function slotList(session) {
    return el("ul", { className: "slots" }, slots(session).map(slot =>
      el("li", { className: slot.open ? "open" : "taken", textContent: `P${slot.number} ${slot.open ? "open" : "playing"}` })));
  }
  function actionLink(text, gameId, primary) {
    return el("a", { className: primary ? "button primary" : "button", href: playLink(gameId), textContent: text });
  }

  function sessionCard(session) {
    const game = state.byId.get(session.game_id) || { id: session.game_id, display_name: session.game_id, metadata: {} };
    const open = openSeats(session);
    const picture = el("img", { className: "card-art", alt: "", hidden: true });
    const card = el("article", { className: "session-card", "aria-label": `${title(game)}, ${open ? `${open} open ${open === 1 ? "seat" : "seats"}` : "no open seats"}` }, [
      el("div", { className: "session-art" }, [picture, el("span", { className: "chip live", textContent: "LIVE" })]),
      el("div", { className: "session-copy" }, [
        el("h3", { textContent: title(game) }),
        slotList(session),
        el("div", { className: "actions" }, [open ? actionLink("Join", game.id, true) : null, actionLink("Watch", game.id, !open)]),
      ]),
    ]);
    card.setAttribute("role", "listitem");
    lazyImage(picture, game, "cover", null, card);
    return card;
  }

  function rowSection(row, scroll) {
    const heading = el("h2", { id: `row-${row.id}`, textContent: row.title });
    const track = el("div", { className: row.sessions ? "track sessions" : "track", "aria-labelledby": heading.id },
      row.sessions ? row.sessions.map(sessionCard) : row.games.map(gameCard));
    track.setAttribute("role", "list");
    const step = direction => () => track.scrollBy({ left: direction * track.clientWidth * .9, behavior: "smooth" });
    const head = el("div", { className: "section-head" }, [heading,
      el("div", { className: "row-buttons" }, [
        el("button", { type: "button", textContent: "‹", "aria-label": `Scroll ${row.title} back`, onclick: step(-1) }),
        el("button", { type: "button", textContent: "›", "aria-label": `Scroll ${row.title} forward`, onclick: step(1) }),
      ])]);
    const section = el("section", { className: "row", "aria-labelledby": heading.id }, [head, track]);
    section.dataset.rowId = row.id;
    if (scroll) root.requestAnimationFrame(() => { track.scrollLeft = scroll; });
    return section;
  }

  function updateGenres() {
    const values = genres(state.games), key = JSON.stringify(values);
    if (key === state.genreKey) return;
    state.genreKey = key;
    const selected = values.includes(genreSelect.value) ? genreSelect.value : "";
    genreSelect.replaceChildren(el("option", { value: "", textContent: "All genres" }),
      ...values.map(value => el("option", { value, textContent: value })));
    genreSelect.value = selected;
  }

  function render() {
    const query = search.value, genre = genreSelect.value;
    const searching = query.trim() !== "";
    // Keep each row's scroll position across refreshes.
    const scroll = new Map([...rowsElement.querySelectorAll(".row")].map(row => [row.dataset.rowId, row.querySelector(".track").scrollLeft]));
    rowsElement.replaceChildren(...(searching ? [] : homeRows(state.games, state.sessions).map(row => rowSection(row, scroll.get(row.id)))));
    rowsElement.hidden = searching;
    const shown = sortGames(filterGames(state.games, query, genre), orderSelect.value);
    $("#all-title").textContent = searching ? `${shown.length} ${shown.length === 1 ? "result" : "results"}` : "All games";
    grid.replaceChildren(...shown.map(gameCard));
    empty.hidden = shown.length > 0 || !state.games.length;
    loading.hidden = true;
    $("#home").setAttribute("aria-busy", "false");
  }

  function openDetails(game, from) {
    opener = from;
    const live = liveSessions(state.sessions, game.id);
    const joinable = live.find(session => openSeats(session) > 0);
    const metadata = game.metadata || {};
    const picture = el("img", { className: "details-art", alt: "", hidden: true });
    const logo = el("img", { className: "details-logo", alt: "", hidden: true });
    const heading = el("h2", { id: "details-title", textContent: title(game) });
    const line = facts(game);
    detailsBody.replaceChildren(...[
      el("div", { className: "details-media" }, [picture]),
      logo, heading,
      line ? el("p", { className: "facts", textContent: line }) : null,
      metadata.description?.trim() ? el("p", { className: "description", textContent: metadata.description.trim() }) : null,
      metadata.control_notes?.trim() ? el("p", { className: "controls-note" }, [el("strong", { textContent: "Controls: " }), metadata.control_notes.trim()]) : null,
      !metadata.description?.trim() && !metadata.control_notes?.trim() ? el("p", { className: "muted", textContent: "No description or controls yet." }) : null,
      live.length ? el("section", { className: "details-sessions", "aria-label": "Playing now" }, [
        el("h3", { textContent: "Playing now" }),
        ...live.map(session => el("div", { className: "details-session" }, [slotList(session)])),
      ]) : null,
      el("div", { className: "actions" }, [
        actionLink(joinable ? "Join" : "Start", game.id, true),
        live.length ? actionLink("Watch", game.id, false) : null,
      ]),
      el("p", { className: "muted handoff", textContent: "Opens the game in the arcade player." }),
    ].filter(Boolean));
    lazyImage(picture, game, "photo");
    lazyImage(logo, game, "logo", () => { logo.alt = title(game); heading.classList.add("visually-hidden"); });
    if (!details.open) details.showModal();
    $("#details-close").focus({ preventScroll: true });
  }
  details.addEventListener("close", () => { if (opener?.isConnected) opener.focus({ preventScroll: true }); });
  $("#details-close").addEventListener("click", () => details.close());
  details.addEventListener("click", event => { if (event.target === details) details.close(); });

  function showNotice(message) {
    notice.replaceChildren();
    notice.hidden = !message;
    if (message) notice.append(el("span", { textContent: message }), el("button", { type: "button", textContent: "Try again", onclick: () => root.location.reload() }));
  }

  async function getJson(path) {
    const response = await root.fetch(adapter.apiUrl(path), { credentials: "same-origin", cache: "no-store", headers: adapter.headers });
    const body = await response.json().catch(() => ({}));
    if (!response.ok) {
      if (response.status === 401 && body.code === "tester_access_required") root.location.replace("/client-v2/tester-access");
      throw Error(body.message || "The arcade could not be reached.");
    }
    return body;
  }
  async function load() {
    try {
      const [games, sessions] = await Promise.all([getJson("/api/v1/games"), getJson("/api/v1/active-sessions")]);
      showNotice("");
      const signature = JSON.stringify([games, sessions]);
      if (signature === state.signature) return;
      state.signature = signature;
      state.games = games.games || [];
      state.sessions = sessions.sessions || [];
      state.byId = new Map(state.games.map(game => [game.id, game]));
      updateGenres();
      render();
    } catch (error) {
      showNotice(error.message || "The arcade could not be reached.");
    }
  }

  let typing = null;
  search.addEventListener("input", () => { root.clearTimeout(typing); typing = root.setTimeout(render, 120); });
  search.addEventListener("keydown", event => { if (event.key === "Escape" && search.value) { search.value = ""; render(); } });
  genreSelect.addEventListener("change", render);
  orderSelect.addEventListener("change", render);
  $("#clear").addEventListener("click", () => { search.value = ""; genreSelect.value = ""; render(); search.focus(); });

  if (!adapter) { showNotice("This page could not start. Reload to try again."); return; }
  adapter.bootstrap().then(() => {
    load();
    root.setInterval(() => { if (!document.hidden && !details.open) load(); }, 15000);
  }).catch(error => {
    loading.hidden = true;
    showNotice(error.message || "This arcade is not ready yet.");
  });
})(typeof window === "undefined" ? globalThis : window);
