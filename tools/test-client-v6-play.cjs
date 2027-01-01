/* The /play play screen: its pure helpers and createPlayer, run with deterministic
   browser and API fakes. These carry over the guarantees the earlier seat client's
   lifecycle tests made for the removed seat client (client/app.js). */
const assert = require("node:assert/strict");
const { test } = require("node:test");
const play = require("../control-plane/server/static/play/app.js");
const Spectator = require("../control-plane/server/static/play/spectator.js");

const OFFER = "/api/v1/sessions/game-1/webrtc/offer";
const STATS = { stalled: false, silent: false, progressed: true, fps: 60, frames: 9, dropped: 0, lost: 0, jitterMs: 0, rttMs: 4 };
const flush = async (rounds = 40) => { for (let n = 0; n < rounds; n++) await Promise.resolve(); };

function setup(overrides = {}) {
  const peers = [], inputs = [], monitors = [], renewals = [], calls = [], overlays = [], intervals = [], timeouts = [];
  const history = { pushes: [], backs: 0, pushState(data) { this.pushes.push(data); }, back() { this.backs++; } };
  class Peer {
    constructor(configuration) {
      this.configuration = configuration; this.listeners = {}; this.connectionState = "new"; this.iceGatheringState = "complete";
      this.transceivers = []; peers.push(this);
    }
    addTransceiver(kind, options) { this.transceivers.push([kind, options.direction]); }
    addEventListener(name, callback) { this.listeners[name] = callback; }
    createDataChannel(label, options) {
      this.channel = { label, options, listeners: {}, addEventListener(name, callback) { this.listeners[name] = callback; } };
      return this.channel;
    }
    async createOffer() { return { sdp: "offer" }; }
    async setLocalDescription(offer) { this.localDescription = offer; }
    async setRemoteDescription(answer) { this.remote = answer; }
    close() { this.connectionState = "closed"; }
  }
  class Input {
    constructor(channel, surface) { this.channel = channel; this.surface = surface; this.running = false; this.released = 0; inputs.push(this); }
    bindTouch(panel, count) { this.panel = panel; this.touchCount = count; }
    start() { this.running = true; }
    stop() { this.running = false; }
    release() { this.released++; }
  }
  class Monitor {
    constructor(peer, report) { this.peer = peer; this.report = report; monitors.push(this); }
    start() {}
    stop() { this.stopped = true; }
  }
  Monitor.CredentialRenewal = class {
    constructor(delay, renew) { this.delay = delay; this.renew = renew; renewals.push(this); }
    start() {}
    stop() { this.stopped = true; }
  };
  class Overlay {
    constructor(surface, panel, options) { this.surface = surface; this.panel = panel; this.options = options; overlays.push(this); }
    start() { this.running = true; }
    stop() { this.running = false; }
    show() { this.shown = (this.shown || 0) + 1; }
    setBusy(busy) { this.busy = busy; }
  }
  const clock = { now: 1000 };
  const env = {
    performance: { now: () => clock.now },
    RTCPeerConnection: Peer, history, location: { href: "http://server/play" },
    MediaStream: class { constructor(tracks = []) { this.tracks = [...tracks]; } addTrack(track) { this.tracks.push(track); } getTracks() { return this.tracks; } },
    setInterval: (callback, ms) => { intervals.push({ callback, ms }); return intervals.length; },
    clearInterval: id => { if (intervals[id - 1]) intervals[id - 1].cleared = true; },
    // Timers run at once, so waitForSession's pauses do not stall the tests.
    setTimeout: (callback, ms) => { timeouts.push(ms); Promise.resolve().then(callback); return timeouts.length; },
    clearTimeout() {},
  };
  const video = { focused: 0, srcObject: null, focus() { this.focused++; }, played: 0 };
  const shown = { hidden: true, problems: [], notices: [], statuses: [], slots: [], controls: [], stats: [] };
  const firstButton = { focused: 0, focus() { this.focused++; } };
  const ui = {
    video, screen: { name: "screen" }, surface: { name: "stage" }, touch: { name: "touch" },
    bar: { name: "bar", querySelector: () => firstButton },
    show(title) { shown.hidden = false; shown.title = title; },
    hide() { shown.hidden = true; },
    status(text) { shown.status = text; shown.statuses.push(text); },
    problem(text, action) { shown.problem = text ? { text, action } : null; shown.problems.push(shown.problem); },
    notice(text) { shown.notice = text; if (text) shown.notices.push(text); },
    stats(text) { shown.stats.push(text); },
    controls(text) { shown.controls.push(text); },
    slots(list, busy, message) { shown.slots.push({ list, busy, message }); },
    attach(stream) { video.srcObject = stream; video.played++; return overrides.attach ? overrides.attach() : Promise.resolve(); },
    play: () => { video.played++; return Promise.resolve(); },
    detach() { video.srcObject = null; },
    exitFullscreen: async () => {},
  };
  const session = (id = "game-1") => ({
    id, state: "active", runtime_profile: { buttons_per_player: 2 },
    connection_grant: { webrtc_signaling: { offer_path: `/api/v1/sessions/${id}/webrtc/offer` } },
  });
  const api = {
    calls,
    mediaConfiguration: async () => ({ iceServers: [], credential_renew_after_ms: 2700000 }),
    offer: async (url, body) => { calls.push(["offer", url, body]); return { sdp_answer: "answer", input_peer_id: body.player_number ? "peer-1" : undefined }; },
    post: async (url, body) => { calls.push(["post", url, body]); return {}; },
    startGame: async (...args) => { calls.push(["start", ...args]); return session(); },
    reservePlayerSlot: async (...args) => { calls.push(["reserve", ...args]); return session(); },
    connectPlayerSlot: async (...args) => { calls.push(["connect", ...args]); return session(); },
    disconnectPlayerSlot: async (...args) => { calls.push(["disconnect", ...args]); return session(); },
    releasePlayerSlot: async (...args) => { calls.push(["release", ...args]); return session(); },
    spectate: async (...args) => { calls.push(["spectate", ...args]); return { id: "grant-1", webrtc_signaling: { offer_path: OFFER } }; },
    releaseSpectatorGrant: async (...args) => { calls.push(["releaseGrant", ...args]); },
    loadActiveSessions: async () => ({ sessions: [{ ...session(), player_slots: [{ player_number: 1, state: "occupied", seat_id: "x" }, { player_number: 2, state: "open" }] }] }),
    waitForSession: async (initial, pause) => { calls.push(["wait", initial.id]); await pause(500); return initial; },
    keepalive: (...args) => calls.push(["keepalive", ...args]),
    ...overrides.api,
  };
  let exits = 0;
  const player = play.createPlayer({
    env: { ...env, ...overrides.env }, Input, Monitor, Spectator: { ...Spectator, SpectatorOverlay: Overlay }, api, ui,
    seat: () => ({ seatId: "seat-1", destination: "198.51.100.7" }), onExit: () => { exits++; },
  });
  const retry = { url: OFFER, role: "player", player: 2, seat: "seat-1", buttons: "2", title: "Contra" };
  return { clock, player, peers, inputs, monitors, renewals, calls, overlays, intervals, history, video, shown, ui, api, retry, session,
    firstButton, exits: () => exits, s: player.state };
}
const kinds = calls => calls.map(call => call[0]);

