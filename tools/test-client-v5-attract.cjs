const assert = require("node:assert/strict");
const fs = require("node:fs");
const test = require("node:test");
const vm = require("node:vm");

const source = fs.readFileSync(require.resolve("../control-plane/server/static/client-v5/experience.js"), "utf8");
const attractScheduling = source.slice(source.indexOf("let idleTimer = null"), source.indexOf("function activity("));

function card(id, live = false) {
  return {
    dataset: { gameId: id, live: String(live) },
    querySelector: selector => selector === ".cover-name" ? { textContent: id } : null,
  };
}

// Runs V5's attract timing code with a stub page. `steps` runs after the
// initial idle timer is scheduled, with exitAttract, enterAttract,
// applySettings and slides in scope; its value is returned as `result`.
function runAttract({ seconds, slideSeconds, transition, transitionMs, easing, order, metadata = {}, random, now, search = "", cards = [card("game")], steps = "enterAttract()" }) {
  const timers = [];
  const intervals = [];
  const dataset = {};
  if (seconds !== undefined) dataset.attractIdleSeconds = seconds;
  if (slideSeconds !== undefined) dataset.attractSlideSeconds = slideSeconds;
  if (transition !== undefined) dataset.attractTransition = transition;
  if (transitionMs !== undefined) dataset.attractTransitionMs = transitionMs;
  if (easing !== undefined) dataset.attractEasing = easing;
  if (order !== undefined) dataset.attractOrder = order;
  // random: values Math.random returns in turn, then 0.
  const draws = [...(random || [])];
  const math = Object.create(Math);
  if (random) math.random = () => draws.length ? draws.shift() : 0;
  const classList = { add() {}, remove() {}, contains: () => false };
  const properties = {};
  const attract = { hidden: true, classList, dataset: {}, style: {
    setProperty: (name, value) => { properties[name] = value; },
    removeProperty: (name) => { delete properties[name]; },
  } };
  const context = vm.createContext({
    URLSearchParams,
    Number,
    Math: math,
    // now: the seat clock as local "YYYY-MM-DDTHH:MM"; otherwise the real clock.
    // Only "now" is fixed; dates built from parts are real.
    Date: now ? function FixedDate(...parts) { return parts.length ? new Date(...parts) : new Date(now); } : Date,
    Map,
    Array,
    body: { dataset, classList },
    location: { search },
    document: { hidden: false, querySelector: () => null, querySelectorAll: () => cards },
    attract,
    requestAnimationFrame: () => {},
    setTimeout: (callback, delay) => { timers.push(delay); return timers.length; },
    clearTimeout: () => {},
    setInterval: (callback, delay) => { intervals.push(delay); return intervals.length; },
    clearInterval: () => {},
  });
  const element = "({ hidden: false, classList: { add() {}, remove() {} } })";
  const entries = Object.entries(metadata).map(([id, value]) => [id, { metadata: value }]);
  const result = vm.runInContext(`const games = new Map(${JSON.stringify(entries)});
const art = ${element}, title = ${element}, gameLogo = ${element}, meta = ${element};
${attractScheduling}
exitAttract();
${steps}`, context);
  return { timers, intervals, result, showing: !attract.hidden, transition: attract.dataset.transition, progress: properties["--v5-slide-duration"], transitionLength: properties["--v5-transition-duration"], easing: properties["--v5-transition-easing"] };
}

const scheduledIdle = options => runAttract(options).timers;
const slideRotation = options => runAttract(options).intervals;
// JSON carries the titles out of the vm context as a plain array.
const slideTitles = (cards, settings) => JSON.parse(runAttract({
  cards, steps: `applySettings(${JSON.stringify(settings)}); JSON.stringify(slides().map(slide => slide.title))`,
}).result);

test("V5 attract mode waits for the server-configured idle period", () => {
  assert.deepEqual(scheduledIdle({ seconds: "120" }), [120000]);
  assert.deepEqual(scheduledIdle({ seconds: "5" }), [5000]);
});

test("V5 attract mode is disabled when the idle period is zero", () => {
  assert.deepEqual(scheduledIdle({ seconds: "0" }), []);
});

test("V5 attract mode falls back to 45 seconds without a usable setting", () => {
  assert.deepEqual(scheduledIdle({}), [45000]);
  assert.deepEqual(scheduledIdle({ seconds: "soon" }), [45000]);
  assert.deepEqual(scheduledIdle({ seconds: "-3" }), [45000]);
});

