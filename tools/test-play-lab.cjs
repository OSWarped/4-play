const assert = require("node:assert/strict");
const fs = require("node:fs");
const test = require("node:test");

const lab = require("../control-plane/server/static/play/lab/lab.js");
const read = path => fs.readFileSync(require.resolve(`../control-plane/server/static/play/lab/${path}`), "utf8").replace(/\r\n/g, "\n");

function game(id, { genre, players, maxPlayers, buttons, logo, title, sortTitle, year, maker } = {}) {
  return {
    id, display_name: title || id,
    metadata: { genre, player_count: players, logo_path: logo, sort_title: sortTitle, release_year: year, manufacturer: maker },
    availability: maxPlayers === undefined && buttons === undefined ? [] : [{ profile: { max_players: maxPlayers, buttons_per_player: buttons } }],
  };
}
const session = (gameId, states, state = "active") => ({ id: `s-${gameId}`, game_id: gameId, state,
  player_slots: states.map((slotState, index) => ({ player_number: index + 1, state: slotState })) });

test("games stand in the aisle for their genre; games without one go to the Classics wall", () => {
  assert.equal(lab.aisleOf(game("a", { genre: "Fighting" })), "fight");
  assert.equal(lab.aisleOf(game("a", { genre: " Beat 'em up " })), "brawl");
  for (const genre of ["Platform", "Run and gun", "Shooter", "Flight Sim"]) assert.equal(lab.aisleOf(game("a", { genre })), "action", genre);
  for (const genre of ["Sports", "Wrestling"]) assert.equal(lab.aisleOf(game("a", { genre })), "sports", genre);
  for (const genre of [undefined, "", "Sega", "Puzzle"]) assert.equal(lab.aisleOf(game("a", { genre })), "classics", String(genre));
  assert.equal(lab.aisleOf({}), "classics");
  assert.equal(lab.AISLES.filter(aisle => aisle.genres === null).length, 1, "exactly one catch-all aisle");
  assert.equal(lab.AISLES[lab.AISLES.length - 1].genres, null, "the catch-all is checked last");
});

test("aisles keep the fixed order, keep library order inside, and drop empty aisles", () => {
  const games = [game("w", { genre: "Wrestling" }), game("k"), game("f1", { genre: "Fighting" }), game("f2", { genre: "Fighting" })];
  const groups = lab.aisles(games);
  assert.deepEqual(groups.map(group => group.id), ["fight", "sports", "classics"]);
  assert.deepEqual(groups[0].games.map(g => g.id), ["f1", "f2"]);
  assert.equal(groups[1].name, "Sports & wrestling");
  assert.deepEqual(lab.aisles([]), []);
});

test("short titles drop ROM set details but keep the name", () => {
  const cases = [
    ["Strider (USA, B-Board 89624B-2)", "Strider"],
    ["Shinobi (set 6, System 16B) (unprotected)", "Shinobi"],
    ["Metal Slug 3 (NGM-2560)", "Metal Slug 3"],
    ["Aliens", "Aliens"],
    ["(prototype)", "(prototype)"],
  ];
  for (const [title, expected] of cases) assert.equal(lab.shortTitle(game("x", { title })), expected, title);
  assert.equal(lab.shortTitle(game("x", { title: "Ignored (rev 1)", sortTitle: "Sorted Name" })), "Sorted Name");
  assert.equal(lab.shortTitle({ id: "sf2" }), "sf2");
  assert.equal(lab.shortTitle({}), "Untitled game");
});

test("players and buttons come from the catalog and runtime profile; panels show at most six buttons", () => {
  assert.equal(lab.playerCount(game("a", { players: 2, maxPlayers: 4 })), 2);
  assert.equal(lab.playerCount(game("a", { maxPlayers: 4 })), 4);
  assert.equal(lab.playerCount(game("a")), null);
  assert.equal(lab.buttonCount(game("a", { buttons: 3 })), 3);
  assert.equal(lab.buttonCount(game("a", { buttons: 0 })), 0);
  assert.equal(lab.buttonCount(game("a", { buttons: 9 })), 6);
  assert.equal(lab.buttonCount(game("a")), null);
});

