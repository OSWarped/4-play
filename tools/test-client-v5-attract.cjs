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
function runAttract({ seconds, slideSeconds, transition, transitionMs, easing, search = "", cards = [card("game")], steps = "enterAttract()" }) {
  const timers = [];
  const intervals = [];
  const dataset = {};
  if (seconds !== undefined) dataset.attractIdleSeconds = seconds;
  if (slideSeconds !== undefined) dataset.attractSlideSeconds = slideSeconds;
  if (transition !== undefined) dataset.attractTransition = transition;
  if (transitionMs !== undefined) dataset.attractTransitionMs = transitionMs;
  if (easing !== undefined) dataset.attractEasing = easing;
  const classList = { add() {}, remove() {}, contains: () => false };
  const properties = {};
  const attract = { hidden: true, classList, dataset: {}, style: {
    setProperty: (name, value) => { properties[name] = value; },
    removeProperty: (name) => { delete properties[name]; },
  } };
  const context = vm.createContext({
    URLSearchParams,
    Number,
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
  const result = vm.runInContext(`const games = new Map();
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
