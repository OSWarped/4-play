const assert = require("node:assert/strict");
const fs = require("node:fs");
const test = require("node:test");
const vm = require("node:vm");

const play = require("../control-plane/server/static/play/app.js");
const read = path => fs.readFileSync(require.resolve(`../control-plane/server/static/${path}`), "utf8").replace(/\r\n/g, "\n");

function game(id, { genre, players, maxPlayers, buttons, year, title, maker, description } = {}) {
  return {
    id, display_name: title || id,
    metadata: { genre, player_count: players, release_year: year, manufacturer: maker, description },
    availability: maxPlayers === undefined && buttons === undefined ? [] : [{ profile: { max_players: maxPlayers, buttons_per_player: buttons } }],
  };
}
const session = (gameId, slotStates, state = "active") => ({
  id: `s-${gameId}`, game_id: gameId, state,
  player_slots: slotStates.map((slotState, index) => ({ player_number: index + 1, state: slotState })),
});

test("player count comes from the metadata, then the runtime profile", () => {
  assert.equal(play.playerCount(game("a", { players: 2, maxPlayers: 4 })), 2);
  assert.equal(play.playerCount(game("a", { maxPlayers: 4 })), 4);
  assert.equal(play.playerCount(game("a")), null);
  assert.equal(play.playerCount(game("a", { players: "2" })), null);
  assert.equal(play.playerText(1), "1 player");
  assert.equal(play.playerText(3), "3 players");
  assert.equal(play.playerText(null), null);
});

test("a game is touch-ready when it needs at most six buttons", () => {
  assert.equal(play.MAX_TOUCH_BUTTONS, 6);
  assert.equal(play.touchReady(game("a", { buttons: 0 })), true);
  assert.equal(play.touchReady(game("a", { buttons: 6 })), true);
  assert.equal(play.touchReady(game("a", { buttons: 7 })), false);
  assert.equal(play.touchReady(game("a")), false);
});

test("only active sessions are live; open seats and slots come from player slots", () => {
  const sessions = [session("a", ["occupied", "open", "open"]), session("b", ["open"], "starting")];
  assert.deepEqual(play.liveSessions(sessions).map(s => s.game_id), ["a"]);
  assert.deepEqual(play.liveSessions(sessions, "b"), []);
  assert.equal(play.openSeats(sessions[0]), 2);
  assert.equal(play.openSeats({}), 0);
  const shuffled = { player_slots: [{ player_number: 2, state: "open" }, { player_number: 1, state: "occupied" }, { state: "open" }] };
  assert.deepEqual(play.slots(shuffled), [{ number: 1, open: false }, { number: 2, open: true }]);
});

test("search matches title, sort title, id, genre, maker and year, ignoring case", () => {
  const item = { id: "ddragon2", display_name: "Double Dragon II", metadata: { sort_title: "Double Dragon 2", genre: "Beat 'em up", manufacturer: "Technos", release_year: 1988 } };
  for (const query of ["", "double", "DRAGON 2", "ddragon2", "beat", "technos", "1988"]) assert.equal(play.matches(item, query), true, query);
  assert.equal(play.matches(item, "contra"), false);
  const games = [game("a", { genre: "Shooter" }), game("b", { genre: "Fighter" }), game("c", { genre: " Shooter " })];
  assert.deepEqual(play.filterGames(games, "", "Shooter").map(g => g.id), ["a", "c"]);
  assert.deepEqual(play.genres(games), ["Fighter", "Shooter"]);
});

test("sorting by A-Z uses titles naturally; by year puts unknown years last; library order is kept", () => {
  const games = [game("c", { title: "Contra", year: 1987 }), game("a", { title: "after burner" }), game("s2", { title: "Strider 10", year: 1989 }),
    game("s1", { title: "Strider 9", year: 1989 })];
  assert.deepEqual(play.sortGames(games, "az").map(g => g.id), ["a", "c", "s1", "s2"]);
  assert.deepEqual(play.sortGames(games, "year").map(g => g.id), ["c", "s1", "s2", "a"]);
  assert.deepEqual(play.sortGames(games, "library").map(g => g.id), ["c", "a", "s2", "s1"]);
  assert.deepEqual(games.map(g => g.id), ["c", "a", "s2", "s1"], "the input is not reordered");
});

test("home rows: Playing now, Best with friends, then genres with two or more games", () => {
  const games = [
    game("solo", { genre: "Shooter", players: 1 }), game("duo", { genre: "Shooter", players: 2 }),
    game("quad", { genre: "Beat 'em up", players: 4 }), game("trio", { genre: "Beat 'em up", players: 3 }),
    game("pair", { genre: "Beat 'em up", players: 2 }), game("lonely", { genre: "Puzzle", players: 2 }), game("none"),
  ];
  const rows = play.homeRows(games, [session("pair", ["occupied", "open"]), session("solo", ["occupied"], "stopping")]);
  assert.deepEqual(rows.map(row => row.id), ["live", "friends", "genre:Beat 'em up", "genre:Shooter"]);
  assert.deepEqual(rows[0].sessions.map(s => s.game_id), ["pair"]);
  // Live games first, then by player count, most first.
  assert.deepEqual(rows[1].games.map(g => g.id), ["pair", "quad", "trio", "duo", "lonely"]);
  assert.deepEqual(rows[2].games.map(g => g.id), ["pair", "quad", "trio"]);
  assert.equal(rows.some(row => row.id === "genre:Puzzle"), false, "a one-game genre has no row");
  assert.deepEqual(play.homeRows(games, []).map(row => row.id), ["friends", "genre:Beat 'em up", "genre:Shooter"]);
  assert.deepEqual(play.homeRows([], []), []);
});