test("live text counts players and open seats across a game's sessions", () => {
  assert.equal(lab.liveText([]), "");
  assert.equal(lab.liveText([session("a", ["occupied", "open"])]), "1 playing · 1 seat open");
  assert.equal(lab.liveText([session("a", ["occupied", "reserved", "open", "open"])]), "2 playing · 2 seats open");
  assert.equal(lab.liveText([session("a", ["occupied"]), session("a", ["occupied", "open"])]), "2 playing · 1 seat open");
  assert.equal(lab.liveText([session("a", ["open", "disconnected"])]), "Live · 1 seat open");
  assert.deepEqual(lab.liveSessions([session("a", ["open"]), session("b", ["open"], "starting")]).map(s => s.game_id), ["a"]);
});

test("the spotlight puts live games first, then games with logos, in an order that changes daily", () => {
  const games = ["a", "b", "c", "d", "e", "f"].map(id => game(id, { logo: ["b", "d", "f"].includes(id) ? `logos/${id}.png` : undefined }));
  const order = lab.spotlightOrder(games, [session("e", ["occupied"])], "2026-12-30");
  assert.equal(order[0].id, "e");
  assert.deepEqual(new Set(order.slice(1, 4).map(g => g.id)), new Set(["b", "d", "f"]));
  assert.deepEqual(new Set(order.slice(4).map(g => g.id)), new Set(["a", "c"]));
  assert.deepEqual(lab.spotlightOrder(games, [], "2026-12-30").map(g => g.id), lab.spotlightOrder(games, [], "2026-12-30").map(g => g.id), "stable within a day");
  const days = new Set(["2026-12-30", "2026-12-31", "2027-01-01", "2027-01-02"].map(day => lab.spotlightOrder(games, [], day).map(g => g.id).join()));
  assert.ok(days.size > 1, "changes across days");
  assert.deepEqual(games.map(g => g.id), ["a", "b", "c", "d", "e", "f"], "the input is not reordered");
});

test("demo sessions are marked, use multiplayer games, and leave one seat open in the first", () => {
  const games = [game("solo", { players: 1 }), game("duo", { players: 2 }), game("six", { players: 6 }), game("trio", { players: 3 })];
  const demo = lab.demoSessions(games);
  assert.deepEqual(demo.map(s => s.game_id), ["duo", "six"]);
  assert.ok(demo.every(s => s.demo === true && s.state === "active"));
  assert.equal(lab.openSeats(demo[0]), 1);
  assert.equal(lab.openSeats(demo[1]), 0);
  assert.equal(demo[1].player_slots.length, 4, "at most four seats");
  assert.deepEqual(lab.demoSessions([]), []);
});

test("arcade filters: Playing now first while anyone plays, then all games, then aisles with games", () => {
  const games = [game("f1", { genre: "Fighting" }), game("f2", { genre: "Fighting" }), game("b1", { genre: "Beat 'em up" }), game("x")];
  assert.deepEqual(lab.arcadeFilters(games, []).map(f => `${f.id}:${f.count}`), ["all:4", "fight:2", "brawl:1", "classics:1"]);
  const live = lab.arcadeFilters(games, [session("b1", ["occupied"]), session("b1", ["occupied"]), session("gone", ["occupied"])]);
  assert.deepEqual(live.slice(0, 2).map(f => `${f.id}:${f.count}`), ["live:1", "all:4"], "counts live games, not sessions, and only known games");
  assert.equal(live[0].name, "Playing now");
  assert.deepEqual(lab.arcadeFilters([], []).map(f => f.id), ["all"]);
  assert.deepEqual(lab.arcadeFilters(games, [session("x", ["open"], "starting")])[0].id, "all", "a starting session is not live");
});