test("V5 ?attract=1 preview still starts quickly", () => {
  assert.deepEqual(scheduledIdle({ seconds: "120", search: "?attract=1" }), [1500]);
  assert.deepEqual(scheduledIdle({ seconds: "0", search: "?attract=1" }), [1500]);
  const admin = runAttract({ search: "?attract=1", steps: "applySettings({ idle_seconds: 600 })" });
  assert.deepEqual(admin.timers, [1500]);
});

test("V5 attract slides rotate at the server-configured interval", () => {
  assert.deepEqual(slideRotation({ slideSeconds: "25" }), [25000]);
  assert.deepEqual(slideRotation({ seconds: "0", slideSeconds: "4" }), [4000]);
});

test("V5 attract slides fall back to 10 seconds without a usable setting", () => {
  assert.deepEqual(slideRotation({}), [10000]);
  assert.deepEqual(slideRotation({ slideSeconds: "0" }), [10000]);
  assert.deepEqual(slideRotation({ slideSeconds: "fast" }), [10000]);
});

test("Admin timings replace the server settings, and null keeps them", () => {
  const timed = runAttract({ seconds: "45", steps: "applySettings({ idle_seconds: 90, slide_seconds: 20 }); enterAttract()" });
  assert.deepEqual(timed.timers, [45000, 90000]);
  assert.deepEqual(timed.intervals, [20000]);
  const off = runAttract({ seconds: "45", steps: "applySettings({ idle_seconds: 0 })" });
  assert.deepEqual(off.timers, [45000]);
  const kept = runAttract({ seconds: "30", slideSeconds: "8", steps: "applySettings({ idle_seconds: null, slide_seconds: null, game_ids: null }); enterAttract()" });
  assert.deepEqual(kept.timers, [30000]);
  assert.deepEqual(kept.intervals, [8000]);
});

test("Admin game choice filters and orders slides, live sessions first", () => {
  const cards = [card("aliens"), card("tmnt"), card("simpsons")];
  assert.deepEqual(slideTitles(cards, { game_ids: null }), ["aliens", "tmnt", "simpsons"]);
  assert.deepEqual(slideTitles(cards, { game_ids: ["simpsons", "aliens", "removed"] }), ["simpsons", "aliens"]);
  const live = [card("aliens"), card("tmnt", true), card("simpsons")];
  assert.deepEqual(slideTitles(live, { game_ids: ["simpsons", "tmnt"] }), ["tmnt", "simpsons"]);
});

// Titles of the first `count` slides shown after attract mode starts.
function shownTitles(count, options) {
  return JSON.parse(runAttract({
    ...options,
    steps: `const shown = []; enterAttract(); shown.push(title.textContent);
      for (let index = 1; index < ${count}; index += 1) { renderSlide(); shown.push(title.textContent); }
      JSON.stringify(shown)`,
  }).result);
}
const library = () => [card("tmnt"), card("aliens"), card("simpsons")];

test("V5 slides keep library order by default", () => {
  assert.deepEqual(shownTitles(4, { cards: library() }), ["tmnt", "aliens", "simpsons", "tmnt"]);
  assert.deepEqual(shownTitles(3, { cards: library(), order: "unknown" }), ["tmnt", "aliens", "simpsons"]);
});

test("V5 alphabetical order uses sort titles, ignores case, and keeps live games first", () => {
  assert.deepEqual(shownTitles(3, { cards: library(), order: "alphabetical" }), ["aliens", "simpsons", "tmnt"]);
  const metadata = { tmnt: { sort_title: "Ninja Turtles" }, simpsons: { sort_title: "SIMPSONS, THE" } };
  assert.deepEqual(shownTitles(3, { cards: library(), order: "alphabetical", metadata }), ["aliens", "tmnt", "simpsons"]);
  const live = [card("tmnt"), card("aliens"), card("simpsons", true)];
  assert.deepEqual(shownTitles(3, { cards: live, order: "alphabetical" }), ["simpsons", "aliens", "tmnt"]);
});

