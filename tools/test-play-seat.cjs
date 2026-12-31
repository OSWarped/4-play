/* /play's seat (play/seat.js): API paths, session waits and the bootstrap. Carries
   over the adapter tests of the removed V2 client (test-client-v2.cjs). */
const assert = require("node:assert/strict");
const { test } = require("node:test");
const Seat = require("../control-plane/server/static/play/seat.js");

test("API paths stay same-origin and scoped, and refuse query or fragment credentials", () => {
  assert.equal(Seat.apiUrl("/api/v1/games", "http://arcade"), "/client-v2/api/games");
  assert.equal(Seat.apiUrl("http://arcade/api/v1/sessions/x/webrtc/offer", "http://arcade"), "/client-v2/api/sessions/x/webrtc/offer");
  for (const path of ["http://evil/api/v1/games", "/admin", "/api/v1/games?token=secret", "/api/v1/games#secret", "/client-v2/api/games"]) {
    assert.throws(() => Seat.apiUrl(path, "http://arcade"), undefined, path);
  }
  assert.deepEqual(Seat.headers, { "X-4Play-Client": "v2" });
});

test("a launch waits for active media, fails explicitly and has a bounded deadline", async () => {
  const active = { id: "s1", state: "active", connection_grant: { webrtc_signaling: { offer_path: "/api/v1/sessions/s1/webrtc/offer" } } };
  let now = 0, requests = 0;
  const result = await Seat.waitForSession({ id: "s1", state: "allocated" }, async id => {
    assert.equal(id, "s1"); return ++requests === 1 ? { id, state: "launching" } : active;
  }, async ms => { now += ms; }, 2000, () => now);
  assert.equal(result, active); assert.equal(requests, 2);
  for (const state of ["launch_failed", "runtime_lost", "allocation_failed", "stopped", "stopping", "terminated", "unhealthy"]) {
    await assert.rejects(Seat.waitForSession({ state }, () => assert.fail(), () => assert.fail()), /could not start/);
  }
  await assert.rejects(Seat.waitForSession({ state: "launch_failed", failure_reason: "ROM missing" }, () => assert.fail(), () => assert.fail()), /ROM missing/);
  now = 0;
  await assert.rejects(Seat.waitForSession({ id: "s1", state: "active" }, async () => ({ state: "active" }), async ms => { now += ms; }, 1000, () => now), /taking too long/);
  await assert.rejects(Seat.waitForSession({ id: "s1" }, async () => { throw Error("offline"); }, async () => {}), /offline/);
});

test("the bootstrap and media configuration send only the seat header and the cookie", async () => {
  const requests = [];
  const fetch = async (url, options) => { requests.push([url, options]); return { ok: true, json: async () => ({ seat_id: "seat-1" }) }; };
  const vm = require("node:vm"), fs = require("node:fs");
  const root = { location: { origin: "http://arcade", replace: assert.fail }, URL, AbortController, fetch };
  vm.runInNewContext(fs.readFileSync("control-plane/server/static/play/seat.js", "utf8"), { window: root });
  assert.deepEqual(await root.FourPlaySeat.bootstrap(), { seat_id: "seat-1" });
  await root.FourPlaySeat.mediaConfiguration();
  await root.FourPlaySeat.artworkEnvironment.fetch("/api/v1/assets/media/tmnt/logo.png", { headers: { "X-4Play-Client": "v2" } });
  assert.deepEqual(requests.map(([url]) => url), ["/client-v2/bootstrap", "/client-v2/webrtc-config", "/client-v2/api/assets/media/tmnt/logo.png"]);
  for (const [, options] of requests) {
    assert.equal(options.credentials, "same-origin");
    assert.doesNotMatch(JSON.stringify(options.headers), /Authorization|Bearer/);
  }
  assert.equal(requests[0][1].method, "POST");
  assert.equal(requests[0][1].body, "{}");
});
