const assert = require("node:assert/strict");
const fs = require("node:fs");
const test = require("node:test");
const vm = require("node:vm");

const play = require("../control-plane/server/static/play/app.js");
const read = path => fs.readFileSync(require.resolve(`../control-plane/server/static/${path}`), "utf8").replace(/\r\n/g, "\n");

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
  assert.equal(play.aisleOf(game("a", { genre: "Fighting" })), "fight");
  assert.equal(play.aisleOf(game("a", { genre: " Beat 'em up " })), "brawl");
  for (const genre of ["Platform", "Run and gun", "Shooter", "Flight Sim"]) assert.equal(play.aisleOf(game("a", { genre })), "action", genre);
  for (const genre of ["Sports", "Wrestling"]) assert.equal(play.aisleOf(game("a", { genre })), "sports", genre);
  for (const genre of [undefined, "", "Sega", "Puzzle"]) assert.equal(play.aisleOf(game("a", { genre })), "classics", String(genre));
  assert.equal(play.aisleOf({}), "classics");
  assert.equal(play.AISLES.filter(aisle => aisle.genres === null).length, 1, "exactly one catch-all aisle");
  assert.equal(play.AISLES[play.AISLES.length - 1].genres, null, "the catch-all is checked last");
});

test("aisles keep the fixed order, keep library order inside, and drop empty aisles", () => {
  const games = [game("w", { genre: "Wrestling" }), game("k"), game("f1", { genre: "Fighting" }), game("f2", { genre: "Fighting" })];
  const groups = play.aisles(games);
  assert.deepEqual(groups.map(group => group.id), ["fight", "sports", "classics"]);
  assert.deepEqual(groups[0].games.map(g => g.id), ["f1", "f2"]);
  assert.equal(groups[1].name, "Sports & wrestling");
  assert.deepEqual(play.aisles([]), []);
});

test("short titles drop ROM set details but keep the name", () => {
  const cases = [
    ["Strider (USA, B-Board 89624B-2)", "Strider"],
    ["Shinobi (set 6, System 16B) (unprotected)", "Shinobi"],
    ["Metal Slug 3 (NGM-2560)", "Metal Slug 3"],
    ["Aliens", "Aliens"],
    ["(prototype)", "(prototype)"],
  ];
  for (const [title, expected] of cases) assert.equal(play.shortTitle(game("x", { title })), expected, title);
  assert.equal(play.shortTitle(game("x", { title: "Ignored (rev 1)", sortTitle: "Sorted Name" })), "Sorted Name");
  assert.equal(play.shortTitle({ id: "sf2" }), "sf2");
  assert.equal(play.shortTitle({}), "Untitled game");
});

test("players and buttons come from the catalog and runtime profile; panels show at most six buttons", () => {
  assert.equal(play.playerCount(game("a", { players: 2, maxPlayers: 4 })), 2);
  assert.equal(play.playerCount(game("a", { maxPlayers: 4 })), 4);
  assert.equal(play.playerCount(game("a")), null);
  assert.equal(play.buttonCount(game("a", { buttons: 3 })), 3);
  assert.equal(play.buttonCount(game("a", { buttons: 0 })), 0);
  assert.equal(play.buttonCount(game("a", { buttons: 9 })), 6);
  assert.equal(play.buttonCount(game("a")), null);
});

test("live text counts players and open seats across a game's sessions", () => {
  assert.equal(play.liveText([]), "");
  assert.equal(play.liveText([session("a", ["occupied", "open"])]), "1 playing · 1 seat open");
  assert.equal(play.liveText([session("a", ["occupied", "reserved", "open", "open"])]), "2 playing · 2 seats open");
  assert.equal(play.liveText([session("a", ["occupied"]), session("a", ["occupied", "open"])]), "2 playing · 1 seat open");
  assert.equal(play.liveText([session("a", ["open", "disconnected"])]), "Live · 1 seat open");
  assert.deepEqual(play.liveSessions([session("a", ["open"]), session("b", ["open"], "starting")]).map(s => s.game_id), ["a"]);
});