test("V5 shuffle draws a random order and keeps it for the whole cycle", () => {
  // Ranks are drawn in card order: tmnt 0.9, aliens 0.5, simpsons 0.1.
  assert.deepEqual(shownTitles(3, { cards: library(), order: "shuffle", random: [0.9, 0.5, 0.1] }),
    ["simpsons", "aliens", "tmnt"]);
  const live = [card("tmnt", true), card("aliens"), card("simpsons")];
  assert.deepEqual(shownTitles(3, { cards: live, order: "shuffle", random: [0.9, 0.5, 0.1] }),
    ["tmnt", "simpsons", "aliens"]);
});

test("V5 shuffle reshuffles each cycle without repeating the last slide", () => {
  // Cycle one ends on tmnt; with every later draw 0, cycle two would open on tmnt again.
  const shown = shownTitles(6, { cards: library(), order: "shuffle", random: [0.9, 0.5, 0.1] });
  assert.deepEqual(shown.slice(0, 3), ["simpsons", "aliens", "tmnt"]);
  assert.deepEqual(shown.slice(3), ["aliens", "simpsons", "tmnt"]);
  for (let run = 0; run < 25; run += 1) {
    const titles = shownTitles(9, { cards: library(), order: "shuffle" });
    for (const cycle of [titles.slice(0, 3), titles.slice(3, 6), titles.slice(6)]) {
      assert.deepEqual([...cycle].sort(), ["aliens", "simpsons", "tmnt"]);
    }
    assert.notEqual(titles[3], titles[2]);
    assert.notEqual(titles[6], titles[5]);
  }
});

test("V5 shuffle starts over when attract mode is left", () => {
  const titles = JSON.parse(runAttract({
    cards: library(), order: "shuffle", random: [0.9, 0.5, 0.1, 0.1, 0.5, 0.9],
    steps: `enterAttract(); const first = title.textContent; exitAttract(); enterAttract();
      JSON.stringify([first, title.textContent])`,
  }).result);
  assert.deepEqual(titles, ["simpsons", "tmnt"]);
});

test("games with an attract priority show first, lowest number first", () => {
  const cards = () => [card("tmnt"), card("aliens"), card("simpsons"), card("xmen")];
  const metadata = { simpsons: { attract_priority: 2 }, xmen: { attract_priority: 1 } };
  assert.deepEqual(shownTitles(4, { cards: cards(), metadata }), ["xmen", "simpsons", "tmnt", "aliens"]);
  // The rest keep the slide order: here alphabetical.
  assert.deepEqual(shownTitles(4, { cards: cards(), metadata: { tmnt: { attract_priority: 5 } }, order: "alphabetical" }),
    ["tmnt", "aliens", "simpsons", "xmen"]);
  // Equal priorities keep the slide order between them.
  const tied = { tmnt: { attract_priority: 3 }, aliens: { attract_priority: 3 } };
  assert.deepEqual(shownTitles(4, { cards: cards(), metadata: tied, order: "alphabetical" }),
    ["aliens", "tmnt", "simpsons", "xmen"]);
});

test("attract priorities stay first under shuffle, and live sessions still lead", () => {
  const metadata = { aliens: { attract_priority: 1 } };
  for (let run = 0; run < 20; run += 1) {
    const titles = shownTitles(3, { cards: library(), order: "shuffle", metadata });
    assert.equal(titles[0], "aliens");
    assert.deepEqual([...titles].sort(), ["aliens", "simpsons", "tmnt"]);
  }
  const live = [card("tmnt"), card("aliens"), card("simpsons", true)];
  assert.deepEqual(shownTitles(3, { cards: live, metadata }), ["simpsons", "aliens", "tmnt"]);
});

test("unusable attract priorities are ignored", () => {
  const metadata = { simpsons: { attract_priority: 0 }, aliens: { attract_priority: "1" }, tmnt: { attract_priority: 1.5 } };
  assert.deepEqual(shownTitles(3, { cards: library(), metadata }), ["tmnt", "aliens", "simpsons"]);
});

// Slide titles on a seat whose address is /client-v5?seat=<seat>, after Admin settings arrive.
function seatTitles({ seat, settings, metadata, now, cards = library() }) {
  return JSON.parse(runAttract({
    cards, metadata, now, search: seat === undefined ? "" : `?seat=${encodeURIComponent(seat)}`,
    steps: `applySettings(${JSON.stringify(settings)}); JSON.stringify(slides().map(slide => slide.title))`,
  }).result);
}