// ---- Pure helpers ----------------------------------------------------------------------

test("Join takes this browser's own slot first, then the lowest open slot", () => {
  const session = (id, slots) => ({ id, player_slots: slots });
  const a = session("a", [{ player_number: 3, state: "open" }, { player_number: 2, state: "open" }, { player_number: 1, state: "occupied", seat_id: "x" }]);
  assert.deepEqual(play.joinChoice([a], "me"), { session: a, player: 2, rejoin: false });
  for (const state of ["reserved", "disconnected", "occupied"]) {
    const mine = session("b", [{ player_number: 1, state: "open" }, { player_number: 4, state, seat_id: "me" }]);
    assert.deepEqual(play.joinChoice([a, mine], "me"), { session: mine, player: 4, rejoin: true }, state);
  }
  // Another seat's slots are never this seat's to take.
  assert.equal(play.joinChoice([session("c", [{ player_number: 1, state: "disconnected", seat_id: "other" }])], "me"), null);
  assert.equal(play.joinChoice([session("c", [{ player_number: 1, state: "disconnected", seat_id: undefined }])], undefined), null);
  assert.equal(play.joinChoice([session("d", [{ state: "open" }, { player_number: 0, state: "open" }, { player_number: "2", state: "open" }])], "me"), null);
  assert.equal(play.joinChoice([], "me"), null);
  assert.equal(play.joinChoice(null, "me"), null);
  assert.equal(play.playLabel([a], "me"), "Join game");
  assert.equal(play.playLabel([session("e", [{ player_number: 1, state: "disconnected", seat_id: "me" }])], "me"), "Rejoin");
  assert.equal(play.playLabel([], "me"), "Play");
});

test("only a session's own offer path is accepted, and its lease path follows it", () => {
  assert.equal(play.offerSession("/api/v1/sessions/game-1/webrtc/offer"), "game-1");
  assert.equal(play.offerSession("/api/v1/sessions/a%20b/webrtc/offer"), "a b");
  for (const bad of ["http://evil/api/v1/sessions/x/webrtc/offer", "/api/v1/sessions/x/webrtc/offer?x=1", "/api/v1/sessions/x/y/webrtc/offer",
    "/api/v1/sessions//webrtc/offer", "/client-v2/api/sessions/x/webrtc/offer", "", null, undefined, 7]) {
    assert.equal(play.offerSession(bad), null, String(bad));
  }
  assert.equal(play.leasePath(OFFER, 2), "/api/v1/sessions/game-1/player-slots/2/webrtc-input/lease");
});

test("refusals read as something a player can act on", () => {
  assert.equal(play.errorText(409, { message: " Slot taken " }), "Slot taken");
  assert.equal(play.errorText(429, {}), "The arcade is busy. Try again in a moment.");
  assert.equal(play.errorText(409, {}), "That seat was just taken. Try again.");
  assert.equal(play.errorText(404, null), "That game is no longer running.");
  assert.equal(play.errorText(500, { message: "" }), "The arcade could not do that (error 500).");
});

test("the banner shows the worst trouble, and each kind says what to press", () => {
  assert.deepEqual(Object.keys(play.TROUBLE), ["lost", "interrupted", "controls", "blocked", "stalled", "silent"]);
  assert.equal(play.worstTrouble(new Set(["stalled", "lost"])), "lost");
  assert.equal(play.worstTrouble(new Set(["stalled", "blocked"])), "blocked");
  assert.equal(play.worstTrouble(new Set(["stalled", "controls"])), "controls");
  assert.equal(play.worstTrouble(new Set()), null);
  assert.equal(play.TROUBLE.blocked.action, "resume");
  for (const kind of ["lost", "interrupted", "controls", "stalled", "silent"]) {
    assert.equal(play.TROUBLE[kind].action, "reconnect");
    assert.match(play.TROUBLE[kind].back, / back\.$/);
  }
  assert.equal(play.TROUBLE.blocked.back, undefined, "the player just pressed Resume");
});

test("receiver statistics and the controls hint", () => {
  assert.equal(play.statsText(null), "Receiver statistics unavailable in this browser.");
  const stats = { stalled: true, fps: 59.94, decodeCounter: true, frames: 10, dropped: 1, lost: 2, jitterMs: 3.25, rttMs: null };
  assert.equal(play.statsText(stats, { videoWidth: 640, videoHeight: 480, paused: false }),
    "stalled · 59.9 fps · 10 decoded · 1 dropped · 2 lost packets · jitter 3.3 ms · RTT unknown · surface 640×480 · playing");
  assert.match(play.statsText({ ...stats, stalled: false, decodeCounter: false, rttMs: 12 }, { paused: true }),
    /^59\.9 fps · unknown decoded .* RTT 12\.0 ms · surface 0×0 · paused$/);
  assert.match(play.controlsHint("player", false), /hold LT \+ RT/);
  assert.match(play.controlsHint("player", false), /Esc leaves/);
  assert.match(play.controlsHint("player", true), /Coin adds credit/);
  assert.match(play.controlsHint("spectator", true), /^Watching/);
});

