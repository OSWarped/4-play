const assert = require("node:assert/strict");
const { test } = require("node:test");
const BrowserInput = require("../control-plane/server/static/play/input.js");

function setup() {
  const messages = [];
  const active = { matches: () => false };
  const listeners = new Map();
  const document = {
    activeElement: active, hidden: false, hasFocus: () => true,
    addEventListener: (name, fn) => listeners.set(name, fn),
    removeEventListener: (name) => listeners.delete(name),
  };
  let heartbeat;
  const env = {
    document, navigator: {}, addEventListener() {}, removeEventListener() {},
    setInterval: (fn) => { heartbeat = fn; return 1; }, clearInterval() {},
  };
  const surface = { contains: (element) => element === active, addEventListener() {}, removeEventListener() {} };
  const channel = { readyState: "open", bufferedAmount: 0, send: (text) => messages.push(JSON.parse(text)) };
  const input = new BrowserInput(channel, surface, env);
  const key = (code, pressed) => input.key({ code, preventDefault() {} }, pressed);
  input.start();
  return { input, key, messages, document, env, channel, tick: () => heartbeat() };
}

test("held direction survives heartbeat, diagonals and attacks combine", () => {
  const s = setup();
  s.key("KeyD", true);
  s.tick(); s.tick();
  assert.ok(s.messages.slice(-3).every((state) => state.axis_x === 1));
  s.key("KeyW", true); s.key("KeyJ", true); s.key("KeyK", true);
  assert.deepEqual({ ...s.messages.at(-1), sequence: 0 }, { sequence: 0, axis_x: 1, axis_y: -1, buttons: 3 });
  s.key("KeyD", false);
  assert.equal(s.messages.at(-1).axis_x, 0);
  assert.equal(s.messages.at(-1).buttons, 3);
});

test("focus loss, hidden page, and shutdown release all buttons", () => {
  const s = setup();
  s.key("KeyJ", true); s.key("KeyD", true);
  s.document.activeElement = {};
  s.tick();
  assert.equal(s.messages.at(-1).buttons, 0);
  assert.equal(s.messages.at(-1).axis_x, 0);
  s.document.hidden = true;
  s.key("KeyK", true); s.tick();
  assert.equal(s.messages.at(-1).buttons, 0);
  s.input.stop();
  assert.equal(s.messages.at(-1).buttons, 0);
});

test("coin/start, standard gamepad combo, and disconnect", () => {
  const s = setup();
  s.key("Digit1", true); s.key("Digit2", true);
  assert.equal(s.messages.at(-1).buttons, 192);
  s.input.release();
  s.env.navigator.getGamepads = () => [{ mapping: "standard", axes: [1, -1], buttons: [{ pressed: true }, { pressed: true }] }];
  s.tick();
  assert.equal(s.messages.at(-1).buttons, 3);
  assert.equal(s.messages.at(-1).axis_y, -1);
  const before = s.messages.length;
  s.channel.readyState = "closed";
  s.tick();
  assert.equal(s.messages.length, before);
});

test("Escape releases controls and leaves a focused windowed game once", () => {
  const s = setup();
  const listeners = new Map();
  s.document.addEventListener = (name, fn) => listeners.set(name, fn);
  s.document.removeEventListener = (name) => listeners.delete(name);
  let left = 0;
  const unbind = BrowserInput.bindEscape(s.input.surface, () => left++, () => s.input.release(), s.env);
  s.key("KeyD", true);
  listeners.get("keydown")({ code: "Escape", preventDefault() {} });
  assert.equal(left, 1);
  assert.equal(s.messages.at(-1).axis_x, 0);
  listeners.get("keydown")({ code: "Escape", repeat: true, preventDefault() {} });
  assert.equal(left, 1);
  s.document.activeElement = {};
  listeners.get("keydown")({ code: "Escape", preventDefault() {} });
  assert.equal(left, 1);
  unbind();
  assert.equal(listeners.size, 0);
});

test("fullscreen Escape releases input; second Escape leaves the game", () => {
  const s = setup();
  const listeners = new Map();
  s.document.addEventListener = (name, fn) => listeners.set(name, fn);
  let left = 0;
  BrowserInput.bindEscape(s.input.surface, () => left++, () => s.input.release(), s.env);
  s.document.fullscreenElement = s.input.surface;
  s.key("KeyD", true);
  listeners.get("keydown")({ code: "Escape", preventDefault() { throw Error("Must allow native fullscreen exit"); } });
  assert.equal(left, 0);
  assert.equal(s.messages.at(-1).axis_x, 0);
  s.document.fullscreenElement = null;
  listeners.get("fullscreenchange")();
  listeners.get("keydown")({ code: "Escape", preventDefault() {} });
  assert.equal(left, 1);
});

