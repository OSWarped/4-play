const { test } = require('node:test');
const assert = require('node:assert/strict');
const Upload = require('../control-plane/server/static/admin/asset-upload.js');
const Board = require('../control-plane/server/static/admin/image-board.js');

const png = { name: 'My Marquee.PNG', type: 'image/png', size: 100 };
const escape = (value) => String(value).replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

test('the board shows all four images at once, each with its own path, upload, remove and undo', () => {
  const html = Board.markup({ id: 'aliens', metadata: { screenshot_path: 'media/aliens/shot.png', logo_path: '"><script>' } }, escape);
  assert.deepEqual([...html.matchAll(/data-image-slot="([a-z_]+)"/g)].map((m) => m[1]), ['screenshot_path', 'artwork_path', 'marquee_path', 'logo_path']);
  for (const field of Board.FIELDS) assert.match(html, new RegExp(`<input name="${field}" type="text"`));
  assert.equal((html.match(/data-slot-file/g) || []).length, 4);
  assert.equal((html.match(/data-slot-remove/g) || []).length, 4);
  assert.equal((html.match(/data-slot-undo hidden/g) || []).length, 4);
  assert.match(html, /value="media\/aliens\/shot.png"/);
  assert.doesNotMatch(html, /<script>/, 'stored paths are escaped');
  assert.doesNotMatch(html, /<select/, 'no drop-down chooses which image to edit');
});

function uploadDeps({ exists = false, status = exists ? 200 : 404, confirm = true } = {}) {
  const calls = [];
  return { calls, deps: {
    upload: Upload, headers: () => ({ Authorization: 'Bearer test-only' }), confirm: () => confirm,
    fetch: async (url, options) => { calls.push(['check', url, options]); return { ok: status === 200, status }; },
    putRaw: async (url, file) => { calls.push(['put', url, file]); },
  } };
}
test('an upload goes to the slot\'s own path after an authenticated existence check', async () => {
  const { calls, deps } = uploadDeps(), input = { value: '' };
  const result = await Board.upload({ gameId: 'aliens', field: 'marquee_path', file: png, input, deps });
  assert.deepEqual(result, { cancelled: false, path: 'media/aliens/marquee.png' });
  assert.equal(calls[0][1], '/api/v1/assets/media/aliens/marquee.png');
  assert.equal(calls[0][2].headers.Authorization, 'Bearer test-only');
  assert.equal(calls[0][2].cache, 'no-store');
  assert.deepEqual(calls[1], ['put', '/api/v1/assets/media/aliens/marquee.png', png]);
  assert.equal(input.value, 'media/aliens/marquee.png');
});
test('a refused overwrite keeps the file and the reference', async () => {
  const { calls, deps } = uploadDeps({ exists: true, confirm: false }), input = { value: 'old.png' };
  const result = await Board.upload({ gameId: 'aliens', field: 'logo_path', file: png, input, deps });
  assert.equal(result.cancelled, true);
  assert.equal(calls.length, 1, 'no PUT');
  assert.equal(input.value, 'old.png');
});
test('an invalid file or a failed check makes no upload and changes nothing', async () => {
  for (const [file, pattern] of [[{ ...png, size: 0 }, /nonempty/], [{ ...png, size: 10 * 1024 * 1024 + 1 }, /10 MiB/], [{ name: 'a.bmp', type: 'image/bmp', size: 10 }, /JPEG, PNG/]]) {
    const { calls, deps } = uploadDeps(), input = { value: 'old.png' };
    await assert.rejects(Board.upload({ gameId: 'aliens', field: 'logo_path', file, input, deps }), pattern);
    assert.equal(calls.length, 0, 'validated before any request');
    assert.equal(input.value, 'old.png');
  }
  const { calls, deps } = uploadDeps({ status: 500 }), input = { value: 'old.png' };
  await assert.rejects(Board.upload({ gameId: 'aliens', field: 'logo_path', file: png, input, deps }), /Could not check/);
  assert.equal(calls.length, 1); assert.equal(input.value, 'old.png');
  await assert.rejects(Board.upload({ gameId: '../x', field: 'logo_path', file: png, input, deps }), /Invalid game/);
});