test("arcade filters: Playing now first while anyone plays, then all games, then aisles with games", () => {
  const games = [game("f1", { genre: "Fighting" }), game("f2", { genre: "Fighting" }), game("b1", { genre: "Beat 'em up" }), game("x")];
  assert.deepEqual(play.arcadeFilters(games, []).map(f => `${f.id}:${f.count}`), ["all:4", "fight:2", "brawl:1", "classics:1"]);
  const live = play.arcadeFilters(games, [session("b1", ["occupied"]), session("b1", ["occupied"]), session("gone", ["occupied"])]);
  assert.deepEqual(live.slice(0, 2).map(f => `${f.id}:${f.count}`), ["live:1", "all:4"], "counts live games, not sessions, and only known games");
  assert.equal(live[0].name, "Playing now");
  assert.deepEqual(play.arcadeFilters([], []).map(f => f.id), ["all"]);
  assert.deepEqual(play.arcadeFilters(games, [session("x", ["open"], "starting")])[0].id, "all", "a starting session is not live");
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
  assert.deepEqual(ids(play.filterGames(games, sessions, "all")), ["a", "b", "c", "d"], "live games do not jump the A-Z order");
  assert.deepEqual(ids(play.filterGames(games, sessions, "all", "nonsense")), ["a", "b", "c", "d"], "an unknown sort is A-Z");
  assert.deepEqual(ids(play.filterGames(games, sessions, "fight", "az")), ["a", "b"]);
  assert.deepEqual(ids(play.filterGames(games, sessions, "live", "az")), ["b"]);
  assert.deepEqual(play.filterGames(games, [], "live", "az"), []);
  games[3].recent_sessions = 5;
  assert.deepEqual(ids(play.filterGames(games, sessions, "sports", "popular")), ["c", "d"]);
  assert.equal(play.sortId("players"), "players");
  assert.equal(play.sortId(null), "az");
  assert.deepEqual(play.SORTS.map(sort => sort.id), ["az", "popular", "newest", "oldest", "players"]);
});

test("A-Z reads the short title, ignores case and counts numbers as numbers", () => {
  const games = [
    game("z", { title: "street fighter II (World 910522)" }),
    game("y", { title: "Street Fighter 10" }),
    game("x", { title: "Zzz", sortTitle: "Alpha Mission" }),
    game("w", { title: "Street Fighter 9" }),
  ];
  assert.deepEqual(play.sortGames(games, "az").map(g => g.id), ["x", "w", "y", "z"]);
  assert.deepEqual(games.map(g => g.id), ["z", "y", "x", "w"], "sorting copies the list");
  const cased = [game("p", { title: "Zeta" }), game("q", { title: "alpha" }), game("r", { title: "Mid" })];
  assert.deepEqual(play.sortGames(cased, "az").map(g => g.id), ["q", "r", "p"], "lower case does not sort after Z");
});

test("most played orders by recent sessions, then A-Z; games without a count read as unplayed", () => {
  const games = [game("c", { title: "C" }), game("a", { title: "A" }), game("b", { title: "B" }), game("d", { title: "D" })];
  games[0].recent_sessions = 3; games[2].recent_sessions = 7; games[3].recent_sessions = 3;
  games[1].recent_sessions = "9";
  assert.deepEqual(play.sortGames(games, "popular").map(g => g.id), ["b", "c", "d", "a"]);
  assert.equal(play.recentPlays(games[1]), 0);
  assert.equal(play.recentPlays({}), 0);
});

test("year sorts put games without a year last, A-Z, and say where they start", () => {
  const games = [
    game("u2", { title: "Undated B" }), game("old", { title: "Old", year: 1981 }),
    game("u1", { title: "Undated A", year: "unknown" }), game("new", { title: "New", year: 1999 }),
    game("mid", { title: "Mid", year: "1991" }), game("mid2", { title: "Also mid", year: 1991 }),
  ];
  const newest = play.sortGames(games, "newest");
  assert.deepEqual(newest.map(g => g.id), ["new", "mid2", "mid", "old", "u1", "u2"]);
  assert.deepEqual(play.sortGames(games, "oldest").map(g => g.id), ["old", "mid2", "mid", "new", "u1", "u2"]);
  assert.equal(play.undatedFrom(newest, "newest"), 4);
  assert.equal(play.undatedFrom(newest, "az"), -1, "only year sorts mark the break");
  assert.equal(play.undatedFrom(play.sortGames([games[0], games[2]], "oldest"), "oldest"), -1, "no break when nothing has a year");
  assert.equal(play.undatedFrom(play.sortGames([games[1]], "oldest"), "oldest"), -1, "no break when everything has one");
});

test("most players puts the biggest cabinets first, then A-Z", () => {
  const games = [game("a", { title: "A", players: 2 }), game("b", { title: "B" }), game("c", { title: "C", maxPlayers: 4 }), game("d", { title: "D", players: 4 })];
  assert.deepEqual(play.sortGames(games, "players").map(g => g.id), ["c", "d", "a", "b"]);
});