test("arcade lists are A-Z by default and keep the chosen order inside each filter", () => {
  const games = [
    game("d", { genre: "Sports", title: "Dunk Dream" }),
    game("b", { genre: "Fighting", title: "Brawl Brothers" }),
    game("a", { genre: "Fighting", title: "Art of Fighting" }),
    game("c", { genre: "Sports", title: "Cyberball" }),
  ];
  const sessions = [session("b", ["occupied"])];
  const ids = list => list.map(g => g.id);
  assert.deepEqual(ids(lab.filterGames(games, sessions, "all")), ["a", "b", "c", "d"], "live games do not jump the A-Z order");
  assert.deepEqual(ids(lab.filterGames(games, sessions, "all", "nonsense")), ["a", "b", "c", "d"], "an unknown sort is A-Z");
  assert.deepEqual(ids(lab.filterGames(games, sessions, "fight", "az")), ["a", "b"]);
  assert.deepEqual(ids(lab.filterGames(games, sessions, "live", "az")), ["b"]);
  assert.deepEqual(lab.filterGames(games, [], "live", "az"), []);
  games[3].recent_sessions = 5;
  assert.deepEqual(ids(lab.filterGames(games, sessions, "sports", "popular")), ["c", "d"]);
  assert.equal(lab.sortId("players"), "players");
  assert.equal(lab.sortId(null), "az");
  assert.deepEqual(lab.SORTS.map(sort => sort.id), ["az", "popular", "newest", "oldest", "players"]);
});

test("A-Z reads the short title, ignores case and counts numbers as numbers", () => {
  const games = [
    game("z", { title: "street fighter II (World 910522)" }),
    game("y", { title: "Street Fighter 10" }),
    game("x", { title: "Zzz", sortTitle: "Alpha Mission" }),
    game("w", { title: "Street Fighter 9" }),
  ];
  assert.deepEqual(lab.sortGames(games, "az").map(g => g.id), ["x", "w", "y", "z"]);
  assert.deepEqual(games.map(g => g.id), ["z", "y", "x", "w"], "sorting copies the list");
  const cased = [game("p", { title: "Zeta" }), game("q", { title: "alpha" }), game("r", { title: "Mid" })];
  assert.deepEqual(lab.sortGames(cased, "az").map(g => g.id), ["q", "r", "p"], "lower case does not sort after Z");
});

test("most played orders by recent sessions, then A-Z; games without a count read as unplayed", () => {
  const games = [game("c", { title: "C" }), game("a", { title: "A" }), game("b", { title: "B" }), game("d", { title: "D" })];
  games[0].recent_sessions = 3; games[2].recent_sessions = 7; games[3].recent_sessions = 3;
  games[1].recent_sessions = "9";
  assert.deepEqual(lab.sortGames(games, "popular").map(g => g.id), ["b", "c", "d", "a"]);
  assert.equal(lab.recentPlays(games[1]), 0);
  assert.equal(lab.recentPlays({}), 0);
});

test("year sorts put games without a year last, A-Z, and say where they start", () => {
  const games = [
    game("u2", { title: "Undated B" }), game("old", { title: "Old", year: 1981 }),
    game("u1", { title: "Undated A", year: "unknown" }), game("new", { title: "New", year: 1999 }),
    game("mid", { title: "Mid", year: "1991" }), game("mid2", { title: "Also mid", year: 1991 }),
  ];
  const newest = lab.sortGames(games, "newest");
  assert.deepEqual(newest.map(g => g.id), ["new", "mid2", "mid", "old", "u1", "u2"]);
  assert.deepEqual(lab.sortGames(games, "oldest").map(g => g.id), ["old", "mid2", "mid", "new", "u1", "u2"]);
  assert.equal(lab.undatedFrom(newest, "newest"), 4);
  assert.equal(lab.undatedFrom(newest, "az"), -1, "only year sorts mark the break");
  assert.equal(lab.undatedFrom(lab.sortGames([games[0], games[2]], "oldest"), "oldest"), -1, "no break when nothing has a year");
  assert.equal(lab.undatedFrom(lab.sortGames([games[1]], "oldest"), "oldest"), -1, "no break when everything has one");
});

test("most players puts the biggest cabinets first, then A-Z", () => {
  const games = [game("a", { title: "A", players: 2 }), game("b", { title: "B" }), game("c", { title: "C", maxPlayers: 4 }), game("d", { title: "D", players: 4 })];
  assert.deepEqual(lab.sortGames(games, "players").map(g => g.id), ["c", "d", "a", "b"]);
});