test("the in-game menu chord uses only buttons the game never receives", () => {
  const pad = (...down) => ({ buttons: Array.from({ length: 17 }, (_, index) => ({ pressed: down.includes(index) })) });
  assert.deepEqual(play.menuChord(pad(16)), { guide: true, triggers: false });
  assert.deepEqual(play.menuChord(pad(6, 7)), { guide: false, triggers: true });
  assert.deepEqual(play.menuChord(pad(6)), { guide: false, triggers: false });
  assert.deepEqual(play.menuChord(pad(8, 9)), { guide: false, triggers: false }, "Select + Start reach the game as coin and start");
  assert.deepEqual(play.menuChord(null), { guide: false, triggers: false });
  // input.js sends buttons 0-5, 8 and 9 to the game; 6, 7 and 16 are not among them.
  const { readPad } = require("../control-plane/server/static/play/input.js");
  assert.equal(readPad(pad(6, 7, 16)).buttons, 0);
  assert.equal(readPad(pad(0, 1, 2, 3, 4, 5, 8, 9)).buttons, 255);
  assert.ok(play.MENU_HOLD_MS >= 300 && play.MENU_HOLD_MS <= 1500);
});

// ---- Media lifecycle ---------------------------------------------------------------------

test("late media configuration cannot resurrect a player after stop", async () => {
  let resolve;
  const t = setup({ api: { mediaConfiguration: () => new Promise(done => { resolve = done; }) } });
  const pending = t.player.open(t.retry);
  t.player.stop(); resolve({ iceServers: [] }); await pending;
  assert.equal(t.peers.length, 0); assert.equal(t.s.peer, null); assert.equal(t.s.negotiating, false);
});

test("failed fresh configuration keeps the slot context and an explicit retry", async () => {
  const t = setup({ api: { mediaConfiguration: async () => { throw Error("configuration unavailable"); } } });
  await t.player.open(t.retry);
  assert.equal(t.peers.length, 0);
  assert.equal(t.s.context.sessionId, "game-1");
  assert.deepEqual(t.s.retry, t.retry);
  assert.equal(t.s.negotiating, false);
  assert.deepEqual(t.shown.problem, { text: "The game could not connect: configuration unavailable", action: "reconnect" });
});

test("a player's peer receives video and audio, sends input unreliably, and binds touch to the stage", async () => {
  const t = setup();
  await t.player.open(t.retry);
  const peer = t.peers[0];
  assert.deepEqual(peer.transceivers, [["video", "recvonly"], ["audio", "recvonly"]]);
  assert.deepEqual([peer.channel.label, peer.channel.options], ["4play-input", { ordered: false, maxRetransmits: 0 }]);
  assert.equal(t.inputs[0].surface, t.ui.surface);
  assert.equal(t.inputs[0].panel, t.ui.touch);
  assert.equal(t.inputs[0].touchCount, "2");
  const [, url, body] = t.calls.find(call => call[0] === "offer");
  assert.equal(url, OFFER);
  assert.deepEqual(body, { seat_id: "seat-1", role: "player", sdp_offer: "offer", player_number: 2 });
  // The player's menu answers keys only once focused, so the game keeps WASD.
  assert.equal(t.overlays[0].surface, t.ui.bar);
  assert.equal(t.overlays[0].panel, t.ui.bar);
});

// A player whose lease renewals answer with reply(): returns the seconds (since the offer)
// at which each was sent. run() advances the clock in the timer's own steps.
async function leased(reply) {
  const sent = [];
  const t = setup({ api: { post: async (url, body, timeout) => { sent.push((t.clock.now - 1000) / 1000); t.calls.push(["post", url, body, timeout]); return reply(sent.length); } } });
  await t.player.open(t.retry);
  const lease = t.intervals.find(interval => interval.ms === 5000);
  const run = async seconds => { for (let n = 0; n < seconds / 5; n++) { t.clock.now += 5000; if (!lease.cleared) await lease.callback(); } };
  return { t, sent, lease, run };
}
const refusal = status => Object.assign(Error("no"), { status });
const held = ({ t, lease }) => Boolean(t.s.input) && !lease.cleared && !t.shown.problem;

test("the input lease is renewed every 20 seconds", async () => {
  const l = await leased(() => ({}));
  await l.run(65);
  assert.deepEqual(l.sent, [20, 40, 60]);
  assert.deepEqual(l.t.calls.at(-1), ["post", "/api/v1/sessions/game-1/player-slots/2/webrtc-input/lease", { seat_id: "seat-1", peer_id: "peer-1" }, 10000]);
  assert.ok(held(l));
});

test("a renewal that fails on the way is retried every 5 seconds and the player notices nothing", async () => {
  for (const error of [new TypeError("Failed to fetch"), refusal(502), refusal(503), refusal(429), refusal(408)]) {
    const l = await leased(count => { if (count > 1 && count < 5) throw error; return {}; });
    await l.run(75);
    assert.deepEqual(l.sent, [20, 40, 45, 50, 55, 75], error.message);
    assert.ok(held(l));
    assert.deepEqual(l.t.shown.notices, []);
  }
});

test("retries stop when the lease has run out, and then the controls are gone", async () => {
  const l = await leased(count => { if (count > 1) throw new TypeError("Failed to fetch"); return {}; });
  await l.run(75);
  assert.ok(held(l), "renewed at 20 s, so good until 80 s");
  await l.run(5);
  assert.equal(l.t.s.input, null); assert.equal(l.lease.cleared, true);
  assert.deepEqual(l.t.shown.problem, { text: play.TROUBLE.controls.text, action: "reconnect" });
  assert.equal(l.sent.at(-1), 80);
});

test("a lease the server refuses drops the controls at once", async () => {
  for (const status of [403, 404, 409]) {
    const l = await leased(() => { throw refusal(status); });
    await l.run(20);
    assert.equal(l.t.s.input, null); assert.equal(l.lease.cleared, true);
    assert.deepEqual(l.sent, [20]);
    assert.equal(l.t.shown.problem.text, play.TROUBLE.controls.text);
  }
});

test("one renewal runs at a time, and a late failure cannot touch the next connection", async () => {
  let fail;
  const l = await leased(() => new Promise((done, reject) => { fail = reject; }));
  l.t.clock.now += 20000;
  const pending = l.lease.callback();
  l.t.clock.now += 5000; await l.lease.callback();
  assert.equal(l.sent.length, 1);
  l.t.player.reconnect(); await flush();
  assert.equal(l.lease.cleared, true);
  fail(refusal(409)); await pending;
  assert.ok(l.t.s.input); assert.equal(l.t.shown.problem, null);
});