test("seeded placeholder art is recognised by its text, not only its path", () => {
  assert.equal(play.mayBePlaceholder("media/dkong/marquee.svg"), true);
  assert.equal(play.mayBePlaceholder("media/dkong/MARQUEE.SVG"), true);
  assert.equal(play.mayBePlaceholder("media/dkong/marquee.jpg"), false);
  assert.equal(play.mayBePlaceholder(null), false);
  const seeded = '<svg><text>Donkey Kong (US set 1)</text><text fill="#93c5fd">4-Play placeholder MARQUEE</text></svg>';
  assert.equal(play.isPlaceholderSvg(seeded), true);
  assert.equal(play.isPlaceholderSvg('<svg><path d="M0 0h10"/></svg>'), false, "a real SVG marquee stays");
  assert.equal(play.isPlaceholderSvg(undefined), false);
});

test("placeholder paths are taken out of a copy of the game, so fallbacks apply", () => {
  const original = game("dkong", { logo: "media/dkong/logo.png" });
  Object.assign(original.metadata, { marquee_path: "media/dkong/marquee.svg", screenshot_path: "media/dkong/screenshot.svg", artwork_path: "media/dkong/art.jpg" });
  const clean = play.withoutArt(original, ["media/dkong/marquee.svg", "media/dkong/screenshot.svg"]);
  assert.equal(clean.metadata.marquee_path, null);
  assert.equal(clean.metadata.screenshot_path, null);
  assert.equal(clean.metadata.logo_path, "media/dkong/logo.png");
  assert.equal(clean.metadata.artwork_path, "media/dkong/art.jpg");
  assert.equal(clean.id, "dkong");
  assert.equal(original.metadata.marquee_path, "media/dkong/marquee.svg", "the catalog copy is untouched");
  assert.deepEqual(play.withoutArt(original, []).metadata, original.metadata);
});

test("the fact sheet lists what is known, in order, and leaves out what is not", () => {
  const known = game("tmnt", { title: "Teenage Mutant Ninja Turtles", year: 1989, maker: "Konami", genre: "Beat 'em up", players: 4 });
  known.availability = [{ profile: { buttons_per_player: 2, width: 288, height: 224, refresh_hz: 59.17, rotation_degrees: 0 } }];
  known.recent_sessions = 2;
  assert.deepEqual(play.specRows(known), [
    ["Released", "1989"], ["Maker", "Konami"], ["Genre", "Beat 'em up"], ["Players", "4"],
    ["Controls", "Joystick + 2 buttons"], ["Screen", "Horizontal · 288×224 · 59.2\u00a0Hz"], ["Played", "2 times this month"],
  ]);
  const bare = game("x", { maker: "  " });
  assert.deepEqual(play.specRows(bare), [["Played", "Not yet this month"]], "blank and missing facts are left out");
});

test("screen, controls and plays read naturally", () => {
  const withProfile = profile => ({ availability: [{ profile }] });
  assert.equal(play.screenText(withProfile({ width: 224, height: 256, refresh_hz: 60.606, rotation_degrees: 270 })), "Vertical · 224×256 · 60.6\u00a0Hz");
  assert.equal(play.screenText(withProfile({ rotation_degrees: 90 })), "Vertical");
  assert.equal(play.screenText(withProfile({ width: 0, height: 224 })), null);
  assert.equal(play.screenText({}), null);
  assert.equal(play.controlsText(withProfile({ buttons_per_player: 1 })), "Joystick + 1 button");
  assert.equal(play.controlsText(withProfile({ buttons_per_player: 8 })), "Joystick + 8 buttons", "the sheet shows the real count, not the panel's six");
  assert.equal(play.controlsText(withProfile({ buttons_per_player: 0 })), "Joystick");
  assert.equal(play.controlsText({}), null);
  assert.equal(play.playsText({ recent_sessions: 1 }), "1 time this month");
});

test("characters come from named player slots, in player order", () => {
  const simpsons = game("simpsons");
  simpsons.metadata.player_slots = [
    { player_number: 2, character: "Marge" }, { player_number: 1, character: " Homer " },
    { player_number: 3, character: null, label: "Player 3" }, { player_number: "4", character: "Lisa" },
  ];
  assert.deepEqual(play.characters(simpsons), [{ player: 1, name: "Homer" }, { player: 2, name: "Marge" }]);
  assert.deepEqual(play.characters(game("x")), []);
});

test("the flyer is the artwork, unless it repeats the screenshot", () => {
  const g = game("ffight");
  g.metadata.artwork_path = "media/ffight/artwork.jpg"; g.metadata.screenshot_path = "media/ffight/screenshot.jpg";
  assert.equal(play.flyerPath(g), "media/ffight/artwork.jpg");
  g.metadata.artwork_path = "media/ffight/screenshot.jpg";
  assert.equal(play.flyerPath(g), null);
  assert.equal(play.flyerPath(game("none")), null);
});

