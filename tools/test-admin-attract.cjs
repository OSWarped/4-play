const assert = require("node:assert/strict");
const { test } = require("node:test");
const Attract = require("../control-plane/server/static/admin/attract.js");
const fs = require("node:fs");
const vm = require("node:vm");

test("blank times keep the server setting; ranges match the server", () => {
  assert.deepEqual(Attract.payload({ idle: "", slide: " ", chooseGames: false, gameIds: ["tmnt"] }),
    { idle_seconds: null, slide_seconds: null, transition: null, transition_ms: null, easing: null, order: null, game_ids: null, seat_priorities: null });
  assert.deepEqual(Attract.payload({ idle: "0", slide: "3", transition: "cut", transitionMs: "250", easing: "linear", order: "shuffle", chooseGames: false, gameIds: [] }),
    { idle_seconds: 0, slide_seconds: 3, transition: "cut", transition_ms: 250, easing: "linear", order: "shuffle", game_ids: null, seat_priorities: null });
  assert.deepEqual(Attract.payload({ idle: "3600", slide: "300", chooseGames: false, gameIds: [] }).idle_seconds, 3600);
  for (const idle of ["4", "3601", "-1", "1.5", "soon"]) {
    assert.throws(() => Attract.payload({ idle, slide: "", chooseGames: false, gameIds: [] }), /Idle time must be 0 \(off\) or 5 to 3600/);
  }
  for (const slide of ["0", "2", "301", "7.5"]) {
    assert.throws(() => Attract.payload({ idle: "", slide, chooseGames: false, gameIds: [] }), /Slide time must be 3 to 300/);
  }
});

test("the transition is rise, fade, cut, or the server setting", () => {
  const transition = (value) => Attract.payload({ idle: "", slide: "", transition: value, chooseGames: false, gameIds: [] }).transition;
  assert.equal(transition("rise"), "rise");
  assert.equal(transition("fade"), "fade");
  assert.equal(transition("cut"), "cut");
  assert.equal(transition(""), null);
  assert.equal(transition("wipe"), null);
  assert.equal(Attract.payload({ idle: "", slide: "", chooseGames: false, gameIds: [] }).transition, null);
});

test("the transition length is 100 to 3000 milliseconds, or the server setting", () => {
  const length = (transitionMs) => Attract.payload({ idle: "", slide: "", transitionMs, chooseGames: false, gameIds: [] }).transition_ms;
  assert.equal(length(""), null);
  assert.equal(length("100"), 100);
  assert.equal(length(" 3000 "), 3000);
  for (const value of ["0", "99", "3001", "1.5", "slow"]) {
    assert.throws(() => length(value), /Transition length must be 100 to 3000 milliseconds/);
  }
});

test("the easing is a CSS keyword, or the server setting", () => {
  const easing = (value) => Attract.payload({ idle: "", slide: "", easing: value, chooseGames: false, gameIds: [] }).easing;
  for (const value of ["ease", "ease-in", "ease-out", "ease-in-out", "linear"]) assert.equal(easing(value), value);
  for (const value of ["", "bounce", "cubic-bezier(0, 0, 1, 1)"]) assert.equal(easing(value), null);
});

test("the slide order is library, alphabetical, shuffle, or the server setting", () => {
  const order = (value) => Attract.payload({ idle: "", slide: "", order: value, chooseGames: false, gameIds: [] }).order;
  for (const value of ["library", "alphabetical", "shuffle"]) assert.equal(order(value), value);
  for (const value of ["", "random", "Shuffle"]) assert.equal(order(value), null);
});

test("seat names are normalized and must be valid and unique", () => {
  assert.equal(Attract.seatName(" Lobby-2 "), "lobby-2");
  for (const bad of ["", "-lobby", "lobby-", "the lobby", "the_lobby", "a".repeat(33)]) {
    assert.throws(() => Attract.seatName(bad), /Seat names are 1 to 32/, bad);
  }
  const seats = Attract.addSeat([], "lobby");
  assert.deepEqual(seats, [{ name: "lobby", games: [] }]);
  assert.throws(() => Attract.addSeat(seats, "LOBBY"), /already a seat named lobby/);
});