test("seeded placeholder art is recognised by its text, not only its path", () => {
  assert.equal(lab.mayBePlaceholder("media/dkong/marquee.svg"), true);
  assert.equal(lab.mayBePlaceholder("media/dkong/MARQUEE.SVG"), true);
  assert.equal(lab.mayBePlaceholder("media/dkong/marquee.jpg"), false);
  assert.equal(lab.mayBePlaceholder(null), false);
  const seeded = '<svg><text>Donkey Kong (US set 1)</text><text fill="#93c5fd">4-Play placeholder MARQUEE</text></svg>';
  assert.equal(lab.isPlaceholderSvg(seeded), true);
  assert.equal(lab.isPlaceholderSvg('<svg><path d="M0 0h10"/></svg>'), false, "a real SVG marquee stays");
  assert.equal(lab.isPlaceholderSvg(undefined), false);
});

test("placeholder paths are taken out of a copy of the game, so fallbacks apply", () => {
  const original = game("dkong", { logo: "media/dkong/logo.png" });
  Object.assign(original.metadata, { marquee_path: "media/dkong/marquee.svg", screenshot_path: "media/dkong/screenshot.svg", artwork_path: "media/dkong/art.jpg" });
  const clean = lab.withoutArt(original, ["media/dkong/marquee.svg", "media/dkong/screenshot.svg"]);
  assert.equal(clean.metadata.marquee_path, null);
  assert.equal(clean.metadata.screenshot_path, null);
  assert.equal(clean.metadata.logo_path, "media/dkong/logo.png");
  assert.equal(clean.metadata.artwork_path, "media/dkong/art.jpg");
  assert.equal(clean.id, "dkong");
  assert.equal(original.metadata.marquee_path, "media/dkong/marquee.svg", "the catalog copy is untouched");
  assert.deepEqual(lab.withoutArt(original, []).metadata, original.metadata);
});

test("the fact sheet lists what is known, in order, and leaves out what is not", () => {
  const known = game("tmnt", { title: "Teenage Mutant Ninja Turtles", year: 1989, maker: "Konami", genre: "Beat 'em up", players: 4 });
  known.availability = [{ profile: { buttons_per_player: 2, width: 288, height: 224, refresh_hz: 59.17, rotation_degrees: 0 } }];
  known.recent_sessions = 2;
  assert.deepEqual(lab.specRows(known), [
    ["Released", "1989"], ["Maker", "Konami"], ["Genre", "Beat 'em up"], ["Players", "4"],
    ["Controls", "Joystick + 2 buttons"], ["Screen", "Horizontal · 288×224 · 59.2\u00a0Hz"], ["Played", "2 times this month"],
  ]);
  const bare = game("x", { maker: "  " });
  assert.deepEqual(lab.specRows(bare), [["Played", "Not yet this month"]], "blank and missing facts are left out");
});

test("screen, controls and plays read naturally", () => {
  const withProfile = profile => ({ availability: [{ profile }] });
  assert.equal(lab.screenText(withProfile({ width: 224, height: 256, refresh_hz: 60.606, rotation_degrees: 270 })), "Vertical · 224×256 · 60.6\u00a0Hz");
  assert.equal(lab.screenText(withProfile({ rotation_degrees: 90 })), "Vertical");
  assert.equal(lab.screenText(withProfile({ width: 0, height: 224 })), null);
  assert.equal(lab.screenText({}), null);
  assert.equal(lab.controlsText(withProfile({ buttons_per_player: 1 })), "Joystick + 1 button");
  assert.equal(lab.controlsText(withProfile({ buttons_per_player: 8 })), "Joystick + 8 buttons", "the sheet shows the real count, not the panel's six");
  assert.equal(lab.controlsText(withProfile({ buttons_per_player: 0 })), "Joystick");
  assert.equal(lab.controlsText({}), null);
  assert.equal(lab.playsText({ recent_sessions: 1 }), "1 time this month");
});

