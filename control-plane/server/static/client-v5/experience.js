/* V5: a distinct presentation and idle attract mode over the proven V2-V4 stack. */
(() => {
  const body = document.body;
  if (body.dataset.clientGeneration !== "5") return;
  const controls = document.querySelector("#touch-controls");
  if (controls) controls.dataset.touchLayout = "floating";

  const logoLoaders = new Map();
  const logoQueue = [];
  let activeLogoLoads = 0;
  const games = new Map();
  function pumpLogoQueue() {
    while (activeLogoLoads < 2 && logoQueue.length) {
      const task = logoQueue.shift();
      if (!task.card.isConnected || logoLoaders.get(task.card) !== task.loader) continue;
      activeLogoLoads += 1;
      task.loader.load(task.game, window.FourPlayV2.headers, url => {
        if (!url || logoLoaders.get(task.card) !== task.loader) return;
        task.logo.onload = () => {
          task.logo.hidden = false;
          task.card.classList.add("has-game-logo");
        };
        task.logo.onerror = () => {
          task.logo.hidden = true;
          task.card.classList.remove("has-game-logo");
        };
        task.logo.src = url;
      }, "logo").finally(() => {
        activeLogoLoads -= 1;
        pumpLogoQueue();
      });
    }
  }
  function addGameLogos(selection, cards) {
    const connected = new Set(cards);
    for (const [card, loader] of logoLoaders) {
      if (!connected.has(card)) {
        loader.clear();
        logoLoaders.delete(card);
        card.querySelector(".v5-game-logo")?.remove();
        card.classList.remove("has-game-logo");
      }
    }
    cards.forEach((card, index) => {
      const game = selection.games[index];
      if (game) games.set(game.id, game);
      if (!game?.metadata?.logo_path || logoLoaders.has(card)) return;
      const logo = document.createElement("img");
      logo.className = "v5-game-logo"; logo.alt = ""; logo.hidden = true;
      card.append(logo);
      const loader = new window.FourPlayCarousel.ArtworkLoader(window.FourPlayV2.artworkEnvironment);
      logoLoaders.set(card, loader);
      logoQueue.push({ card, game, loader, logo });
    });
    pumpLogoQueue();
  }
  if (window.FourPlayV2) {
    const originalUpdateCovers = window.FourPlayV2.updateCovers;
    window.FourPlayV2.updateCovers = (selection, cards) => {
      const result = originalUpdateCovers?.(selection, cards);
      addGameLogos(selection, cards);
      return result;
    };
  }

  // A short placeholder fits beside the logo, Live and Filters on a phone.
  const search = document.querySelector("#game-filter");
  if (search) search.placeholder = "Search";
  // Receiver statistics and the play screen's heading only with ?debug=1.
  if (new URLSearchParams(location.search).get("debug") === "1") body.classList.add("v5-debug");

  const toolbar = document.querySelector(".v4-toolbar");
  const brand = document.createElement("div");
  brand.className = "v5-brand";
  brand.innerHTML = '<img src="/client-v5/app-logo.png" alt="4-Play" />';
  toolbar?.prepend(brand);

  const attract = document.createElement("section");
  attract.className = "v5-attract";
  attract.hidden = true;
  attract.setAttribute("aria-label", "4-Play attract mode");
  attract.innerHTML = `
    <img class="v5-attract-art" alt="" />
    <div class="v5-attract-wash"></div>
    <div class="v5-attract-copy">
      <img class="v5-attract-game-logo" alt="" hidden />
      <h1>4-Play Arcade</h1>
      <p class="v5-attract-meta"></p>
    </div>
    <div class="v5-attract-progress" aria-hidden="true"></div>`;
  body.append(attract);

  const art = attract.querySelector(".v5-attract-art");
  const title = attract.querySelector("h1");
  const gameLogo = attract.querySelector(".v5-attract-game-logo");
  const meta = attract.querySelector(".v5-attract-meta");
  let idleTimer = null, rotation = null, slide = 0, visible = false, gamepadState = "";
  // The page carries the server settings (FOURPLAY_ATTRACT_IDLE_SECONDS and
  // FOURPLAY_ATTRACT_SLIDE_SECONDS); Admin overrides from /api/v1/attract replace
  // them. Idle 0 turns attract mode off. ?attract=1 keeps the short preview.
  const preview = new URLSearchParams(location.search).get("attract") === "1";
  const wholeSeconds = (value, minimum) => Number.isInteger(value) && value >= minimum ? value : null;
  const serverIdle = wholeSeconds(Number.parseInt(body.dataset.attractIdleSeconds ?? "", 10), 0) ?? 45;
  const serverSlide = wholeSeconds(Number.parseInt(body.dataset.attractSlideSeconds ?? "", 10), 1) ?? 10;
  const transitionName = value => ["rise", "fade", "cut"].includes(value) ? value : null;
  const serverTransition = transitionName(body.dataset.attractTransition) ?? "rise";
  // null keeps each style's own length from the stylesheet.
  const transitionLength = value => Number.isInteger(value) && value >= 100 && value <= 3000 ? value : null;
  const serverTransitionMs = transitionLength(Number.parseInt(body.dataset.attractTransitionMs ?? "", 10));
  // Only these CSS keywords reach the stylesheet.
  const easingName = value => ["ease", "ease-in", "ease-out", "ease-in-out", "linear"].includes(value) ? value : null;
  const serverEasing = easingName(body.dataset.attractEasing) ?? "ease-out";
  const orderName = value => ["library", "alphabetical", "shuffle"].includes(value) ? value : null;
  const serverOrder = orderName(body.dataset.attractOrder) ?? "library";
  let idleMs = preview ? 1500 : serverIdle * 1000;
  let slideMs = serverSlide * 1000;
  let transition = serverTransition;
  let transitionMs = serverTransitionMs;
  let easing = serverEasing;
  let order = serverOrder;
  // ?seat=<name> in this seat's address picks its Admin seat priorities, if any.
  const seatName = (name => /^[a-z0-9]([a-z0-9-]{0,30}[a-z0-9])?$/.test(name) ? name : null)(
    (new URLSearchParams(location.search).get("seat") ?? "").trim().toLowerCase());
  let seatPriorities = null;
  // Admin time windows, checked against this seat's own clock before each slide.
  let timeWindows = [];
  const weekdays = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
  const clockMinutes = text => {
    const match = /^([01]\d|2[0-3]):([0-5]\d)$/.exec(typeof text === "string" ? text : "");
    return match ? Number(match[1]) * 60 + Number(match[2]) : null;
  };
  // The priorities of the windows open at `now`, first listed first. A window
  // includes its start but not its end; one that ends before it starts runs
  // overnight, and its days are the days it starts on (none means every day).
  // A window's days and dates are those it starts on: past midnight, yesterday's.
  const localDate = date => [date.getFullYear(), date.getMonth() + 1, date.getDate()]
    .map((part, index) => String(part).padStart(index ? 2 : 4, "0")).join("-");
  const isDate = value => typeof value === "string" && /^\d{4}-\d{2}-\d{2}$/.test(value);
  const isMonthDay = value => typeof value === "string" && /^\d{2}-\d{2}$/.test(value);
  // Whether a start date is within a window's dates; yearly ones compare MM-DD and may wrap.
  function inDates(window, date) {
    if (window.yearly !== true) {
      return (window.from == null || date >= window.from) && (window.until == null || date <= window.until);
    }
    const day = date.slice(5);
    return window.from <= window.until
      ? day >= window.from && day <= window.until
      : day >= window.from || day <= window.until;
  }
  function openTimePriorities(now) {
    const minutes = now.getHours() * 60 + now.getMinutes();
    const before = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1);
    const today = { weekday: weekdays[now.getDay()], date: localDate(now) };
    const yesterday = { weekday: weekdays[before.getDay()], date: localDate(before) };
    return timeWindows.filter(window => {
      const start = clockMinutes(window?.start), end = clockMinutes(window?.end);
      if (start === null || end === null || start === end) return false;
      // An unreadable date would open the window more widely than meant.
      const readable = window.yearly === true
        ? isMonthDay(window.from) && isMonthDay(window.until)
        : [window.from, window.until].every(date => date == null || isDate(date));
      if (!readable) return false;
      const days = Array.isArray(window.days) && window.days.length ? window.days : weekdays;
      const startsOn = day => days.includes(day.weekday) && inDates(window, day.date);
      return start < end
        ? startsOn(today) && minutes >= start && minutes < end
        : (startsOn(today) && minutes >= start) || (startsOn(yesterday) && minutes < end);
    }).map(window => window.priorities).filter(priorities => priorities && typeof priorities === "object");
  }
  // Shuffle ranks last until attract mode is left or a cycle ends.
  const shuffleRanks = new Map();
  let lastSlideId = null;
  let gameOrder = null;
  // The stylesheet reads these: the transition style and length, and how long the progress bar fills.
  function styleAttract() {
    attract.dataset.transition = transition;
    attract.style.setProperty("--v5-slide-duration", `${slideMs}ms`);
    if (transitionMs) attract.style.setProperty("--v5-transition-duration", `${transitionMs}ms`);
    else attract.style.removeProperty("--v5-transition-duration");
    attract.style.setProperty("--v5-transition-easing", easing);
  }
  styleAttract();

  // A game's attract priority (1 shows first), or Infinity when it has none. The
  // most specific setting wins: this seat's, then the first open time window's,
  // then the game's own.
  function attractPriority(game, id, open) {
    const timed = open.find(priorities => Object.hasOwn(priorities, id));
    const priority = seatPriorities && Object.hasOwn(seatPriorities, id) ? seatPriorities[id]
      : timed ? timed[id] : game?.metadata?.attract_priority;
    return Number.isInteger(priority) && priority >= 1 ? priority : Infinity;
  }

  function slides() {
    let cards = [...document.querySelectorAll("#games .game-cover")];
    if (gameOrder) {
      cards = cards.filter(card => gameOrder.has(card.dataset.gameId))
        .sort((a, b) => gameOrder.get(a.dataset.gameId) - gameOrder.get(b.dataset.gameId));
    }
    const open = openTimePriorities(new Date());
    const list = cards.map(card => {
      const game = games.get(card.dataset.gameId);
      const name = card.querySelector(".cover-name")?.textContent?.trim() || "4-Play Arcade";
      return {
        id: card.dataset.gameId,
        sortKey: game?.metadata?.sort_title?.trim() || name,
        priority: attractPriority(game, card.dataset.gameId, open),
        title: name,
        image: card.querySelector(".cover-art:not([hidden])")?.src || "",
        logo: card.querySelector(".v5-game-logo:not([hidden])")?.src || "",
        live: card.dataset.live === "true",
        description: game?.metadata?.description?.trim() || "",
      };
    });
    if (order === "alphabetical") {
      list.sort((a, b) => a.sortKey.localeCompare(b.sortKey, undefined, { numeric: true, sensitivity: "base" }));
    } else if (order === "shuffle") {
      // Ranks are drawn in card order so a shuffle does not depend on how sort compares.
      for (const value of list) if (!shuffleRanks.has(value.id)) shuffleRanks.set(value.id, Math.random());
      list.sort((a, b) => shuffleRanks.get(a.id) - shuffleRanks.get(b.id));
    }
    // Then games with an Admin attract priority, lowest first; then live sessions
    // before everything. Each sort is stable, so earlier orders survive within ties.
    list.sort((a, b) => a.priority === b.priority ? 0 : a.priority - b.priority);
    return list.sort((a, b) => Number(b.live) - Number(a.live));
  }

  function renderSlide() {
    let available = slides();
    if (!available.length) return exitAttract();
    if (order === "shuffle" && slide > 0 && slide % available.length === 0) {
      // A new cycle gets a new order, and never opens with the slide that just showed.
      shuffleRanks.clear();
      if (available.length > 1 && lastSlideId !== null) shuffleRanks.set(lastSlideId, 2);
      available = slides();
    }
    const value = available[slide++ % available.length];
    lastSlideId = value.id;
    art.hidden = !value.image;
    if (value.image) art.src = value.image;
    title.textContent = value.title;
    title.hidden = Boolean(value.logo);
    gameLogo.hidden = !value.logo;
    gameLogo.alt = value.logo ? value.title : "";
    if (value.logo) gameLogo.src = value.logo;
    meta.textContent = value.description;
    meta.hidden = !value.description;
    attract.classList.remove("is-changing");
    requestAnimationFrame(() => attract.classList.add("is-changing"));
  }

  function canAttract() {
    return !document.hidden && !body.classList.contains("browser-playing")
      && !document.querySelector("dialog[open]") && slides().length > 0;
  }
  function enterAttract() {
    if (!canAttract() || visible) return;
    visible = true; slide = 0; attract.hidden = false; body.classList.add("v5-attracting");
    renderSlide(); rotation = setInterval(renderSlide, slideMs);
  }
  function exitAttract() {
    shuffleRanks.clear(); lastSlideId = null;
    if (visible) {
      visible = false; attract.hidden = true; body.classList.remove("v5-attracting"); clearInterval(rotation);
    }
    clearTimeout(idleTimer);
    if (idleMs > 0) idleTimer = setTimeout(enterAttract, idleMs);
  }
  function applySettings(settings) {
    const idle = wholeSeconds(settings?.idle_seconds, 0) ?? serverIdle;
    const slideSeconds = wholeSeconds(settings?.slide_seconds, 1) ?? serverSlide;
    const ids = Array.isArray(settings?.game_ids) ? settings.game_ids.filter(id => typeof id === "string") : [];
    gameOrder = ids.length ? new Map(ids.map((id, index) => [id, index])) : null;
    const nextIdle = preview ? 1500 : idle * 1000;
    const nextSlide = slideSeconds * 1000;
    const idleChanged = nextIdle !== idleMs, slideChanged = nextSlide !== slideMs;
    idleMs = nextIdle; slideMs = nextSlide;
    transition = transitionName(settings?.transition) ?? serverTransition;
    transitionMs = transitionLength(settings?.transition_ms) ?? serverTransitionMs;
    easing = easingName(settings?.easing) ?? serverEasing;
    order = orderName(settings?.order) ?? serverOrder;
    const seats = settings?.seat_priorities;
    const forSeat = seatName && seats && typeof seats === "object" && Object.hasOwn(seats, seatName)
      ? seats[seatName] : null;
    seatPriorities = forSeat && typeof forSeat === "object" && !Array.isArray(forSeat) ? forSeat : null;
    timeWindows = Array.isArray(settings?.time_priorities) ? settings.time_priorities : [];
    styleAttract();
    if (visible && !slides().length) return exitAttract();
    if (visible && slideChanged) { clearInterval(rotation); rotation = setInterval(renderSlide, slideMs); }
    if (!visible && idleChanged) exitAttract();
  }
  function activity(event) {
    if (visible) event?.preventDefault?.();
    exitAttract();
  }
  for (const name of ["pointerdown", "keydown", "touchstart", "wheel"]) {
    window.addEventListener(name, activity, { capture: true, passive: name !== "keydown" });
  }
  document.addEventListener("visibilitychange", () => document.hidden ? exitAttract() : activity());

  // Browsers do not emit ordinary DOM events for controller activity.
  setInterval(() => {
    const pads = [...(navigator.getGamepads?.() || [])].filter(Boolean);
    const state = pads.map(pad => `${pad.index}:${pad.buttons.some(button => button.pressed)}:${pad.axes.some(axis => Math.abs(axis) > .45)}`).join("|");
    if (state !== gamepadState && /:true:|:false:true/.test(state)) activity();
    gamepadState = state;
  }, 500);

  // Admin changes reach open seats within a minute, without a reload.
  async function loadSettings() {
    if (!window.FourPlayV2) return;
    try {
      const response = await fetch(window.FourPlayV2.apiUrl("/api/v1/attract"), {
        credentials: "same-origin", cache: "no-store", headers: window.FourPlayV2.headers,
      });
      if (response.ok) applySettings(await response.json());
    } catch {
      // Keep the current settings; the next poll retries.
    }
  }
  if (window.FourPlayV2) {
    // The first cover update follows enrollment, so the seat cookie exists by then.
    const coversBeforeSettings = window.FourPlayV2.updateCovers;
    let settingsRequested = false;
    window.FourPlayV2.updateCovers = (...args) => {
      const result = coversBeforeSettings?.(...args);
      if (!settingsRequested) { settingsRequested = true; loadSettings(); }
      return result;
    };
    setInterval(loadSettings, 60000);
  }

  // /client-v5?game=<id> opens that game's details once the library first loads,
  // as if its card were tapped. /play hands Start, Join and Watch here until it
  // has its own play screen. Only the first load is used; an unknown id is ignored.
  const linkedGame = new URLSearchParams(location.search).get("game");
  if (linkedGame && window.FourPlayV2) {
    const coversBeforeLink = window.FourPlayV2.updateCovers;
    let linkHandled = false;
    window.FourPlayV2.updateCovers = (selection, cards) => {
      const result = coversBeforeLink?.(selection, cards);
      if (!linkHandled && cards.length) {
        linkHandled = true;
        const card = [...cards].find(candidate => candidate.dataset.gameId === linkedGame);
        if (card) setTimeout(() => card.click(), 0);
      }
      return result;
    };
  }

  const originalClose = window.FourPlayV4?.closeForPlay;
  const originalRestore = window.FourPlayV4?.restoreBrowse;
  if (window.FourPlayV4) {
    window.FourPlayV4.closeForPlay = (...args) => { exitAttract(); return originalClose?.(...args); };
    window.FourPlayV4.restoreBrowse = (...args) => { const result = originalRestore?.(...args); activity(); return result; };
  }
  exitAttract();
})();