test("scheduled renewal fetches fresh config and keeps the player's slot without a reserve", async () => {
  let configurations = 0;
  const t = setup({ api: { mediaConfiguration: async () => { configurations++; return { iceServers: [], credential_renew_after_ms: 2700000 }; } } });
  await t.player.open(t.retry);
  const renewal = t.renewals[0];
  assert.equal(renewal.delay, 2700000);
  const old = t.peers[0];
  renewal.renew();
  await flush();
  assert.equal(configurations, 2); assert.equal(t.peers.length, 2);
  assert.equal(old.connectionState, "closed"); assert.equal(renewal.stopped, true);
  assert.equal(t.s.context.playerNumber, 2);
  assert.deepEqual(kinds(t.calls), ["offer", "offer"]);
  t.player.stop();
  const count = t.peers.length;
  t.renewals.at(-1).renew(); await flush();
  assert.equal(t.peers.length, count);
});

test("spectator renewal keeps its grant and never creates player input", async () => {
  const t = setup();
  await t.player.open({ url: OFFER, role: "spectator", grant: "spectator-grant", seat: "seat-1", title: "Contra" });
  t.renewals[0].renew(); await flush();
  assert.equal(t.inputs.length, 0);
  const offers = t.calls.filter(call => call[0] === "offer");
  assert.equal(offers.length, 2);
  assert.ok(offers.every(([, , body]) => body.role === "spectator" && body.spectator_grant_id === "spectator-grant" && !("player_number" in body)));
  // A spectator's menu answers the arrows from the picture.
  assert.equal(t.overlays.at(-1).surface, t.ui.screen);
});

test("a dropped connection releases the controls and shows Reconnect; reconnect keeps the slot", async () => {
  const t = setup();
  await t.player.open(t.retry);
  const peer = t.peers[0];
  peer.connectionState = "connected"; peer.listeners.connectionstatechange();
  peer.channel.listeners.open();
  assert.equal(t.inputs[0].running, true);
  assert.equal(t.shown.problem, null);
  peer.connectionState = "failed"; peer.listeners.connectionstatechange();
  assert.equal(t.inputs[0].running, false);
  assert.deepEqual(t.shown.problem, { text: play.TROUBLE.lost.text, action: "reconnect" });
  t.player.reconnect(); await flush();
  assert.equal(peer.connectionState, "closed"); assert.equal(t.monitors[0].stopped, true);
  assert.equal(t.s.context.playerNumber, 2);
  assert.equal(t.inputs[1].touchCount, "2");
  assert.deepEqual(kinds(t.calls), ["offer", "offer"], "only signaling: no disconnect or new reservation");
  // The old peer's late events change nothing.
  peer.listeners.track({ track: { kind: "video" } });
  peer.listeners.connectionstatechange();
  assert.equal(t.video.srcObject, null);
  assert.equal(t.shown.problem, null);
});

test("a connection that comes back by itself clears the banner and restores the controls", async () => {
  const t = setup();
  await t.player.open(t.retry);
  const peer = t.peers[0];
  peer.channel.listeners.open();
  peer.connectionState = "disconnected"; peer.listeners.connectionstatechange();
  assert.equal(t.shown.problem.text, play.TROUBLE.interrupted.text);
  assert.equal(t.inputs[0].running, false);
  peer.connectionState = "connected"; peer.listeners.connectionstatechange();
  assert.equal(t.shown.problem, null);
  assert.equal(t.inputs[0].running, true);
  // Nothing is announced until frames really flow, and then only once.
  const report = t.monitors[0].report;
  report({ ...STATS, progressed: false }); assert.deepEqual(t.shown.notices, []);
  report(STATS); report(STATS);
  assert.deepEqual(t.shown.notices, ["The connection is back."]);
});

test("an interruption that becomes a failure says so, and the message names the worst of it", async () => {
  const t = setup();
  await t.player.open(t.retry);
  const peer = t.peers[0], report = t.monitors[0].report;
  peer.channel.listeners.open();
  peer.connectionState = "connected";
  report({ ...STATS, stalled: true, progressed: false });
  peer.connectionState = "disconnected"; peer.listeners.connectionstatechange();
  assert.equal(t.shown.problem.text, play.TROUBLE.interrupted.text);
  peer.iceConnectionState = "failed"; peer.listeners.iceconnectionstatechange();
  assert.equal(t.shown.problem.text, play.TROUBLE.lost.text);
  peer.connectionState = peer.iceConnectionState = "connected"; peer.listeners.connectionstatechange();
  report(STATS);
  assert.equal(t.shown.problem, null);
  assert.deepEqual(t.shown.notices, ["The connection is back."]);
});

test("after Reconnect the game says it is back once picture and controls both work", async () => {
  const t = setup();
  await t.player.open(t.retry);
  assert.equal(t.shown.statuses.at(-1), "Connecting…");
  t.peers[0].connectionState = "failed"; t.peers[0].listeners.connectionstatechange();
  t.player.reconnect(); await flush();
  assert.equal(t.shown.statuses.at(-1), "Reconnecting…");
  const peer = t.peers[1], report = t.monitors[1].report;
  report({ ...STATS, progressed: false });
  peer.connectionState = "connected"; peer.listeners.connectionstatechange();
  report(STATS); assert.deepEqual(t.shown.notices, [], "the controls are not open yet");
  peer.channel.listeners.open(); report(STATS);
  assert.deepEqual(t.shown.notices, ["The connection is back."]);
  // New trouble takes the message away at once.
  peer.connectionState = "disconnected"; peer.listeners.connectionstatechange();
  assert.equal(t.shown.notice, null);
});

test("a reconnect that fails keeps the message for the one that works", async () => {
  let fail = false;
  const t = setup({ api: { mediaConfiguration: async () => { if (fail) throw Error("offline"); return { iceServers: [] }; } } });
  await t.player.open(t.retry);
  t.peers[0].connectionState = "failed"; t.peers[0].listeners.connectionstatechange();
  fail = true; t.player.reconnect(); await flush();
  assert.match(t.shown.problem.text, /could not connect: offline/);
  fail = false; t.player.reconnect(); await flush();
  const peer = t.peers.at(-1); peer.connectionState = "connected"; peer.channel.listeners.open();
  t.monitors.at(-1).report(STATS);
  assert.deepEqual(t.shown.notices, ["The connection is back."]);
});

