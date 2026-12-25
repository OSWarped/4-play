const assert = require("node:assert/strict");
const fs = require("node:fs");
const test = require("node:test");
const vm = require("node:vm");

const source = fs.readFileSync(require.resolve("../control-plane/server/static/client-v5/experience.js"), "utf8");
const attractScheduling = source.slice(source.indexOf("let idleTimer = null"), source.indexOf("function activity("));

function scheduledIdle({ seconds, search = "" }) {
  const timers = [];
  const dataset = seconds === undefined ? {} : { attractIdleSeconds: seconds };
  const context = vm.createContext({
    URLSearchParams,
    Number,
    body: { dataset },
    location: { search },
    attract: { querySelector: () => ({}) },
    setTimeout: (callback, delay) => { timers.push(delay); return timers.length; },
    clearTimeout: () => {},
  });
  vm.runInContext(`const art = null;\n${attractScheduling}\nexitAttract();`, context);
  return timers;
}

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