test("a named seat's priorities replace the games' own on that seat only", () => {
  const settings = { seat_priorities: { lobby: { simpsons: 1 }, bar: { aliens: 1 } } };
  const metadata = { tmnt: { attract_priority: 5 } };
  assert.deepEqual(seatTitles({ seat: "lobby", settings, metadata }), ["simpsons", "tmnt", "aliens"]);
  assert.deepEqual(seatTitles({ seat: "bar", settings, metadata }), ["aliens", "tmnt", "simpsons"]);
  assert.deepEqual(seatTitles({ seat: "patio", settings, metadata }), ["tmnt", "aliens", "simpsons"]);
  assert.deepEqual(seatTitles({ settings, metadata }), ["tmnt", "aliens", "simpsons"]);
  // A seat's priority can move a game behind another game's own priority.
  const behind = { seat_priorities: { lobby: { tmnt: 9, aliens: 2 } } };
  assert.deepEqual(seatTitles({ seat: "lobby", settings: behind, metadata: { simpsons: { attract_priority: 3 }, tmnt: { attract_priority: 1 } } }),
    ["aliens", "simpsons", "tmnt"]);
});

test("seat names are matched case-insensitively and must be valid", () => {
  const settings = { seat_priorities: { lobby: { simpsons: 1 } } };
  assert.deepEqual(seatTitles({ seat: " LOBBY ", settings }), ["simpsons", "tmnt", "aliens"]);
  for (const seat of ["lob by", "-lobby", "lobby-", "lob_by", "a".repeat(33), ""]) {
    assert.deepEqual(seatTitles({ seat, settings: { seat_priorities: { [seat.trim().toLowerCase()]: { simpsons: 1 } } } }),
      ["tmnt", "aliens", "simpsons"], seat);
  }
});

test("seat priorities ignore inherited names and bad shapes", () => {
  for (const seat of ["constructor", "tostring"]) {
    assert.deepEqual(seatTitles({ seat, settings: { seat_priorities: { lobby: { simpsons: 1 } } } }),
      ["tmnt", "aliens", "simpsons"], seat);
  }
  assert.deepEqual(seatTitles({ seat: "lobby", settings: { seat_priorities: { lobby: { constructor: 1, simpsons: "1" } } } }),
    ["tmnt", "aliens", "simpsons"]);
  assert.deepEqual(seatTitles({ seat: "lobby", settings: { seat_priorities: { lobby: ["simpsons"] } } }),
    ["tmnt", "aliens", "simpsons"]);
  assert.deepEqual(seatTitles({ seat: "lobby", settings: { seat_priorities: null } }), ["tmnt", "aliens", "simpsons"]);
  // Clearing Admin's seat priorities returns the seat to the games' own.
  assert.deepEqual(JSON.parse(runAttract({
    search: "?seat=lobby", metadata: { aliens: { attract_priority: 1 } }, cards: library(),
    steps: `applySettings({ seat_priorities: { lobby: { simpsons: 1 } } }); applySettings({});
      JSON.stringify(slides().map(slide => slide.title))`,
  }).result), ["aliens", "tmnt", "simpsons"]);
});

// 2026-12-18 is a Friday.
const at = (time, date = "2026-12-18") => `${date}T${time}`;
const windowed = (windows) => ({ time_priorities: windows });
const timeTitles = (time, settings, extra = {}) => seatTitles({ settings, now: at(time, extra.date), ...extra });

test("a time window's priorities apply from its start until its end", () => {
  const settings = windowed([{ start: "17:00", end: "23:00", days: [], priorities: { simpsons: 1 } }]);
  assert.deepEqual(timeTitles("16:59", settings), ["tmnt", "aliens", "simpsons"]);
  assert.deepEqual(timeTitles("17:00", settings), ["simpsons", "tmnt", "aliens"]);
  assert.deepEqual(timeTitles("22:59", settings), ["simpsons", "tmnt", "aliens"]);
  assert.deepEqual(timeTitles("23:00", settings), ["tmnt", "aliens", "simpsons"]);
});

test("an overnight window runs past midnight and belongs to the day it starts", () => {
  const settings = windowed([{ start: "22:00", end: "02:00", days: ["fri"], priorities: { aliens: 1 } }]);
  const first = ["aliens", "tmnt", "simpsons"], none = ["tmnt", "aliens", "simpsons"];
  assert.deepEqual(timeTitles("21:59", settings), none);
  assert.deepEqual(timeTitles("22:00", settings), first);
  assert.deepEqual(timeTitles("01:59", settings, { date: "2026-12-19" }), first);
  assert.deepEqual(timeTitles("02:00", settings, { date: "2026-12-19" }), none);
  // Friday 01:00 belongs to Thursday's window, which this one isn't.
  assert.deepEqual(timeTitles("01:00", settings), none);
  assert.deepEqual(timeTitles("22:00", settings, { date: "2026-12-19" }), none);
});