test("a first connection, a scheduled renewal, Resume and Leave announce nothing", async () => {
  let block = false;
  const t = setup({ attach: () => block ? Promise.reject(Object.assign(Error("blocked"), { name: "NotAllowedError" })) : Promise.resolve() });
  const run = () => { const peer = t.peers.at(-1); peer.connectionState = "connected"; peer.channel.listeners.open(); t.monitors.at(-1).report(STATS); };
  await t.player.open(t.retry); run();
  t.renewals[0].renew(); await flush(); run();
  block = true; t.peers.at(-1).listeners.track({ track: { kind: "video", stop() {} } }); await flush();
  assert.equal(t.shown.problem.text, play.TROUBLE.blocked.text);
  t.player.resume(); await flush(); run();
  t.peers.at(-1).connectionState = "failed"; t.peers.at(-1).listeners.connectionstatechange();
  await t.player.leave();
  assert.deepEqual(t.shown.notices, []);
  assert.equal(t.s.had, null, "the next game starts clean");
});

test("sound that stops shows its own banner and says when it is back", async () => {
  const t = setup();
  await t.player.open({ url: OFFER, role: "spectator", grant: "grant-1", seat: "seat-1", title: "Contra" });
  t.peers[0].connectionState = "connected";
  const report = t.monitors[0].report;
  report({ ...STATS, silent: true });
  assert.deepEqual(t.shown.problem, { text: play.TROUBLE.silent.text, action: "reconnect" });
  report(STATS);
  assert.equal(t.shown.problem, null);
  assert.deepEqual(t.shown.notices, ["The sound is back."]);
});

test("credential renewal waits while a join or an offer is in progress", async () => {
  const t = setup();
  await t.player.open(t.retry);
  const renewal = t.renewals[0];
  t.s.joining = true;
  assert.equal(renewal.renew(), false, "a busy renewal asks to be tried again");
  t.s.joining = false; t.s.negotiating = true;
  assert.equal(renewal.renew(), false);
  t.s.negotiating = false;
  await flush();
  assert.equal(t.peers.length, 1); assert.deepEqual(kinds(t.calls), ["offer"]);
});

test("ICE trouble shows the banner, and a recovered connection clears it", async () => {
  const t = setup();
  await t.player.open(t.retry);
  const peer = t.peers[0];
  peer.iceConnectionState = "failed"; peer.listeners.iceconnectionstatechange();
  assert.equal(t.shown.problem.text, play.TROUBLE.lost.text);
  peer.connectionState = "connected"; peer.iceConnectionState = "connected"; peer.listeners.iceconnectionstatechange();
  assert.equal(t.shown.problem, null);
  assert.equal(t.inputs[0].running, true);
});

test("a stalled picture shows the banner until frames come back", async () => {
  const t = setup();
  await t.player.open(t.retry);
  const report = t.monitors[0].report;
  report({ stalled: true, fps: 0, frames: 0, dropped: 0, lost: 0, jitterMs: 0, rttMs: null });
  assert.equal(t.shown.problem.text, play.TROUBLE.stalled.text);
  assert.match(t.shown.stats.at(-1), /^stalled/);
  report({ stalled: false, fps: 60, frames: 9, dropped: 0, lost: 0, jitterMs: 0, rttMs: 4 });
  assert.equal(t.shown.problem, null);
});

test("audio-first delivery refreshes the picture with both tracks; blocked autoplay offers Resume", async () => {
  let block = true;
  const t = setup({ attach: () => block ? Promise.reject(Object.assign(Error("blocked"), { name: "NotAllowedError" })) : Promise.resolve() });
  await t.player.open(t.retry);
  const audio = { kind: "audio", stop() { this.stopped = true; } }, video = { kind: "video", stop() { this.stopped = true; } };
  t.peers[0].listeners.track({ track: audio });
  const first = t.video.srcObject;
  t.peers[0].listeners.track({ track: video });
  assert.notEqual(t.video.srcObject, first);
  assert.deepEqual(t.video.srcObject.getTracks(), [audio, video]);
  await flush();
  assert.deepEqual(t.shown.problem, { text: play.TROUBLE.blocked.text, action: "resume" });
  block = false;
  t.player.resume(); await flush();
  assert.equal(t.shown.problem, null);
  t.player.stop();
  assert.equal(audio.stopped, true); assert.equal(video.stopped, true);
  const played = t.video.played;
  t.player.resume(); await flush();
  assert.equal(t.video.played, played, "nothing to resume after stop");
});

test("an AbortError from a replaced attachment is not trouble", async () => {
  const t = setup({ attach: () => Promise.reject(Object.assign(Error("replaced"), { name: "AbortError" })) });
  await t.player.open(t.retry);
  t.peers[0].listeners.track({ track: { kind: "video", stop() {} } });
  await flush();
  assert.equal(t.shown.problem, null);
});

test("a failed offer keeps leave and retry but lets go of media and input", async () => {
  const t = setup({ api: { offer: async () => { throw Error("publisher unavailable"); } } });
  await t.player.open(t.retry);
  assert.equal(t.s.peer, null); assert.equal(t.video.srcObject, null);
  assert.equal(t.s.context.sessionId, "game-1");
  assert.ok(t.s.retry);
  assert.equal(t.monitors[0].stopped, true);
  assert.deepEqual(t.shown.problem, { text: "The game could not connect: publisher unavailable", action: "reconnect" });
});

test("stop during signaling ignores the late answer and prevents concurrent offers", async () => {
  let resolve;
  const t = setup({ api: { offer: () => new Promise(done => { resolve = done; }) } });
  const pending = t.player.open(t.retry);
  for (let n = 0; n < 100 && !resolve; n++) await Promise.resolve();
  assert.ok(resolve, "open never reached signaling");
  await t.player.open(t.retry);
  assert.equal(t.peers.length, 1);
  t.player.stop(); resolve({ sdp_answer: "late" }); await pending;
  assert.equal(t.s.peer, null); assert.equal(t.s.retry, null);
  assert.equal(t.s.negotiating, false);
  assert.equal(t.peers[0].remote, undefined);
});

test("an unknown offer path or a browser without WebRTC never opens a peer", async () => {
  const t = setup();
  await t.player.open({ ...t.retry, url: "https://elsewhere.example/api/v1/sessions/x/webrtc/offer" });
  assert.equal(t.peers.length, 0);
  assert.equal(t.shown.problem.text, "This game has no browser player.");
  const u = setup({ env: { RTCPeerConnection: undefined } });
  await u.player.open(u.retry);
  assert.equal(u.peers.length, 0);
  assert.match(u.shown.problem.text, /cannot show games/);
});

// ---- Start, Join and Watch -----------------------------------------------------------------