test("a game is joinable while any live session has an open seat", () => {
  assert.equal(play.joinable([session("a", ["occupied", "open"])]), true);
  assert.equal(play.joinable([session("a", ["occupied", "reserved"])]), false);
  assert.equal(play.joinable([]), false);
  assert.equal(play.joinable(undefined), false);
});

test("a touch screen is told whether the on-screen controls are enough", () => {
  assert.equal(play.touchText(game("a", { buttons: 6 })), "On-screen controls work");
  assert.equal(play.touchText(game("a", { buttons: 0 })), "On-screen controls work");
  assert.equal(play.touchText(game("a", { buttons: 7 })), "Needs a controller");
  assert.equal(play.touchText(game("a")), null);
  assert.equal(play.touchText(game("a", { buttons: -1 })), null);
});

test("seats of a live session read in player order, open or playing", () => {
  const live = { player_slots: [{ player_number: 2, state: "open" }, { player_number: 1, state: "occupied" }, { state: "open" }] };
  assert.deepEqual(play.seatList(live), ["P1 playing", "P2 open"]);
  assert.deepEqual(play.seatList({}), []);
  assert.deepEqual(play.seatList(null), []);
});

test("focus mode starts with ?mode=tv or a seat address; unsafe seat names are ignored", () => {
  const options = (tv, seat, game = null) => ({ tv, seat, game });
  assert.deepEqual(play.launchOptions(""), options(false, null));
  assert.deepEqual(play.launchOptions("?mode=tv"), options(true, null));
  assert.deepEqual(play.launchOptions("?mode=TV"), options(false, null));
  assert.deepEqual(play.launchOptions("?seat=Lobby%201"), options(true, "Lobby 1"));
  assert.deepEqual(play.launchOptions("?seat=%20bar-2_a.b%20"), options(true, "bar-2_a.b"));
  assert.deepEqual(play.launchOptions("?seat="), options(false, null));
  assert.deepEqual(play.launchOptions("?seat=%3Cscript%3E"), options(false, null));
  assert.deepEqual(play.launchOptions(`?seat=${"a".repeat(65)}`), options(false, null));
  assert.deepEqual(play.launchOptions(`?seat=${"a".repeat(64)}`), options(true, "a".repeat(64)));
  assert.deepEqual(play.launchOptions("?seat=%3Cx%3E&mode=tv"), options(true, null));
});

test("?game=<id> names a game to open; anything unsafe is ignored", () => {
  assert.equal(play.launchOptions("?game=sf2").game, "sf2");
  assert.equal(play.launchOptions("?game=%20ddragon2u%20&seat=Lobby").game, "ddragon2u");
  assert.equal(play.launchOptions("?game=tmnt_2p.v1-a").game, "tmnt_2p.v1-a");
  assert.equal(play.launchOptions("?game=").game, null);
  assert.equal(play.launchOptions("?game=a%20b").game, null);
  assert.equal(play.launchOptions("?game=%3Cscript%3E").game, null);
  assert.equal(play.launchOptions("?game=../x").game, null);
  assert.equal(play.launchOptions(`?game=${"a".repeat(65)}`).game, null);
  assert.equal(play.launchOptions(`?game=${"a".repeat(64)}`).game, "a".repeat(64));
  // A game alone does not switch on focus mode.
  assert.equal(play.launchOptions("?game=sf2").tv, false);
});

test("the letter picker types, spaces once, deletes, clears and stops at the limit", () => {
  assert.equal(play.PICKER_KEYS.length, 39);
  assert.deepEqual(play.PICKER_KEYS.slice(-3), ["space", "delete", "clear"]);
  assert.equal(play.pickerApply("", "S"), "s");
  assert.equal(play.pickerApply("st", "2"), "st2");
  assert.equal(play.pickerApply("street", "space"), "street ");
  assert.equal(play.pickerApply("street ", "space"), "street ");
  assert.equal(play.pickerApply("", "space"), "");
  assert.equal(play.pickerApply("abc", "delete"), "ab");
  assert.equal(play.pickerApply("", "delete"), "");
  assert.equal(play.pickerApply("abc", "clear"), "");
  assert.equal(play.pickerApply(null, "A"), "a");
  assert.equal(play.pickerApply("x".repeat(play.MAX_SEARCH), "A"), "x".repeat(play.MAX_SEARCH));
  assert.equal(play.pickerApply("x".repeat(play.MAX_SEARCH - 1), "A").length, play.MAX_SEARCH);
});