test("days limit a window; no days means every day", () => {
  const weekend = windowed([{ start: "09:00", end: "12:00", days: ["sat", "sun"], priorities: { simpsons: 1 } }]);
  assert.deepEqual(timeTitles("10:00", weekend), ["tmnt", "aliens", "simpsons"]);
  assert.deepEqual(timeTitles("10:00", weekend, { date: "2026-12-19" }), ["simpsons", "tmnt", "aliens"]);
  assert.deepEqual(timeTitles("10:00", weekend, { date: "2026-12-20" }), ["simpsons", "tmnt", "aliens"]);
  const daily = windowed([{ start: "09:00", end: "12:00", priorities: { simpsons: 1 } }]);
  for (const date of ["2026-12-14", "2026-12-16", "2026-12-20"]) {
    assert.deepEqual(timeTitles("10:00", daily, { date }), ["simpsons", "tmnt", "aliens"], date);
  }
});

test("the seat beats the time window, which beats the game, and the first open window wins", () => {
  const metadata = { tmnt: { attract_priority: 2 } };
  const settings = {
    seat_priorities: { lobby: { aliens: 9 } },
    time_priorities: [
      { start: "18:00", end: "20:00", priorities: { aliens: 1, tmnt: 5 } },
      { start: "17:00", end: "21:00", priorities: { simpsons: 3, tmnt: 2 } },
    ],
  };
  // Window one's tmnt 5 wins over window two's 2; aliens 1, simpsons 3.
  assert.deepEqual(timeTitles("19:00", settings, { metadata }), ["aliens", "simpsons", "tmnt"]);
  // Only window two: tmnt 2, simpsons 3.
  assert.deepEqual(timeTitles("17:30", settings, { metadata }), ["tmnt", "simpsons", "aliens"]);
  // On the lobby seat its own aliens 9 beats window one's aliens 1.
  assert.deepEqual(timeTitles("19:00", settings, { metadata, seat: "lobby" }), ["simpsons", "tmnt", "aliens"]);
  // Outside every window, the games' own priorities.
  assert.deepEqual(timeTitles("12:00", settings, { metadata }), ["tmnt", "aliens", "simpsons"]);
});

test("a time window applies only on the dates it may start on", () => {
  const settings = windowed([{ start: "09:00", end: "17:00", from: "2026-12-20", until: "2027-01-02", priorities: { simpsons: 1 } }]);
  const on = (date) => timeTitles("12:00", settings, { date })[0];
  assert.equal(on("2026-12-19"), "tmnt");
  assert.equal(on("2026-12-20"), "simpsons", "the first date is included");
  assert.equal(on("2027-01-02"), "simpsons", "the last date is included");
  assert.equal(on("2027-01-03"), "tmnt");
  // Either side may be left open.
  const opened = (from, until) => timeTitles("12:00", windowed([{ start: "09:00", end: "17:00", from, until, priorities: { simpsons: 1 } }]),
    { date: "2026-12-18" })[0];
  assert.equal(opened(null, "2026-12-18"), "simpsons");
  assert.equal(opened(undefined, "2026-12-17"), "tmnt");
  assert.equal(opened("2026-12-18", null), "simpsons");
  assert.equal(opened("2026-12-19", undefined), "tmnt");
});

test("past midnight, a dated window goes by the date it started on", () => {
  const settings = windowed([{ start: "22:00", end: "02:00", from: "2026-12-31", until: "2026-12-31", priorities: { simpsons: 1 } }]);
  assert.equal(timeTitles("23:00", settings, { date: "2026-12-31" })[0], "simpsons");
  // Across the new year, the window that started on the 31st still runs.
  assert.equal(timeTitles("01:00", settings, { date: "2027-01-01" })[0], "simpsons");
  assert.equal(timeTitles("23:00", settings, { date: "2027-01-01" })[0], "tmnt");
  assert.equal(timeTitles("01:00", settings, { date: "2026-12-31" })[0], "tmnt");
  // Across a month end: started on 2027-02-28, still running on 03-01.
  const february = windowed([{ start: "22:00", end: "02:00", from: "2027-02-28", until: "2027-02-28", priorities: { simpsons: 1 } }]);
  assert.equal(timeTitles("01:00", february, { date: "2027-03-01" })[0], "simpsons");
});