test("Play starts a session for this seat, waits for its media, then opens it as player 1", async () => {
  const t = setup();
  await t.player.play({ id: "contra" }, "Contra");
  assert.equal(t.shown.hidden, false); assert.equal(t.shown.title, "Contra");
  assert.deepEqual(t.calls[0], ["start", "contra", "seat-1", "198.51.100.7"]);
  assert.deepEqual(kinds(t.calls), ["start", "wait", "offer"]);
  assert.equal(t.s.context.playerNumber, 1);
  assert.equal(t.s.context.role, "player");
  assert.equal(t.s.retry.title, "Contra");
  assert.equal(t.s.launch, null);
  assert.equal(t.history.pushes.length, 1);
  assert.deepEqual(t.shown.statuses.slice(0, 2), ["Starting Contra…", "Getting the screen and controls ready…"]);
  assert.equal(t.player.active(), true);
});

test("a second Play while one is starting or running does nothing", async () => {
  const t = setup();
  const first = t.player.play({ id: "contra" }, "Contra");
  await t.player.play({ id: "dkong" }, "Donkey Kong");
  await first;
  await t.player.play({ id: "dkong" }, "Donkey Kong");
  assert.equal(t.calls.filter(call => call[0] === "start").length, 1);
});

test("a game that fails to start says why, and Leave gives the slot back", async () => {
  const t = setup({ api: { waitForSession: async () => { throw Error("The game could not start. Please choose another game."); } } });
  await t.player.play({ id: "contra" }, "Contra");
  assert.deepEqual(t.shown.problem, { text: "The game could not start. Please choose another game.", action: null });
  assert.equal(t.peers.length, 0);
  assert.equal(t.player.active(), true);
  await t.player.leave();
  assert.deepEqual(t.calls.at(-1), ["release", "game-1", 1, "seat-1"]);
  assert.equal(t.shown.hidden, true); assert.equal(t.player.active(), false);
  assert.equal(t.exits(), 1); assert.equal(t.history.backs, 1);
});

test("a refused start claims nothing, and Leave just goes back", async () => {
  const t = setup({ api: { startGame: async () => { throw Error("No runtime host is free."); } } });
  await t.player.play({ id: "contra" }, "Contra");
  assert.equal(t.shown.problem.text, "No runtime host is free.");
  await t.player.leave();
  assert.deepEqual(kinds(t.calls), []);
  assert.equal(t.shown.hidden, true);
});

test("Leave while the start request is on its way gives the new slot straight back", async () => {
  let resolve;
  const t = setup({ api: { startGame: () => new Promise(done => { resolve = done; }) } });
  const pending = t.player.play({ id: "contra" }, "Contra");
  await t.player.leave();
  assert.equal(t.shown.hidden, true);
  resolve(t.session()); await pending; await flush();
  assert.deepEqual(kinds(t.calls), ["release"]);
  assert.equal(t.peers.length, 0);
  assert.equal(t.player.active(), false);
});

test("Leave while the game warms up releases the slot once and stops waiting", async () => {
  let waits = 0;
  const t = setup({ api: { waitForSession: async (initial, pause) => { for (;;) { waits++; await pause(500); } } } });
  const pending = t.player.play({ id: "contra" }, "Contra");
  await flush();
  await t.player.leave();
  await pending; await flush();
  assert.deepEqual(kinds(t.calls), ["start", "release"]);
  const seen = waits; await flush();
  assert.equal(waits, seen, "the wait ends once Leave cancels it");
  assert.equal(t.peers.length, 0);
});

test("Join reserves then connects the chosen slot; Rejoin connects without reserving", async () => {
  const t = setup();
  await t.player.join(t.session(), 2, false, "Contra");
  assert.deepEqual(t.calls.slice(0, 2), [["reserve", "game-1", 2, "seat-1"], ["connect", "game-1", 2, "seat-1"]]);
  assert.equal(t.s.context.playerNumber, 2);
  const u = setup();
  await u.player.join(u.session(), 3, true, "Contra");
  assert.deepEqual(kinds(u.calls), ["connect", "wait", "offer"]);
  assert.equal(u.s.context.playerNumber, 3);
});

test("a reservation that cannot connect is let go at once", async () => {
  const t = setup({ api: { connectPlayerSlot: async () => { throw Error("Slot taken"); } } });
  await t.player.join(t.session(), 2, false, "Contra");
  assert.deepEqual(kinds(t.calls), ["reserve", "disconnect"]);
  assert.equal(t.shown.problem.text, "Slot taken");
  await t.player.leave();
  assert.deepEqual(kinds(t.calls), ["reserve", "disconnect"], "nothing left to give back");
  const u = setup({ api: { connectPlayerSlot: async () => { throw Error("Gone"); } } });
  await u.player.join(u.session(), 2, true, "Contra");
  assert.deepEqual(kinds(u.calls), [], "a rejoin never disconnects a slot it did not reserve");
});

test("Watch takes a spectator grant and opens view-only media", async () => {
  const t = setup();
  const session = { ...t.session(), player_slots: [{ player_number: 2, state: "open" }] };
  await t.player.watch(session, "Contra");
  assert.deepEqual(t.calls[0], ["spectate", "game-1", "seat-1", "198.51.100.7"]);
  assert.equal(t.inputs.length, 0);
  assert.equal(t.s.context.role, "spectator"); assert.equal(t.s.context.grantId, "grant-1");
  const [, , body] = t.calls.find(call => call[0] === "offer");
  assert.deepEqual(body, { seat_id: "seat-1", role: "spectator", sdp_offer: "offer", spectator_grant_id: "grant-1" });
  assert.deepEqual(t.shown.slots.at(-1), { list: [{ player: 2, label: "Join P2" }], busy: false, message: "Choose a seat to join." });
  assert.ok(t.intervals.some(interval => interval.ms === 5000), "seats refresh while watching");
});

test("a grant with no browser media is given back on Leave", async () => {
  const t = setup({ api: { spectate: async () => ({ id: "grant-9" }) } });
  await t.player.watch(t.session(), "Contra");
  assert.equal(t.shown.problem.text, "Watching is not ready for this game.");
  await t.player.leave();
  assert.deepEqual(t.calls.at(-1), ["releaseGrant", "game-1", "grant-9", "seat-1"]);
});

// ---- Watching to playing ---------------------------------------------------------------------