const gamepad = (index, pressed = [], axes = [0, 0], extra = {}) => ({ index, id: `Pad ${index}`, mapping: "standard", connected: true, axes,
  buttons: Array.from({ length: 17 }, (_, at) => ({ pressed: pressed.includes(at) })), ...extra });

test("a gamepad that disconnects while held releases everything on the next send", () => {
  for (const after of [[], [null], [gamepad(0, [0, 15], [0, 0], { connected: false })]]) {
    const s = setup();
    s.env.navigator.getGamepads = () => [gamepad(0, [0, 15])];
    s.tick();
    assert.deepEqual({ ...s.messages.at(-1), sequence: 0 }, { sequence: 0, buttons: 1, axis_x: 1, axis_y: 0 });
    s.env.navigator.getGamepads = () => after;
    s.tick();
    assert.deepEqual({ ...s.messages.at(-1), sequence: 0 }, { sequence: 0, buttons: 0, axis_x: 0, axis_y: 0 });
  }
});

test("the first gamepad pressed plays, and another cannot take over until it goes away", () => {
  const s = setup();
  let list = [gamepad(0), gamepad(1, [1])];
  s.env.navigator.getGamepads = () => list;
  s.tick();
  assert.equal(s.messages.at(-1).buttons, 2, "the second gamepad was pressed first, and that press counts");
  list = [gamepad(0, [0]), gamepad(1)];
  s.tick();
  assert.equal(s.messages.at(-1).buttons, 0, "another player's gamepad is ignored");
  list = [gamepad(0, [0]), null];
  s.tick();
  assert.equal(s.messages.at(-1).buttons, 1, "the next one pressed takes over");
});

test("a different gamepad in the same place is not mistaken for the chosen one", () => {
  const changes = [], list = [gamepad(0, [0])];
  const pads = new BrowserInput.PadChoice({ navigator: { getGamepads: () => list } }, pad => changes.push(pad?.id ?? null));
  assert.equal(pads.current(), list[0]);
  list[0] = gamepad(0, [], [0, 0], { id: "Other" });
  assert.equal(pads.current(), null);
  assert.deepEqual(changes, ["Pad 0", null]);
});

test("gamepad choice: fresh presses, switching, disconnects and denied access", () => {
  const changes = [];
  let list = [gamepad(0, [], [0.9, 0]), gamepad(1), gamepad(2, [0], [0, 0], { mapping: "" })];
  const pads = new BrowserInput.PadChoice({ navigator: { getGamepads: () => list } }, pad => changes.push(pad?.index ?? null));
  assert.deepEqual(pads.fresh().map(pad => pad.index), [0], "an unrecognised layout is never chosen");
  assert.deepEqual(pads.fresh(), [], "a held or drifting stick counts once");
  pads.use(list[0]); pads.use(list[0]); pads.use(list[1]);
  assert.deepEqual(changes, [0, 1]);
  assert.equal(pads.drop(list[0]), false);
  assert.equal(pads.drop(list[1]), true);
  assert.deepEqual(changes, [0, 1, null]);
  // Input may notice the loss before the browser's event does; it still counts as in use.
  pads.use(list[1]);
  const lost = list[1];
  list = [];
  assert.equal(pads.current(), null);
  assert.equal(pads.drop(lost), true);
  assert.deepEqual(changes, [0, 1, null, 1, null]);
  const denied = new BrowserInput.PadChoice({ navigator: { getGamepads() { throw Error("denied"); } } });
  assert.equal(denied.current(), null);
});

test("gamepad names drop what the browser adds", () => {
  const name = id => BrowserInput.padName({ id, index: 1 });
  assert.equal(name("Xbox 360 Controller (XInput STANDARD GAMEPAD)"), "Xbox 360 Controller");
  assert.equal(name("DualSense Wireless Controller (STANDARD GAMEPAD Vendor: 054c Product: 0ce6)"), "DualSense Wireless Controller");
  assert.equal(name("054c-0ce6-DualSense Wireless Controller"), "DualSense Wireless Controller");
  assert.equal(name("xinput"), "Xbox controller");
  assert.equal(name(""), "Controller 2");
});