// A small DOM for bind(): each slot's parts, found by their data attributes.
class Node {
  constructor() { this.listeners = {}; this.children = []; this.hidden = false; this.disabled = false; this.textContent = ''; this.className = ''; this.classes = new Set(); }
  addEventListener(name, listener) { this.listeners[name] = listener; }
  replaceChildren(...children) { this.children = children; }
  append(...children) { this.children.push(...children); }
  get classList() { return { toggle: (name, on) => (on ? this.classes.add(name) : this.classes.delete(name)) }; }
}
function boardFixture(saved = {}, fetch = async () => ({ ok: true, blob: async () => 'png' })) {
  const revoked = [], created = [];
  const previous = { document: global.document, URL: global.URL };
  global.document = { createElement: (tag) => Object.assign(new Node(), { tag }) };
  global.URL = { createObjectURL: () => { const url = `blob:${created.length}`; created.push(url); return url; }, revokeObjectURL: (url) => revoked.push(url) };
  const slots = Board.FIELDS.map((field) => {
    const parts = Object.fromEntries(['preview', 'pending', 'file', 'remove', 'undo', 'cancel', 'status'].map((name) => [name, new Node()]));
    parts.pending.hidden = true; parts.undo.hidden = true;
    return { dataset: { imageSlot: field }, parts, classes: new Set(),
      get classList() { return { toggle: (name, on) => (on ? this.classes.add(name) : this.classes.delete(name)) }; },
      querySelector(selector) { return parts[selector.match(/data-slot-(\w+)/)[1]]; } };
  });
  const inputs = Object.fromEntries(Board.FIELDS.map((field) => [field, Object.assign(new Node(), { value: saved[field] ?? '' })]));
  const form = { dataset: { dirty: 'false' }, elements: inputs, querySelectorAll: () => slots };
  const undone = [];
  const board = Board.bind(form, { id: 'aliens', metadata: saved }, { fetch, headers: () => ({}), upload: Upload, putRaw: async () => {}, confirm: () => true, onUndo: (field) => undone.push(field) });
  const slot = (field) => slots.find((s) => s.dataset.imageSlot === field);
  return { board, form, slot, inputs, undone, revoked, created, async restore() { board.cleanup(); await settle(); global.document = previous.document; global.URL = previous.URL; } };
}
const settle = () => new Promise((resolve) => setImmediate(resolve));

test('Remove clears only the reference, Undo restores the saved one', async () => {
  const s = boardFixture({ artwork_path: 'media/aliens/artwork.png' });
  try {
    await settle();
    s.slot('artwork_path').parts.remove.listeners.click();
    assert.equal(s.inputs.artwork_path.value, '');
    assert.equal(s.form.dataset.dirty, 'true');
    assert.match(s.slot('artwork_path').parts.status.textContent, /file stays on the server/);
    assert.equal(s.slot('artwork_path').parts.undo.hidden, false);
    s.slot('artwork_path').parts.undo.listeners.click();
    assert.equal(s.inputs.artwork_path.value, 'media/aliens/artwork.png');
    assert.equal(s.slot('artwork_path').parts.undo.hidden, true);
    assert.deepEqual(s.undone, ['artwork_path'], 'the provider panel forgets a choice for that slot');
  } finally { await s.restore(); }
});
test('a TheGamesDB choice shows as pending until imported or cancelled', async () => {
  const s = boardFixture({ screenshot_path: 'media/aliens/shot.png' });
  try {
    await settle();
    s.board.choose('screenshot_path', 'blob:provider', 'Screenshot');
    const slot = s.slot('screenshot_path');
    assert.equal(slot.parts.pending.hidden, false);
    assert.ok(slot.classes.has('pending'));
    assert.equal(slot.parts.preview.children[0].src, 'blob:provider');
    assert.equal(s.inputs.screenshot_path.value, 'media/aliens/shot.png', 'the path changes only on import');
    assert.equal(s.form.dataset.dirty, 'true');
    s.board.imported('screenshot_path', 'media/aliens/thegamesdb/1/x.png');
    assert.equal(s.inputs.screenshot_path.value, 'media/aliens/thegamesdb/1/x.png');
    assert.equal(slot.parts.pending.hidden, true);
    s.board.choose('logo_path', null, 'Logo');
    assert.match(s.slot('logo_path').parts.preview.children[0].children[0].textContent, /TheGamesDB image/);
    s.slot('logo_path').parts.cancel.listeners.click();
    assert.equal(s.slot('logo_path').parts.pending.hidden, true);
    assert.deepEqual(s.undone, ['logo_path']);
  } finally { await s.restore(); }
});
test('a missing file says so, and closing the editor releases every preview', async () => {
  const s = boardFixture({ screenshot_path: 'media/aliens/gone.png', logo_path: 'media/aliens/logo.png' },
    async (url) => (url.includes('gone') ? { ok: false, status: 404 } : { ok: true, blob: async () => 'png' }));
  try {
    await settle(); await settle();
    const missing = s.slot('screenshot_path').parts.preview.children[0];
    assert.equal(missing.children[0].textContent, 'Missing file');
    assert.match(missing.children[1].textContent, /not on the server/);
    assert.equal(s.slot('artwork_path').parts.preview.children[0].children[0].textContent, 'No image');
    assert.equal(s.slot('logo_path').parts.preview.children[0].tag, 'img');
    s.board.cleanup();
    assert.deepEqual(s.revoked, s.created);
  } finally { await s.restore(); }
});