test("a spectator joins directly: input only after the slot is owned, then the old grant goes", async () => {
  const t = setup();
  await t.player.open({ url: OFFER, role: "spectator", grant: "old-grant", seat: "seat-1", title: "Contra" });
  assert.equal(t.inputs.length, 0);
  const spectatorPeer = t.peers[0];
  t.api.reservePlayerSlot = async (...args) => { t.calls.push(["reserve", ...args]); assert.equal(t.inputs.length, 0); };
  t.api.connectPlayerSlot = async (...args) => {
    t.calls.push(["connect", ...args]); assert.equal(t.inputs.length, 0);
    return { ...t.session(), runtime_profile: { buttons_per_player: 6 } };
  };
  await t.player.joinFromWatch(2);
  assert.equal(t.s.context.role, "player");
  assert.equal(t.s.context.seatId, "seat-1");
  assert.equal(t.inputs.length, 1); assert.equal(spectatorPeer.connectionState, "closed");
  assert.equal(t.inputs[0].touchCount, "6");
  assert.deepEqual(t.calls.filter(call => call[0] !== "offer"),
    [["reserve", "game-1", 2, "seat-1"], ["connect", "game-1", 2, "seat-1"], ["releaseGrant", "game-1", "old-grant", "seat-1"]]);
  const [, , body] = t.calls.filter(call => call[0] === "offer").at(-1);
  assert.equal(body.role, "player"); assert.equal(body.spectator_grant_id, "old-grant"); assert.equal(body.seat_id, "seat-1");
  assert.equal(t.s.context.grantId, undefined, "the released grant is forgotten");
  assert.equal(t.s.retry.grant, undefined);
  assert.equal(t.s.retry.title, "Contra");
  assert.equal(t.s.joining, false);
});

test("a refused reservation keeps the spectator watching", async () => {
  const t = setup();
  await t.player.open({ url: OFFER, role: "spectator", grant: "g", seat: "seat-1", title: "Contra" });
  const peer = t.peers[0];
  t.api.reservePlayerSlot = async () => { throw Error("slot taken"); };
  await t.player.joinFromWatch(2);
  assert.equal(t.s.peer, peer); assert.notEqual(peer.connectionState, "closed");
  assert.equal(t.inputs.length, 0); assert.equal(t.s.joining, false);
  assert.ok(t.shown.slots.some(entry => /Could not join: slot taken/.test(entry.message || "")));
});

test("a player cannot use joinFromWatch", async () => {
  const t = setup();
  await t.player.open(t.retry);
  await t.player.joinFromWatch(3);
  assert.deepEqual(kinds(t.calls), ["offer"]);
  assert.equal(t.s.joining, false);
  assert.ok(!t.shown.slots.some(entry => entry.busy), "a player's screen never starts a join");
});

// ---- Leaving -------------------------------------------------------------------------------

test("Leave releases the player slot rather than keeping a disconnected reservation", async () => {
  const t = setup();
  await t.player.open(t.retry);
  t.api.releasePlayerSlot = async (...args) => { assert.equal(t.peers[0].connectionState, "closed"); t.calls.push(["release", ...args]); };
  t.api.disconnectPlayerSlot = () => assert.fail("a deliberate Leave releases, never disconnects");
  await t.player.leave();
  assert.deepEqual(t.calls.at(-1), ["release", "game-1", 2, "seat-1"]);
  assert.equal(t.shown.hidden, true); assert.equal(t.s.exiting, false);
  assert.equal(t.s.context, null);
  assert.equal(t.exits(), 1);
});

test("a spectator's Leave releases only its grant; a failed player Leave can be retried", async () => {
  const t = setup();
  await t.player.open({ url: OFFER, role: "spectator", grant: "viewer-grant", seat: "seat-1", title: "Contra" });
  await t.player.leave();
  assert.deepEqual(t.calls.filter(call => call[0] !== "offer"), [["releaseGrant", "game-1", "viewer-grant", "seat-1"]]);
  assert.equal(t.shown.hidden, true);
  await t.player.open(t.retry);
  const context = t.s.context;
  t.api.releasePlayerSlot = async () => { throw Error("offline"); };
  await t.player.leave();
  assert.equal(t.s.context, context); assert.equal(t.s.peer, null);
  assert.match(t.shown.problem.text, /Leaving did not finish: offline/);
  t.api.releasePlayerSlot = async () => {};
  await t.player.leave();
  assert.equal(t.shown.hidden, true); assert.equal(t.s.context, null);
});

test("a player who joined from watching gives back both the slot and any grant still held", async () => {
  const t = setup();
  await t.player.open({ ...t.retry, grant: "g-2" });
  await t.player.leave();
  assert.deepEqual(t.calls.filter(call => call[0] !== "offer"), [["release", "game-1", 2, "seat-1"], ["releaseGrant", "game-1", "g-2", "seat-1"]]);
});

test("pagehide sends keepalive releases for whatever this seat holds", async () => {
  const t = setup();
  await t.player.open({ ...t.retry, grant: "g-3" });
  t.player.pagehide();
  assert.deepEqual(t.calls.filter(call => call[0] === "keepalive"), [
    ["keepalive", "/api/v1/sessions/game-1/player-slots/2/release", "POST", "seat-1"],
    ["keepalive", "/api/v1/sessions/game-1/spectators/g-3", "DELETE", "seat-1"],
  ]);
  assert.equal(t.s.peer, null);
  const u = setup({ api: { waitForSession: () => new Promise(() => {}) } });
  u.player.play({ id: "contra" }, "Contra");
  await flush();
  u.player.pagehide();
  assert.deepEqual(u.calls.filter(call => call[0] === "keepalive"), [["keepalive", "/api/v1/sessions/game-1/player-slots/1/release", "POST", "seat-1"]],
    "a slot claimed while the game warms up is released too");
});

// ---- History and the menu ---------------------------------------------------------------------

test("entering a game adds one history entry across renewals and reconnects", async () => {
  const t = setup();
  await t.player.open(t.retry);
  assert.deepEqual(t.history.pushes, [{ fourplayPlayer: true }]);
  assert.equal(t.s.history, true);
  await t.player.open(t.retry);
  t.player.reconnect(); await flush();
  assert.equal(t.history.pushes.length, 1, "renewal must not stack back-button entries");
});

test("Leave consumes its history entry exactly once", async () => {
  const t = setup();
  await t.player.open(t.retry);
  await t.player.leave();
  assert.equal(t.history.backs, 1); assert.equal(t.s.history, false);
});

test("a back-navigation leave does not navigate back a second time", async () => {
  const t = setup();
  await t.player.open(t.retry);
  await t.player.leave(true);
  assert.equal(t.history.backs, 0, "the browser already left the entry");
  assert.equal(t.shown.hidden, true);
});