test("a game added to a seat goes after its others", () => {
  let seats = Attract.addSeat([], "lobby");
  seats = Attract.addSeatGame(seats, 0, "tmnt");
  seats = Attract.addSeatGame(seats, 0, "aliens");
  seats = Attract.addSeatGame(seats, 0, "tmnt");
  assert.deepEqual(seats[0].games, [{ id: "tmnt", priority: "1" }, { id: "aliens", priority: "2" }]);
  seats[0].games[1].priority = "999";
  assert.equal(Attract.addSeatGame(seats, 0, "simpsons")[0].games[2].priority, "999");
  assert.deepEqual(Attract.addSeatGame(seats, 0, ""), seats);
});

test("seat priorities round trip and are validated before saving", () => {
  const loaded = Attract.seatsFromSettings({ bar: { tmnt: 3, aliens: 1 }, lobby: { simpsons: 2 } });
  assert.deepEqual(loaded, [
    { name: "bar", games: [{ id: "aliens", priority: "1" }, { id: "tmnt", priority: "3" }] },
    { name: "lobby", games: [{ id: "simpsons", priority: "2" }] },
  ]);
  assert.deepEqual(Attract.seatPayload(loaded), { bar: { aliens: 1, tmnt: 3 }, lobby: { simpsons: 2 } });
  assert.equal(Attract.seatPayload([]), null);
  assert.deepEqual(Attract.seatsFromSettings(null), []);
  assert.deepEqual(Attract.seatsFromSettings(["lobby"]), []);
  const names = (id) => ({ tmnt: "TMNT" })[id] || id;
  assert.throws(() => Attract.seatPayload([{ name: "lobby", games: [] }]), /Give seat lobby at least one game/);
  assert.throws(() => Attract.seatPayload([{ name: "lobby", games: [{ id: "tmnt", priority: "" }] }], names),
    /Give TMNT a priority at lobby/);
  for (const priority of ["0", "1000", "1.5", "first"]) {
    assert.throws(() => Attract.seatPayload([{ name: "lobby", games: [{ id: "tmnt", priority }] }], names),
      /Priority for TMNT at lobby must be 1 to 999\./, priority);
  }
});

test("choosing games sends them in order and requires at least one", () => {
  assert.deepEqual(Attract.payload({ idle: "", slide: "", chooseGames: true, gameIds: ["simpsons", "tmnt"] }).game_ids,
    ["simpsons", "tmnt"]);
  assert.throws(() => Attract.payload({ idle: "", slide: "", chooseGames: true, gameIds: [] }), /at least one game/);
});

test("moving a game stays inside the list", () => {
  assert.deepEqual(Attract.move(["a", "b", "c"], 2, -1), ["a", "c", "b"]);
  assert.deepEqual(Attract.move(["a", "b", "c"], 0, 1), ["b", "a", "c"]);
  assert.deepEqual(Attract.move(["a", "b"], 0, -1), ["a", "b"]);
  assert.deepEqual(Attract.move(["a", "b"], 1, 1), ["a", "b"]);
});

function element() {
  const listeners = {};
  return {
    value: "", checked: false, hidden: false, disabled: false, textContent: "", className: "",
    dataset: {}, children: [], listeners,
    addEventListener(type, listener) { (listeners[type] ||= []).push(listener); },
    replaceChildren(...children) { this.children = children; },
    append(...children) { this.children.push(...children); },
    setAttribute() {}, focus() {}, querySelector: () => null,
  };
}
const fire = (target, type, event = {}) =>
  Promise.all((target.listeners[type] || []).map((listener) => listener({ target, preventDefault() {}, ...event })));

function mountPanel(responses) {
  global.document = { createElement: element };
  global.Option = function Option(text, value) { return { text, value }; };
  const ids = ["attract-idle", "attract-slide", "attract-transition", "attract-transition-ms", "attract-easing", "attract-order", "attract-seat-list", "attract-seat-name", "attract-add-seat", "attract-choose-games", "attract-game-picker", "attract-games",
    "attract-game-choice", "attract-add-game", "attract-result"];
  const parts = Object.fromEntries(ids.map((id) => [id, element()]));
  const save = element();
  const form = { ...element(), querySelector: (selector) => selector === 'button[type="submit"]' ? save : parts[selector.slice(1)] };
  const panel = { querySelector: () => form };
  const calls = [];
  const games = [{ id: "tmnt", display_name: "TMNT" }, { id: "simpsons", display_name: "The Simpsons" }];
  const binding = Attract.bind({
    panel, games: () => games,
    request: async (method, path, body) => {
      calls.push({ method, path, body });
      const next = responses.shift();
      if (next instanceof Error) throw next;
      return next;
    },
  });
  return { binding, form, parts, calls };
}

