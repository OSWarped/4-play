const assert = require("node:assert/strict");
const fs = require("node:fs");
const test = require("node:test");
const vm = require("node:vm");

const read = path => fs.readFileSync(require.resolve(`../control-plane/server/static/${path}`), "utf8").replace(/\r\n/g, "\n");
const app = read("client/app.js");
const experience = read("client-v5/experience.js");
const styles = read("client-v5/styles.css");

function slice(source, start, end) {
  const from = source.indexOf(start);
  const to = source.indexOf(end, from);
  assert.ok(from >= 0 && to > from, `slice ${start} .. ${end}`);
  return source.slice(from, to);
}

test("the details line says 1 player, 2 players, or ? players", () => {
  const context = vm.createContext({});
  vm.runInContext(slice(app, "function playerCountText", "function updateFeaturedGame"), context);
  assert.equal(context.playerCountText(1), "1 player");
  assert.equal(context.playerCountText(2), "2 players");
  assert.equal(context.playerCountText(4), "4 players");
  assert.equal(context.playerCountText(undefined), "? players");
  assert.equal(context.playerCountText(0), "? players");
});

test("the helper sits inside the slice other browser tests run", () => {
  // test-client-carousel.cjs runs app.js from moveFeaturedGame to renderSessions.
  const carouselSlice = slice(app, "function moveFeaturedGame(", "function renderSessions(");
  assert.match(carouselSlice, /function playerCountText\(/);
});

test("the featured game's details line uses the player wording", () => {
  const line = slice(app, 'setText("#featured-meta"', 'setText("#featured-description"');
  assert.match(line, /playerCountText\(metadata\.player_count \|\| game\.availability\?\.\[0\]\?\.profile\?\.max_players\)/);
  assert.doesNotMatch(line, /} players`/);
});

function runSetup(search) {
  const classes = new Set();
  const input = { placeholder: "Search games" };
  const context = vm.createContext({
    URLSearchParams,
    location: { search },
    body: { classList: { add: name => classes.add(name) } },
    document: { querySelector: selector => selector === "#game-filter" ? input : null },
  });
  vm.runInContext(slice(experience, "// A short placeholder", 'const toolbar = document.querySelector(".v4-toolbar");'), context);
  return { placeholder: input.placeholder, classes };
}

test("V5 shortens the search placeholder", () => {
  assert.equal(runSetup("").placeholder, "Search");
});

test("V5 shows debugging details only with ?debug=1", () => {
  assert.equal(runSetup("").classes.has("v5-debug"), false);
  assert.equal(runSetup("?debug=0").classes.has("v5-debug"), false);
  assert.equal(runSetup("?seat=lobby").classes.has("v5-debug"), false);
  assert.equal(runSetup("?debug=1").classes.has("v5-debug"), true);
  assert.equal(runSetup("?seat=lobby&debug=1").classes.has("v5-debug"), true);
});

test("V5 runs the setup after V4 has built its toolbar", () => {
  // V4 sets "Search games"; V5's experience.js must load after V4's to replace it.
  const rust = fs.readFileSync(require.resolve("../control-plane/server/src/browser_seats.rs"), "utf8");
  const floating = slice(rust, "async fn floating_index", "async fn floating_script");
  assert.match(floating, /minimal_html\(\)/);
  assert.match(floating, /client-v5\/experience\.js/);
});

test("V5 cards show the player count and LIVE chips again", () => {
  assert.doesNotMatch(styles, /\.game-cover \.cover-footer \{ display: none; \}/);
  const footer = slice(styles, 'body[data-client-generation="5"] .game-cover .cover-footer {', "}");
  assert.match(footer, /display: flex/);
  assert.match(footer, /position: absolute/);
  assert.match(styles, /\.game-cover \.cover-footer span \{[^}]*font-size: \.72rem/);
  assert.match(styles, /\.game-cover\[data-live="true"\] \.cover-footer::before \{[^}]*content: "LIVE"[^}]*background: var\(--v5-live\)/);
});

test("the Filters toggle shows a caret, not the disclosure triangle", () => {
  assert.match(styles, /\.v4-filters summary \{ list-style: none; \}/);
  assert.match(styles, /\.v4-filters summary::-webkit-details-marker \{ display: none; \}/);
  assert.match(styles, /\.v4-filters summary::after \{ content: "\\25BE";/);
  assert.match(styles, /\.v4-filters\[open\] summary::after \{ content: "\\25B4"; \}/);
});

test("the play screen hides its heading and receiver statistics unless debugging", () => {
  const rule = slice(styles, '/* The play screen\'s developer heading', "{ display: none; }");
  assert.match(rule, /body\[data-client-generation="5"\]:not\(\.v5-debug\) \.player-toolbar > div:first-child/);
  assert.match(rule, /body\[data-client-generation="5"\]:not\(\.v5-debug\) #browser-receiver-stats/);
  // Status and error messages stay visible.
  assert.doesNotMatch(rule, /#browser-media-state/);
});

test("on a phone held sideways, ?debug=1 also brings the receiver statistics back", () => {
  const landscape = slice(styles, "@media (orientation: landscape) and (any-pointer: coarse)", "\n}\n");
  assert.match(landscape, /\.browser-playing:not\(\.v5-debug\) #browser-receiver-stats/);
  assert.doesNotMatch(landscape, /\.browser-playing #browser-receiver-stats/);
});

test("the details panel row has no leftover shadow", () => {
  assert.match(styles, /\.v4-game-panel #details > \.item \{ box-shadow: none; \}/);
});