test("a yearly window repeats its dates every year, over the new year too", () => {
  const holiday = (from, until, extra = {}) => windowed([{ start: "00:00", end: "23:59", from, until, yearly: true, priorities: { simpsons: 1 }, ...extra }]);
  const on = (settings, date, time = "12:00") => timeTitles(time, settings, { date })[0];
  const halloween = holiday("10-31", "10-31");
  for (const year of ["2026", "2027", "2030"]) {
    assert.equal(on(halloween, `${year}-10-31`), "simpsons", year);
    assert.equal(on(halloween, `${year}-10-30`), "tmnt", year);
    assert.equal(on(halloween, `${year}-11-01`), "tmnt", year);
  }
  const season = holiday("12-20", "01-02");
  for (const [date, expected] of [["2026-12-19", "tmnt"], ["2026-12-20", "simpsons"], ["2026-12-31", "simpsons"],
    ["2027-01-01", "simpsons"], ["2027-01-02", "simpsons"], ["2027-01-03", "tmnt"], ["2027-06-15", "tmnt"], ["2027-12-25", "simpsons"]]) {
    assert.equal(on(season, date), expected, date);
  }
  // Past midnight it goes by the day it started: 23:00 on 10-31 runs to 02:00 on 11-01.
  const night = holiday("10-31", "10-31", { start: "23:00", end: "02:00" });
  assert.equal(on(night, "2026-11-01", "01:00"), "simpsons");
  assert.equal(on(night, "2026-11-01", "23:30"), "tmnt");
  // A leap day comes only in leap years.
  const leap = holiday("02-29", "02-29");
  assert.equal(on(leap, "2028-02-29"), "simpsons");
  assert.equal(on(leap, "2027-02-28"), "tmnt");
  assert.equal(on(leap, "2027-03-01"), "tmnt");
  // Without yearly: true the same text is not a date, so the window is ignored.
  assert.equal(on(holiday("10-31", "10-31", { yearly: "true" }), "2026-10-31"), "tmnt");
});

test("unusable time windows are ignored", () => {
  for (const window of [
    { start: "00:00", end: "23:59", from: "2026-1-01", priorities: { simpsons: 1 } },
    { start: "00:00", end: "23:59", until: 20271231, priorities: { simpsons: 1 } },
    { start: "00:00", end: "23:59", yearly: true, from: "12-18", priorities: { simpsons: 1 } },
    { start: "00:00", end: "23:59", yearly: true, from: "2026-12-18", until: "12-18", priorities: { simpsons: 1 } },
    { start: "9:00", end: "23:00", priorities: { simpsons: 1 } },
    { start: "09:00", end: "09:00", priorities: { simpsons: 1 } },
    { start: "09:00", end: "24:00", priorities: { simpsons: 1 } },
    { start: "09:00", end: "23:00", priorities: null },
    { start: "09:00", end: "23:00", priorities: { simpsons: "1" } },
    null,
  ]) {
    assert.deepEqual(timeTitles("12:00", windowed([window])), ["tmnt", "aliens", "simpsons"], JSON.stringify(window));
  }
  assert.deepEqual(timeTitles("12:00", { time_priorities: { start: "09:00" } }), ["tmnt", "aliens", "simpsons"]);
});

test("Admin can change the slide order", () => {
  assert.deepEqual(JSON.parse(runAttract({
    cards: library(), steps: "applySettings({ order: 'alphabetical' }); JSON.stringify(slides().map(slide => slide.title))",
  }).result), ["aliens", "simpsons", "tmnt"]);
  assert.deepEqual(JSON.parse(runAttract({
    cards: library(), order: "alphabetical",
    steps: "applySettings({ order: null }); JSON.stringify(slides().map(slide => slide.title))",
  }).result), ["aliens", "simpsons", "tmnt"]);
  assert.deepEqual(JSON.parse(runAttract({
    cards: library(), order: "alphabetical",
    steps: "applySettings({ order: 'library', game_ids: ['simpsons', 'tmnt'] }); JSON.stringify(slides().map(slide => slide.title))",
  }).result), ["simpsons", "tmnt"]);
});