test("spatial navigation picks the nearest control in a direction, preferring the same row", () => {
  const box = (left, top, width = 50, height = 30) => ({ left, top, right: left + width, bottom: top + height });
  // A 3x2 grid of keys, then a wide result below.
  const keys = [box(0, 0), box(60, 0), box(120, 0), box(0, 40), box(60, 40), box(120, 40), box(0, 90, 170, 30)];
  assert.equal(play.nearest(keys[0], keys, "right"), 1);
  assert.equal(play.nearest(keys[1], keys, "left"), 0);
  assert.equal(play.nearest(keys[1], keys, "down"), 4);
  assert.equal(play.nearest(keys[4], keys, "up"), 1);
  assert.equal(play.nearest(keys[5], keys, "down"), 6);
  assert.equal(play.nearest(keys[6], keys, "up"), 4, "up from a wide box goes to the closest centre above");
  assert.equal(play.nearest(keys[2], keys, "right"), -1);
  assert.equal(play.nearest(keys[0], keys, "up"), -1);
  // A box in the same row wins over a nearer one in the next row.
  assert.equal(play.nearest(box(0, 0), [box(70, 35), box(200, 0)], "right"), 1);
  // With nothing in the row, the nearest box off to the side, by distance across.
  assert.equal(play.nearest(box(0, 0), [box(300, 40), box(70, 120), box(70, 40)], "right"), 2);
  // Off the row, being close to the row counts more than being close along it.
  assert.equal(play.nearest(box(0, 0), [box(70, 60), box(110, 35)], "right"), 1);
  // Boxes that only overlap the start are not "beyond" it.
  assert.equal(play.nearest(box(0, 0, 100), [box(40, 0, 100)], "right"), 0);
  assert.equal(play.nearest(box(0, 0), [box(0, 0)], "right"), -1);
});

test("gamepad buttons follow the standard mapping", () => {
  assert.deepEqual(play.PAD, { select: 0, back: 1, toggle: 2, search: 3, prevFilter: 4, nextFilter: 5, sort: 8, start: 9, up: 12, down: 13, left: 14, right: 15 });
});

test("focus mode turns on with any gamepad button and off with a tap or click", () => {
  const source = read("play/app.js");
  assert.match(source, /setFocusMode\(launch\.tv\);/);
  assert.match(source, /addEventListener\("pointerdown", \(\) => setFocusMode\(false\)/);
  assert.match(source, /addEventListener\("wheel", \(\) => setFocusMode\(false\)/);
  assert.match(source, /pad\.buttons\.some\(item => item\.pressed\)[^\n]*\{ noteInput\(\); setFocusMode\(true\); \}/);
  assert.match(source, /classList\.toggle\("focus-mode", on\)/);
  assert.match(source, /on \? "Press any button" : "Attract mode · touch to browse"/);
  // Play, Join and Watch are buttons on this page, not links to another client.
  assert.doesNotMatch(source, /playHref|playLink|client-v[2-5]\b(?!\/(api|tester-access))/);
  assert.equal((source.match(/onclick: \(\) => playGame\(game\)/g) || []).length, 2);
  assert.equal((source.match(/onclick: \(\) => watchGame\(game\)/g) || []).length, 1);
});

test("in a dialog the gamepad moves between controls, A presses, B closes, Start plays", () => {
  const source = read("play/app.js");
  const start = source.indexOf("function padAction(");
  const body = source.slice(start, source.indexOf("\n  }\n", start));
  assert.match(body, /if \(name === "back"\) \{ dialog\?\.close\(\); return; \}/);
  assert.match(body, /\["up", "down", "left", "right"\]\.includes\(name\)\) moveIn\(dialog, name\)/);
  assert.match(body, /name === "select"\) pressIn\(dialog\)/);
  assert.match(body, /name === "start" && dialog === card\) card\.querySelector\("\.coin"\)\?\.click\(\)/);
  assert.match(body, /name === "start"\) \{ if \(state\.current\) playGame\(state\.current\); \}/);
  // Filters, sort and views do not act behind an open dialog.
  assert.ok(body.indexOf("if (dialog) {") < body.indexOf("handlers[name]?.()"));
});

test("search opens on the letter picker in focus mode, and keys typed on it still type", () => {
  const source = read("play/app.js");
  assert.match(source, /if \(focusMode && picker\) picker\.querySelector\("\.key"\)\.focus\(\); else searchInput\.focus\(\);/);
  assert.match(source, /searchInput\.value = pickerApply\(searchInput\.value, key\); renderResults\(\);/);
  assert.match(source, /event\.key === "Backspace" \? "delete"/);
  assert.match(source, /const typed = event\.key\.length === 1 && event\.key !== " ";/, "Space presses the focused key");
});