test("characters come from named player slots, in player order", () => {
  const simpsons = game("simpsons");
  simpsons.metadata.player_slots = [
    { player_number: 2, character: "Marge" }, { player_number: 1, character: " Homer " },
    { player_number: 3, character: null, label: "Player 3" }, { player_number: "4", character: "Lisa" },
  ];
  assert.deepEqual(lab.characters(simpsons), [{ player: 1, name: "Homer" }, { player: 2, name: "Marge" }]);
  assert.deepEqual(lab.characters(game("x")), []);
});

test("the flyer is the artwork, unless it repeats the screenshot", () => {
  const g = game("ffight");
  g.metadata.artwork_path = "media/ffight/artwork.jpg"; g.metadata.screenshot_path = "media/ffight/screenshot.jpg";
  assert.equal(lab.flyerPath(g), "media/ffight/artwork.jpg");
  g.metadata.artwork_path = "media/ffight/screenshot.jpg";
  assert.equal(lab.flyerPath(g), null);
  assert.equal(lab.flyerPath(game("none")), null);
});

test("a game is joinable while any live session has an open seat", () => {
  assert.equal(lab.joinable([session("a", ["occupied", "open"])]), true);
  assert.equal(lab.joinable([session("a", ["occupied", "reserved"])]), false);
  assert.equal(lab.joinable([]), false);
  assert.equal(lab.joinable(undefined), false);
});

test("Play hands off to V5 with the game id encoded", () => {
  assert.equal(lab.playLink("sf2"), "/client-v5?game=sf2");
  assert.equal(lab.playLink("a b&c"), "/client-v5?game=a%20b%26c");
});

test("the mockups build elements with DOM calls and never start a game themselves", () => {
  const source = read("lab.js");
  assert.doesNotMatch(source, /innerHTML|outerHTML|insertAdjacentHTML|document\.write/);
  // No session or seat actions: the only API calls are the two reads.
  assert.deepEqual([...source.matchAll(/getJson\("([^"]+)"\)/g)].map(match => match[1]).sort(), ["/api/v1/active-sessions", "/api/v1/games"]);
  assert.doesNotMatch(source, /method:\s*"(POST|PUT|DELETE)"/);
});

test("demo sessions appear only with ?demo=live and are labelled on screen", () => {
  const source = read("lab.js");
  assert.match(source, /get\("demo"\) === "live"/);
  assert.match(source, /concat\(demo \? demoSessions\(state\.games\) : \[\]\)/);
  assert.equal((source.match(/session\.demo \? " \(demo\)" : ""/g) || []).length, 2, "both pages label demo sessions");
});

test("both pages load the reviewed scripts in order and say which mockup they are", () => {
  for (const [file, name] of [["floor.html", "floor"], ["spotlight.html", "spotlight"], ["arcade.html", "arcade"]]) {
    const html = read(file);
    assert.deepEqual([...html.matchAll(/<script src="([^"]+)"/g)].map(match => match[1]), ["/client/carousel.js", "/client-v2/experience.js", "/play/lab/lab.js"]);
    assert.match(html, new RegExp(`<body data-client-version="2" data-lab="${name}">`));
    for (const id of ["notice", "card", "card-body", "search", "search-input", "search-results", "search-count", "search-open", "hint"]) {
      assert.match(html, new RegExp(`id="${id}"`), `${file} #${id}`);
    }
    // Every mockup links to all three, marking itself as the current page.
    const links = [...html.matchAll(/<a href="(\/play\/lab\/[a-z]+)"( aria-current="page")?>/g)].map(match => match[1] + (match[2] ? "*" : ""));
    assert.deepEqual(links, ["floor", "spotlight", "arcade"].map(page => `/play/lab/${page}${page === name ? "*" : ""}`), file);
  }
  assert.match(read("floor.html"), /id="track"/);
  assert.match(read("spotlight.html"), /id="strip"/);
  for (const id of ["info", "signs", "row", "wall-toggle", "sort", "flyer"]) assert.match(read("arcade.html"), new RegExp(`id="${id}"`), `arcade #${id}`);
  assert.match(read("arcade.html"), /<select id="sort"[^>]*aria-label="Sort games"/);
  assert.match(read("arcade.html"), /id="wall-toggle"[^>]*aria-pressed="true">Row view</, "the wall is the main view");
});