test("genre rows of equal size are ordered by name, and rows are capped", () => {
  const games = [];
  for (let index = 0; index < 25; index += 1) games.push(game(`r${index}`, { genre: "Racing", players: 2 }));
  games.push(game("b1", { genre: "Beta" }), game("b2", { genre: "Beta" }), game("a1", { genre: "Alpha" }), game("a2", { genre: "Alpha" }));
  const rows = play.homeRows(games, []);
  assert.deepEqual(rows.map(row => row.id), ["friends", "genre:Racing", "genre:Alpha", "genre:Beta"]);
  assert.equal(rows[0].games.length, play.ROW_LIMIT);
  assert.equal(rows[1].games.length, play.ROW_LIMIT);
});

test("details facts, card labels and the hand-off link", () => {
  assert.equal(play.facts(game("a", { year: 1987, maker: "Sega", players: 1, genre: "Flight sim" })), "1987 · Sega · 1 player · Flight sim");
  assert.equal(play.facts(game("a")), "");
  assert.equal(play.playLink("tmnt"), "/client-v5?game=tmnt");
  assert.equal(play.playLink("a b&c=d"), "/client-v5?game=a%20b%26c%3Dd");
  assert.equal(play.cardLabel(game("a", { title: "Aliens", players: 2 }), []), "Aliens, 2 players");
  assert.equal(play.cardLabel(game("a", { title: "Aliens", players: 2 }), [session("a", ["occupied", "open"])]), "Aliens, 2 players, live, 1 open seat");
  assert.equal(play.cardLabel(game("a", { title: "Aliens" }), [session("a", ["occupied"])]), "Aliens, live");
});

test("the page builds every element with DOM calls, never from HTML strings", () => {
  const source = read("play/app.js");
  assert.doesNotMatch(source, /innerHTML|outerHTML|insertAdjacentHTML|document\.write/);
});

test("the page loads the reviewed scripts in order and none of the earlier clients' layers", () => {
  const html = read("play/index.html");
  const scripts = [...html.matchAll(/<script src="([^"]+)"/g)].map(match => match[1]);
  assert.deepEqual(scripts, ["/client/carousel.js", "/client-v2/experience.js", "/play/app.js"]);
  assert.match(html, /<body data-client-version="2" data-client-generation="6">/);
  assert.doesNotMatch(html, /\/client\/app\.js|client-v[345]\/experience\.js/);
});

// Runs V5's ?game= link handling with stub cards.
function runLink(search, calls) {
  const experience = read("client-v5/experience.js");
  const start = experience.indexOf("  // /client-v5?game=<id>");
  const end = experience.indexOf("  const originalClose", start);
  assert.ok(start > 0 && end > start);
  const clicked = [];
  const card = id => ({ dataset: { gameId: id }, click: () => clicked.push(id) });
  const adapter = { updateCovers: () => "original" };
  const pending = [];
  const context = vm.createContext({
    URLSearchParams, location: { search }, window: { FourPlayV2: adapter },
    setTimeout: callback => pending.push(callback),
  });
  vm.runInContext(experience.slice(start, end), context);
  const results = calls.map(ids => adapter.updateCovers({}, ids.map(card)));
  pending.forEach(callback => callback());
  return { clicked, results };
}

test("V5 opens the linked game's details once, after the library loads", () => {
  const { clicked, results } = runLink("?game=aliens", [[], ["afterburner", "aliens"], ["aliens"]]);
  assert.deepEqual(clicked, ["aliens"]);
  assert.deepEqual(results, ["original", "original", "original"]);
});

test("V5 ignores an unknown linked game and pages without a link", () => {
  assert.deepEqual(runLink("?game=missing", [["aliens"], ["missing"]]).clicked, []);
  assert.deepEqual(runLink("", [["aliens"]]).clicked, []);
  assert.deepEqual(runLink("?seat=lobby", [["aliens"]]).clicked, []);
});

test("card artwork waits for the visible card, never the hidden image", () => {
  // A hidden image never intersects the viewport, so watching it would never load art.
  const source = read("play/app.js");
  assert.match(source, /observer\.observe\(near\)/);
  assert.doesNotMatch(source, /observer\.observe\((image|picture|logo)\)/);
  for (const name of ["gameCard", "sessionCard"]) {
    const body = source.slice(source.indexOf(`function ${name}(`), source.indexOf("\n  }\n", source.indexOf(`function ${name}(`)));
    const calls = body.split("\n").filter(line => line.includes("lazyImage("));
    assert.ok(calls.length >= 1, name);
    for (const call of calls) assert.match(call, /, card\);$/, call);
  }
});

test("optional details parts are dropped, never shown as the text null", () => {
  const source = read("play/app.js");
  const start = source.indexOf("detailsBody.replaceChildren(");
  assert.ok(start > 0);
  assert.match(source.slice(start, start + 40), /replaceChildren\(\.\.\.\[/);
  assert.match(source.slice(start, source.indexOf("lazyImage(picture, game, \"photo\")", start)), /\]\.filter\(Boolean\)\);/);
});