test("artwork is paced under the public edge's limit", () => {
  // deploy/nginx/arcade-public.conf.example: limit_req rate=10r/s burst=120.
  const edge = fs.readFileSync(require.resolve("../deploy/nginx/arcade-public.conf.example"), "utf8");
  const rate = Number(edge.match(/limit_req_zone[^;]*rate=(\d+)r\/s/)[1]);
  const burst = Number(edge.match(/limit_req zone=fourplay_wan burst=(\d+)/)[1]);
  assert.ok(play.ART_PACE.perSecond < rate, "leaves room for the page and a second device");
  assert.ok(play.ART_PACE.burst <= burst / 2);
  assert.ok(play.ART_PACE.burst >= 30, "a first screen of art loads at once");
});

test("the pacer lets a burst through, then spaces requests out, and refills over time", () => {
  const pacer = play.createPacer({ burst: 3, perSecond: 2 }, 0);
  assert.deepEqual([pacer.wait(0), pacer.wait(0), pacer.wait(0)], [0, 0, 0]);
  assert.equal(pacer.wait(0), 500);
  assert.equal(pacer.wait(0), 1000);
  // Waiting refills it: after 5 s it holds a full burst again, never more.
  const rested = play.createPacer({ burst: 3, perSecond: 2 }, 0);
  for (let i = 0; i < 5; i++) rested.wait(0);
  assert.equal(rested.wait(5000), 0);
  assert.equal(rested.wait(5000), 0);
  assert.equal(rested.wait(5000), 0);
  assert.equal(rested.wait(5000), 500);
  const fresh = play.createPacer({ burst: 1, perSecond: 4 }, 1000);
  assert.equal(fresh.wait(1000), 0);
  assert.equal(fresh.wait(1100), 150);
});

test("after a 429 the page waits for Retry-After, or backs off from 2 s up to 30 s", () => {
  assert.equal(play.retryDelay(1, null), 2000);
  assert.equal(play.retryDelay(2, null), 4000);
  assert.equal(play.retryDelay(3, undefined), 8000);
  assert.equal(play.retryDelay(5, null), 30000);
  assert.equal(play.retryDelay(40, null), 30000);
  assert.equal(play.retryDelay(0, null), 2000);
  assert.equal(play.retryDelay(1, "5"), 5000);
  assert.equal(play.retryDelay(1, "0"), 0);
  assert.equal(play.retryDelay(1, "600"), 60000);
  assert.equal(play.retryDelay(2, ""), 4000);
  assert.equal(play.retryDelay(2, "soon"), 4000);
  assert.equal(play.retryDelay(2, "-3"), 4000);
});