test("a failed leave keeps the history entry for a retry", async () => {
  const t = setup({ api: { releasePlayerSlot: async () => { throw Error("offline"); } } });
  await t.player.open(t.retry);
  await t.player.leave();
  assert.equal(t.history.backs, 0); assert.equal(t.s.history, true);
});

test("the menu wakes on demand and focuses its first button for a gamepad player", async () => {
  const t = setup();
  await t.player.open(t.retry);
  t.player.wake();
  assert.equal(t.overlays[0].shown, 1);
  t.player.menu();
  assert.equal(t.overlays[0].shown, 2);
  assert.equal(t.firstButton.focused, 1);
  t.player.release();
  assert.equal(t.inputs[0].released, 1);
  t.player.stop();
  assert.equal(t.overlays[0].running, false, "the menu stops with the media");
});

// ---- The page wires the controller in ----------------------------------------------------------

const source = require("fs").readFileSync("control-plane/server/static/play/app.js", "utf8");

test("while a game runs the arcade's own input, attract and refresh stand aside", () => {
  assert.match(source, /root\.addEventListener\("keydown", event => \{\r?\n    if \(player\?\.active\(\)\) return;/);
  assert.match(source, /function pollPads\(\) \{\r?\n    const fresh = pads\.fresh\(\);\r?\n    if \(padsDialog\?\.open\)[^\n]*return; \}\r?\n    \/\/ In a game the gamepad is the game's; only the menu chord is the page's\.\r?\n    if \(player\?\.active\(\)\) \{/);
  assert.match(source, /reducedMotion \|\| player\?\.active\(\)\) return;/);
  assert.match(source, /!anyDialogOpen\(\) && !player\?\.active\(\)\) load\(\);/);
});

test("the page wires Leave, Escape, back navigation, pagehide and the banner's buttons", () => {
  assert.match(source, /\$\("#play-leave"\)\.addEventListener\("click", \(\) => controller\.leave\(\)\);/);
  assert.match(source, /\$\("#play-problem-leave"\)\.addEventListener\("click", \(\) => controller\.leave\(\)\);/);
  assert.match(source, /Input\.bindEscape\(screen, \(\) => controller\.leave\(\), \(\) => controller\.release\(\)\);/);
  assert.match(source, /addEventListener\("popstate", \(\) => \{ if \(controller\.state\.history\) controller\.leave\(true\); \}\);/);
  assert.match(source, /addEventListener\("pagehide", \(\) => controller\.pagehide\(\)\);/);
  assert.match(source, /dataset\.action === "reconnect"\) controller\.reconnect\(\);\s*else if \(problemAction\.dataset\.action === "resume"\) controller\.resume\(\);/);
  // Taps on the touch controls are the game's, not the menu's.
  assert.match(source, /if \(!ui\.touch\.contains\(event\.target\)\) controller\.wake\(\);/);
  assert.match(source, /get\("debug"\) === "1"\) document\.body\.classList\.add\("debug"\)/);
});

test("Play picks Join when a seat is waiting, Start otherwise; Watch takes the first live session", () => {
  const body = source.slice(source.indexOf("function playGame("), source.indexOf("// ---- Loading"));
  assert.match(body, /if \(!game \|\| !player \|\| player\.active\(\)\) return;/);
  assert.match(body, /const choice = joinChoice\(live, state\.seat\?\.seat_id\);\s*if \(choice\) player\.join\(choice\.session, choice\.player, choice\.rejoin, title\);\s*else player\.play\(game, title\);/);
  assert.match(body, /const session = game && liveFor\(game\.id\)\[0\];/);
});

test("the seat comes from the bootstrap and a ?game= link opens that game's card once", () => {
  assert.match(source, /seat: \(\) => \(\{ seatId: state\.seat\?\.seat_id, destination: state\.seat\?\.destination_address \}\)/);
  assert.match(source, /if \(first && launch\.game && state\.byId\.has\(launch\.game\)\) \{/);
});

test("the stylesheet hides the arcade behind the play screen and keeps the menu out of the way", () => {
  const css = require("fs").readFileSync("control-plane/server/static/play/styles.css", "utf8");
  assert.match(css, /body\.playing > \.stage, body\.playing > header, body\.playing > main, body\.playing > \.notice \{ display: none !important; \}/);
  assert.match(css, /\.player\[hidden\] \{ display: none; \}/);
  assert.match(css, /\.play-bar \{[^}]*opacity: 0;[^}]*pointer-events: none;/);
  assert.match(css, /\.play-bar\.is-visible \{ opacity: 1; transform: none; pointer-events: auto; \}/);
  assert.match(css, /\.play-stats \{ display: none; \}/);
  assert.match(css, /\.play-stage video \{[^}]*image-rendering: pixelated;/);
  assert.match(css, /body\.debug \.play-stats \{/);
  assert.match(css, /@media \(orientation: portrait\) and \(pointer: coarse\) \{\r?\n  body\.playing \.play-rotate \{/);
  assert.match(css, /\.player \.touch-controls \{[^}]*pointer-events: none;/);
  assert.match(css, /\.player \.touch-stick-zone \{[^}]*pointer-events: auto;/);
});

test("the controller test view lights what the game receives", () => {
  const { readPad } = require("../control-plane/server/static/play/input.js");
  const lit = (pressed, axes = [0, 0]) => {
    const state = readPad({ axes, buttons: Array.from({ length: 17 }, (_, at) => ({ pressed: pressed.includes(at) })) });
    return play.PAD_LIGHTS.filter(([, on]) => on(state)).map(([label]) => label);
  };
  assert.deepEqual(lit([0, 5, 8, 9]), ["1", "6", "Coin", "Start"]);
  assert.deepEqual(lit([12, 14]), ["Left", "Up"]);
  assert.deepEqual(lit([], [0.8, 0.8]), ["Right", "Down"]);
  assert.deepEqual(lit([6, 7, 16]), [], "the menu buttons never reach the game");
  assert.deepEqual(play.PAD_LIGHTS.filter(([, on]) => on(readPad(undefined))), []);
  assert.deepEqual(play.padLabels(["A", "B", "A"]), ["A #1", "B", "A #2"]);
  assert.match(play.padsHelp(0, 0, false), /No controller found/);
  assert.match(play.padsHelp(0, 1, false), /does not recognise/);
  assert.match(play.padsHelp(2, 0, true), /switch/);
});