test("Admin changes apply while attract mode is showing", () => {
  const faster = runAttract({ steps: "enterAttract(); applySettings({ slide_seconds: 5 })" });
  assert.deepEqual(faster.intervals, [10000, 5000]);
  assert.equal(faster.showing, true);
  const unchanged = runAttract({ steps: "enterAttract(); applySettings({})" });
  assert.deepEqual(unchanged.intervals, [10000]);
  const gone = runAttract({ steps: "enterAttract(); applySettings({ game_ids: ['removed'] })" });
  assert.equal(gone.showing, false);
});

test("V5 slides use the server transition, and Admin can replace it", () => {
  assert.equal(runAttract({}).transition, "rise");
  assert.equal(runAttract({ transition: "fade" }).transition, "fade");
  assert.equal(runAttract({ transition: "wipe" }).transition, "rise");
  assert.equal(runAttract({ transition: "fade", steps: "applySettings({ transition: 'cut' })" }).transition, "cut");
  assert.equal(runAttract({ transition: "fade", steps: "applySettings({ transition: null })" }).transition, "fade");
  assert.equal(runAttract({ transition: "cut", steps: "applySettings({ transition: 'spin' })" }).transition, "cut");
});

test("the V5 progress bar fills over the slide time", () => {
  assert.equal(runAttract({}).progress, "10000ms");
  assert.equal(runAttract({ slideSeconds: "25" }).progress, "25000ms");
  assert.equal(runAttract({ steps: "applySettings({ slide_seconds: 7 })" }).progress, "7000ms");
});

test("V5 transitions keep their own length unless the server or Admin sets one", () => {
  assert.equal(runAttract({}).transitionLength, undefined);
  assert.equal(runAttract({ transitionMs: "" }).transitionLength, undefined);
  assert.equal(runAttract({ transitionMs: "1200" }).transitionLength, "1200ms");
  assert.equal(runAttract({ transitionMs: "50" }).transitionLength, undefined);
  assert.equal(runAttract({ steps: "applySettings({ transition_ms: 900 })" }).transitionLength, "900ms");
  assert.equal(runAttract({ transitionMs: "1200", steps: "applySettings({ transition_ms: null })" }).transitionLength, "1200ms");
  assert.equal(runAttract({ transitionMs: "1200", steps: "applySettings({ transition_ms: 5000 })" }).transitionLength, "1200ms");
  // Clearing an Admin length goes back to the style's own length.
  assert.equal(runAttract({ steps: "applySettings({ transition_ms: 900 }); applySettings({})" }).transitionLength, undefined);
});

test("V5 transitions use the server easing, and Admin can replace it", () => {
  assert.equal(runAttract({}).easing, "ease-out");
  assert.equal(runAttract({ easing: "linear" }).easing, "linear");
  assert.equal(runAttract({ easing: "cubic-bezier(0, 0, 1, 1)" }).easing, "ease-out");
  assert.equal(runAttract({ easing: "linear", steps: "applySettings({ easing: 'ease-in-out' })" }).easing, "ease-in-out");
  assert.equal(runAttract({ easing: "linear", steps: "applySettings({ easing: null })" }).easing, "linear");
  assert.equal(runAttract({ easing: "ease-in", steps: "applySettings({ easing: 'steps(4)' })" }).easing, "ease-in");
});

test("the V5 stylesheet styles every transition and times the progress bar from the slide", () => {
  const css = fs.readFileSync(require.resolve("../control-plane/server/static/client-v5/styles.css"), "utf8");
  assert.match(css, /\.v5-attract\.is-changing \.v5-attract-copy \{ animation: v5-copy-in var\(--v5-transition-duration, 420ms\) var\(--v5-transition-easing, ease-out\)/);
  assert.match(css, /\.v5-attract-art \{ animation: v5-fade-in var\(--v5-transition-duration, 700ms\) var\(--v5-transition-easing, ease-out\)/);
  assert.match(css, /\.v5-attract\[data-transition="fade"\]\.is-changing \.v5-attract-art/);
  assert.match(css, /\.v5-attract\[data-transition="cut"\]\.is-changing \.v5-attract-copy \{ animation: none; \}/);
  assert.match(css, /\.v5-attract-progress \{ animation: v5-progress var\(--v5-slide-duration, 10s\)/);
  assert.match(css, /prefers-reduced-motion: reduce\)[^}]*\.v5-attract \* \{ animation: none !important/);
});
