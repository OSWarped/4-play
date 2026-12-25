const assert = require("node:assert/strict");
const fs = require("node:fs");
const test = require("node:test");
const vm = require("node:vm");

const source = fs.readFileSync(require.resolve("../control-plane/server/static/client-v5/experience.js"), "utf8");
const attractScheduling = source.slice(source.indexOf("let idleTimer = null"), source.indexOf("function activity("));

function runAttract({ seconds, slideSeconds, search = "" }) {
  const timers = [];
  const intervals = [];
  const dataset = {};
  if (seconds !== undefined) dataset.attractIdleSeconds = seconds;
  if (slideSeconds !== undefined) dataset.attractSlideSeconds = slideSeconds;
  const classList = { add() {}, remove() {}, contains: () => false };
  const card = { dataset: { gameId: "game", live: "false" }, querySelector: () => null };
  const context = vm.createContext({
    URLSearchParams,
    Number,
    Map,
    body: { dataset, classList },
    location: { search },
    document: { hidden: false, querySelector: () => null, querySelectorAll: () => [card] },
    attract: { hidden: true, classList },
    requestAnimationFrame: () => {},
    setTimeout: (callback, delay) => { timers.push(delay); return timers.length; },
    clearTimeout: () => {},
    setInterval: (callback, delay) => { intervals.push(delay); return intervals.length; },
    clearInterval: () => {},
  });
  const element = "({ hidden: false, classList: { add() {}, remove() {} } })";
  vm.runInContext(`const games = new Map();
const art = ${element}, title = ${element}, gameLogo = ${element}, meta = ${element};
${attractScheduling}
exitAttract();
enterAttract();`, context);
  return { timers, intervals };
}

const scheduledIdle = options => runAttract(options).timers;
const slideRotation = options => runAttract(options).intervals;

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