test("the panel shows saved settings and saves edits", async () => {
  const saved = { idle_seconds: 30, slide_seconds: 12, transition: "fade", transition_ms: 1200, easing: "ease-in", order: "alphabetical", game_ids: ["tmnt"],
    seat_priorities: { lobby: { tmnt: 1, simpsons: 4 } } };
  const { binding, form, parts, calls } = mountPanel([
    { idle_seconds: 30, slide_seconds: null, transition: "fade", transition_ms: 1200, easing: "ease-in", order: "alphabetical", game_ids: ["tmnt"],
      seat_priorities: { lobby: { simpsons: 4, tmnt: 1 } } }, saved,
  ]);
  await binding.load();
  assert.equal(parts["attract-idle"].value, 30);
  assert.equal(parts["attract-slide"].value, "");
  assert.equal(parts["attract-transition"].value, "fade");
  assert.equal(parts["attract-transition-ms"].value, 1200);
  assert.equal(parts["attract-easing"].value, "ease-in");
  assert.equal(parts["attract-order"].value, "alphabetical");
  assert.equal(parts["attract-seat-list"].children.length, 1);
  assert.equal(parts["attract-choose-games"].checked, true);
  assert.equal(parts["attract-game-picker"].hidden, false);
  assert.equal(parts["attract-games"].children.length, 1);
  assert.deepEqual(parts["attract-game-choice"].children.map((option) => option.value), ["simpsons"]);

  parts["attract-slide"].value = "12";
  await fire(form, "input", { target: parts["attract-slide"] });
  await binding.load();
  assert.equal(calls.length, 1, "a refresh must not discard unsaved edits");

  await fire(form, "submit");
  assert.deepEqual(calls[1], { method: "PUT", path: "/api/v1/attract", body: saved });
  assert.match(parts["attract-result"].textContent, /Saved/);
});

test("the panel reports invalid input without saving, and shows server errors", async () => {
  const { binding, form, parts, calls } = mountPanel([{ idle_seconds: null, slide_seconds: null, game_ids: null },
    new Error("unknown game IDs: removed")]);
  await binding.load();
  assert.equal(parts["attract-game-picker"].hidden, true);
  assert.equal(parts["attract-transition"].value, "");
  assert.equal(parts["attract-transition-ms"].value, "");
  assert.equal(parts["attract-easing"].value, "");
  assert.equal(parts["attract-order"].value, "");
  assert.equal(parts["attract-seat-list"].children.length, 0);
  parts["attract-slide"].value = "2";
  await fire(form, "submit");
  assert.equal(calls.length, 1);
  assert.match(parts["attract-result"].textContent, /Slide time/);
  assert.match(parts["attract-result"].className, /bad/);

  parts["attract-slide"].value = "";
  await fire(form, "submit");
  assert.equal(calls[1].method, "PUT");
  assert.match(parts["attract-result"].textContent, /unknown game IDs: removed/);
});

test("the game editor sends an attract priority, and leaves it out when blank", () => {
  const source = fs.readFileSync(require.resolve("../control-plane/server/static/admin/app.js"), "utf8");
  const start = source.indexOf("function metadataFromForm(");
  const body = source.slice(start, source.indexOf("\nfunction ", start + 1));
  const read = (fields) => {
    const context = vm.createContext({
      FormData: function FormData(form) { return { get: (name) => form[name] ?? null }; },
      playerSlotsFromForm: () => [],
      String, Number,
    });
    vm.runInContext(body, context);
    return JSON.parse(JSON.stringify(context.metadataFromForm(fields)));
  };
  assert.equal(read({ sort_title: "TMNT", attract_priority: "2" }).attract_priority, 2);
  assert.equal("attract_priority" in read({ sort_title: "TMNT", attract_priority: " " }), false);
  assert.match(source, /metadataInput\("Attract priority", "attract_priority", metadata\.attract_priority, "number"/);
});