test("artwork goes through one paced gate that pauses after a 429 and retries refused art", () => {
  const source = read("play/app.js");
  const gate = source.slice(source.indexOf("async function artFetch("), source.indexOf("const rateLimited"));
  // Paused, a request is refused here before it waits for or spends a pacing token, and
  // again if the pause began while it waited.
  assert.equal((gate.match(/if \(Date\.now\(\) < pausedUntil\) return new Response\(null, \{ status: 429 \}\);/g) || []).length, 2);
  assert.ok(gate.indexOf("pausedUntil) return") < gate.indexOf("pacer.wait("));
  assert.match(gate, /const wait = pacer\.wait\(Date\.now\(\)\);\s*if \(wait\) await sleep\(wait\);/);
  assert.match(gate, /retryDelay\(strikes, response\.headers\.get\("Retry-After"\)\)/);
  assert.match(gate, /else if \(response\.ok\) strikes = 0;/);
  // Every artwork fetch uses the gate: the loader's, the placeholder check and the originals.
  assert.equal((source.match(/adapter\.artworkEnvironment\.fetch\(/g) || []).length, 1, "only artFetch calls the network");
  assert.match(source, /fetch: \(path, options\) => artFetch\(path, options\)/);
  assert.match(source, /placeholderChecks\.set\(path, artFetch\(/);
  assert.match(source, /originals\.set\(path, artFetch\(/);
  // Refused art is queued again, not remembered as missing; so are refused checks.
  assert.match(source, /if \(!url && limited\) \(job\.urgent \? urgentQueue : queue\)\.push\(job\);\s*else job\.resolve\(url\);/);
  assert.match(source, /placeholderChecks\.delete\(path\);\s*throw error;/);
  assert.match(source, /cleaned\.set\(game\.id, check\.catch\(error => \{ cleaned\.delete\(game\.id\); throw error; \}\)\);/);
  assert.match(source, /if \(response\.status === 429\) originals\.delete\(path\);/);
  // Paused, the queue waits; urgent art first, then the most recent request.
  assert.match(source, /if \(Date\.now\(\) < pausedUntil\) \{[^}]*pumpTimer = root\.setTimeout/);
  assert.match(source, /const job = urgentQueue\.length \? urgentQueue\.shift\(\) : queue\.pop\(\);/);
});

test("a busy edge says so, and the page keeps trying", () => {
  const source = read("play/app.js");
  assert.match(source, /if \(response\.status === 429\) throw Error\("The arcade is busy\. Trying again shortly…"\);/);
  assert.match(source, /root\.setInterval\(\(\) => \{ if \(!document\.hidden && !anyDialogOpen\(\) && !player\?\.active\(\)\) load\(\); \}, 15000\);/);
});

test("the page builds elements with DOM calls and calls only the browser-seat API", () => {
  const source = read("play/app.js");
  assert.doesNotMatch(source, /innerHTML|outerHTML|insertAdjacentHTML|document\.write/);
  // Reads: the catalog, live sessions and one session while it starts.
  assert.deepEqual([...new Set([...source.matchAll(/getJson\("([^"]+)"\)/g)].map(match => match[1]))].sort(), ["/api/v1/active-sessions", "/api/v1/games"]);
  assert.match(source, /session: id => getJson\(`\/api\/v1\/sessions\/\$\{encodeURIComponent\(id\)\}`\)/);
  // Writes: only the seat's own session, slot and spectator actions, and every one goes
  // through seat.js's /client-v2/api facade (adapter.apiUrl), never a raw path.
  const writes = [...source.matchAll(/send\(`([^`]+)`/g), ...source.matchAll(/send\("([^"]+)"/g)].map(match => match[1]).sort();
  assert.deepEqual(writes, [
    "/api/v1/sessions",
    "/api/v1/sessions/${encodeURIComponent(id)}/player-slots/${player}/connect",
    "/api/v1/sessions/${encodeURIComponent(id)}/player-slots/${player}/disconnect",
    "/api/v1/sessions/${encodeURIComponent(id)}/player-slots/${player}/release",
    "/api/v1/sessions/${encodeURIComponent(id)}/player-slots/${player}/reserve",
    "/api/v1/sessions/${encodeURIComponent(id)}/spectators",
    "/api/v1/sessions/${encodeURIComponent(id)}/spectators/${encodeURIComponent(grant)}",
  ]);
  assert.equal((source.match(/root\.fetch\(/g) || []).length, 3, "getJson, send and keepalive");
  assert.equal((source.match(/root\.fetch\(adapter\.apiUrl\(/g) || []).length, 3);
  // The adapter is the global seat.js sets, loaded before app.js.
  const seat = read("play/seat.js"), global = source.match(/adapter = root\.(\w+);/)?.[1];
  assert.ok(global, "app.js reads its adapter from a root global");
  assert.match(seat, new RegExp(`root\\.${global} = api;`));
  // No credentials in the page: the seat cookie is HttpOnly and sent same-origin.
  assert.doesNotMatch(source, /Authorization|Bearer|localStorage\.setItem\("fourplay\.clientToken/);
  assert.match(source, /clientGeneration !== "6"\) return;/);
  // The mockups' demo sessions and other pages are gone.
  assert.doesNotMatch(source, /demo|startFloor|startSpotlight|\/play\/lab|4play\.lab/);
});

test("the page loads the reviewed scripts in order and none of the earlier clients' layers", () => {
  const html = read("play/index.html");
  const scripts = [...html.matchAll(/<script src="([^"]+)"/g)].map(match => match[1]);
  assert.deepEqual(scripts, ["/play/input.js", "/play/media.js", "/play/spectator.js", "/play/carousel.js",
    "/play/seat.js", "/play/app.js"]);
  assert.match(html, /<body data-client-generation="6">/);
  assert.match(html, /<img src="\/play\/app-logo\.png"/);
  assert.match(html, /<link rel="stylesheet" href="\/play\/styles\.css" \/>/);
  assert.doesNotMatch(html, /\/client\/|\/client-v|\/play\/lab\//);
  for (const id of ["notice", "info", "signs", "sort", "row", "wall-toggle", "hint", "card", "card-body", "search", "search-input",
    "search-results", "search-count", "search-open", "flyer", "picker", "player", "play-stage", "play-video", "touch-controls",
    "play-bar", "play-title", "play-slots", "play-slot-status", "play-hint", "play-fullscreen", "play-leave", "play-status",
    "play-problem", "play-problem-text", "play-problem-action", "play-problem-leave", "play-stats",
    "pads-open", "play-pads", "pads", "pads-help", "pads-list", "pads-test", "pads-close", "pad-toast"]) {
    assert.match(html, new RegExp(`id="${id}"`), `#${id}`);
  }
  assert.match(html, /<select id="sort"[^>]*aria-label="Sort games"/);
  assert.match(html, /id="wall-toggle"[^>]*aria-pressed="true">Row view</, "the wall is the main view");
  // The button legend for focus mode names every action the gamepad has.
  const legend = html.slice(html.indexOf('<p class="pad-hints"'), html.indexOf("</p>", html.indexOf('<p class="pad-hints"')));
  for (const label of ["<b>A</b> Open", "<b>B</b> Back", "<b>Start</b> Play", "<b>Y</b> Search", "<b>X</b> Row or wall", "<b>LB</b><b>RB</b> Filter", "<b>Select</b> Sort", "<b>LT</b><b>RT</b> Hold: controllers"]) {
    assert.ok(legend.includes(label), label);
  }
});

test("a failed load offers Try again", () => {
  const source = read("play/app.js");
  const start = source.indexOf("function notice(");
  assert.match(source.slice(start, source.indexOf("\n  }\n", start)), /textContent: "Try again", onclick: \(\) => root\.location\.reload\(\)/);
});

test("a failed load replaces the loading line with the notice", () => {
  const source = read("play/app.js");
  const start = source.indexOf("function failed(");
  assert.match(source.slice(start, source.indexOf("\n  }\n", start)), /notice\(message\);\s*\$\("#loading"\)\?\.remove\(\);/);
  assert.match(source, /catch \(error\) \{\s*failed\(/);
  assert.match(source, /bootstrap\(\)\.then\(seat => \{ state\.seat = seat; return load\(\); \}\)\s*\.catch\(error => failed\(/);
});

test("the stylesheet keeps only the arcade", () => {
  const css = read("play/styles.css");
  // A notice styled as flex must still disappear when hidden.
  assert.match(css, /\.notice\[hidden\] \{ display: none; \}/);
  // Focus mode: hidden pieces until it is on, TV type, full-screen details.
  assert.match(css, /\.picker, \.pad-hints \{ display: none; \}/);
  assert.match(css, /html\.focus-mode \{ font-size: clamp\(/);
  assert.match(css, /\.focus-mode \.card \{ width: 100vw;[^}]*height: 100dvh;/);
  assert.match(css, /\.focus-mode \.picker \{ display: grid;/);
  assert.match(css, /\.focus-mode \.pad-hints \{[^}]*display: flex;/);
  assert.match(css, /\.cabinet\.joinable::after/);
  assert.doesNotMatch(css, /\.lab-switch|\.floor\b|\.spotlight\b|\.entrance|\.ribbon|\.live-strip/);
});

test("the details card fits the screen and keeps its buttons in view", () => {
  const css = read("play/styles.css"), source = read("play/app.js");
  // Never taller than the window, never scrolling as a whole.
  assert.match(css, /\.card \{\n  width: min\(940px, 94vw\); max-height: 92dvh; [^\n]*overflow: hidden;/);
  assert.match(css, /\.card\[open\] \{ display: flex; flex-direction: column; \}/);
  assert.match(css, /\.card-body \{ flex: 1 1 auto; min-height: 0; [^}]*grid-template-rows: minmax\(0, 1fr\); \}/);
  // The photo fills its column instead of setting the card's height.
  assert.match(css, /\.card-photo \{ position: absolute; inset: 0; width: 100%; height: 100%; object-fit: cover;/);
  assert.doesNotMatch(css, /\.card-photo \{[^}]*aspect-ratio/);
  // Only the text scrolls, with the buttons pinned below it.
  assert.match(css, /\.card-text \{ display: flex; flex-direction: column; min-height: 0; overflow-y: auto;/);
  assert.match(css, /\.card-footer \{\n  position: sticky; bottom: 0; margin-top: auto;/);
  assert.match(source, /el\("div", \{ className: "card-footer" \}, \[\n\s+el\("div", \{ className: "actions" \}/);
  // Phones get the whole screen in both orientations.
  assert.match(css, /@media \(max-width: 760px\) \{\n  \.card \{ width: 100vw; max-width: 100vw; max-height: 100dvh; height: 100dvh;/);
  assert.match(css, /@media \(max-height: 520px\)[^{]*\{\n  \.card \{ width: 100vw; max-width: 100vw; max-height: 100dvh; height: 100dvh;/);
});
