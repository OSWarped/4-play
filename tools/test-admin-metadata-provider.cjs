const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const Provider = require('../control-plane/server/static/admin/metadata-provider.js');

test('title suggestions remove MAME revision suffixes without changing the catalog', () => {
  assert.equal(Provider.searchTitle('Aliens (World set 1)'), 'Aliens');
  assert.equal(Provider.searchTitle('Killer Instinct'), 'Killer Instinct');
});
test('artwork roles map to sensible fields, not technical metadata', () => {
  assert.equal(Provider.defaultImageField('screenshot'), 'screenshot_path');
  assert.equal(Provider.defaultImageField('clearlogo'), 'logo_path');
  assert.equal(Provider.defaultImageField('boxart'), 'artwork_path');
});
test('patches keep approved presentation fields only; player counts and controls never pass', () => {
  assert.deepEqual(Provider.approvedPatch({ description: 'approved', screenshot_path: 'a.png', player_count: 99, control_notes: 'wrong', rom_name: 'console' }),
    { description: 'approved', screenshot_path: 'a.png' });
  assert.deepEqual(Provider.approvedPatch({ __proto__: {}, invalid: 'x' }), {});
});

// A small stand-in for the DOM the panel builds.
class Element {
  constructor(tag) { this.tag = tag; this.children = []; this.listeners = {}; this.attributes = {}; this.dataset = {}; this.value = ''; this.disabled = false; this.textContent = ''; this.innerHTML = ''; }
  addEventListener(name, listener) { this.listeners[name] = listener; }
  append(...children) { this.children.push(...children); }
  replaceChildren(...children) { this.children = children; }
  setAttribute(name, value) { this.attributes[name] = String(value); }
  click() { return this.listeners.click?.({ currentTarget: this }); }
}
function all(element) { return [element, ...(element.children || []).filter((child) => child instanceof Element).flatMap(all)]; }
function fixture(post, { values = { description: 'manual', genre: '' }, fetch = null } = {}) {
  const elements = Object.fromEntries(['#provider-query', '#provider-results', '#provider-search'].map((id) => [id, new Element('div')]));
  const panel = { querySelector: (id) => elements[id] };
  const fields = ['sort_title', 'description', 'genre', 'release_year', 'manufacturer', 'screenshot_path', 'artwork_path', 'marquee_path', 'logo_path', 'player_count', 'control_notes'];
  const form = { isConnected: true, dataset: { dirty: 'false' }, elements: Object.fromEntries(fields.map((field) => [field, { value: values[field] ?? '' }])), querySelector: () => panel };
  const previous = { document: global.document, URL: global.URL };
  const revoked = [], pending = [], board = {
    chosen: {}, done: [],
    choose(field, url, label) { this.chosen[field] = { url, label }; },
    unchoose(field) { delete this.chosen[field]; },
    imported(field, path) { this.done.push([field, path]); form.elements[field].value = path; delete this.chosen[field]; },
  };
  global.document = { createElement: (tag) => new Element(tag) };
  global.URL = { revokeObjectURL: (url) => revoked.push(url), createObjectURL: () => `blob:preview-${revoked.length}` };
  const cleanup = Provider.bind(form, { id: 'aliens', display_name: 'Aliens (World)' }, { post, fetch, headers: () => ({ Authorization: 'Bearer test-only' }), escapeHtml: String, board, onPending: (text) => pending.push(text) });
  const results = elements['#provider-results'];
  return {
    form, elements, results, cleanup, revoked, board, pending,
    box: (field) => all(results).find((element) => element.dataset.providerField === field),
    tick: (field, on) => { const box = all(results).find((element) => element.dataset.providerField === field); box.checked = on; box.listeners.change(); },
    use: (index, label) => all(results).filter((element) => element.className?.startsWith('provider-image') && element.className === 'provider-image')[index].children[2].children.find((child) => child.textContent === label),
    restore() { cleanup(); global.document = previous.document; global.URL = previous.URL; },
  };
}
const review = (metadata, images = []) => async (url, body) => {
  if (url.endsWith('/search')) return { candidates: [{ id: 1, title: 'Aliens', release_year: 1990 }] };
  if (url.endsWith('/review')) return { title: 'Aliens', metadata, images };
  return review.stage(url, body);
};
async function opened(s) { await s.elements['#provider-search'].click(); await s.results.children[1].click(); }

test('search sends title only, displays explicit matches and never changes the editor', async () => {
  const calls = [];
  const s = fixture(async (url, body) => { calls.push([url, body]); return { candidates: [{ id: 1, title: 'Aliens', release_year: 1990 }] }; });
  try {
    await s.elements['#provider-search'].click();
    assert.deepEqual(calls, [['/api/v1/metadata/thegamesdb/search', { query: 'Aliens' }]]);
    assert.equal(s.results.children[1].textContent, 'Aliens · 1990 · Arcade · #1');
    assert.equal(s.form.elements.description.value, 'manual');
    assert.equal(s.form.dataset.dirty, 'false');
  } finally { s.restore(); }
});
test('late results cannot update a closed or replaced editor', async () => {
  let resolve;
  const s = fixture(() => new Promise((done) => { resolve = done; }));
  try {
    const pending = s.elements['#provider-search'].click();
    s.cleanup(); s.form.isConnected = false;
    resolve({ candidates: [{ id: 1, title: 'old' }] }); await pending;
    assert.equal(s.results.children.length, 0);
  } finally { s.restore(); }
});
test('Enter in provider search cannot submit the metadata form', async () => {
  let calls = 0, prevented = false;
  const s = fixture(async () => { calls++; return { candidates: [] }; });
  try {
    s.elements['#provider-query'].listeners.keydown({ key: 'Enter', preventDefault() { prevented = true; } });
    await Promise.resolve();
    assert.equal(prevented, true); assert.equal(calls, 1);
  } finally { s.restore(); }
});
test('empty fields start ticked with their values in the editor; existing values stay until ticked', async () => {
  const s = fixture(review({ description: 'provider', genre: 'Action' }));
  try {
    await opened(s);
    assert.equal(s.box('description').checked, false, 'an existing value starts unticked');
    assert.equal(s.form.elements.description.value, 'manual');
    assert.equal(s.box('genre').checked, true, 'an empty field starts ticked');
    assert.equal(s.form.elements.genre.value, 'Action', 'and its value is already in the editor');
    assert.equal(s.form.dataset.dirty, 'true', 'so closing asks before discarding it');
    s.tick('description', true);
    assert.equal(s.form.elements.description.value, 'provider');
    s.tick('description', false);
    assert.equal(s.form.elements.description.value, 'manual', 'unticking puts yours back');
    s.tick('genre', false);
    assert.equal(s.form.elements.genre.value, '');
    // An edit made after ticking is the operator's: unticking leaves it.
    s.tick('description', true); s.form.elements.description.value = 'typed after';
    s.tick('description', false);
    assert.equal(s.form.elements.description.value, 'typed after');
  } finally { s.restore(); }
});
test('Save imports the ticked values and chosen images through the server, then fills the image paths', async () => {
  const calls = [];
  review.stage = async (url, body) => { calls.push([url, body]); return { patch: { genre: 'Action', screenshot_path: 'media/aliens/thegamesdb/1/x-screenshot_path.png', player_count: 99 } }; };
  const s = fixture(async (url, body) => { if (!url.endsWith('/stage')) calls.push([url, body]); return review({ description: 'provider', genre: 'Action' }, [{ kind: 'boxart' }, { kind: 'screenshot' }])(url, body); });
  try {
    await opened(s);
    s.use(1, 'Screenshot').click();
    assert.deepEqual(Object.keys(s.board.chosen), ['screenshot_path']);
    assert.match(s.pending.at(-1), /1 value in the editor, 1 image to import/);
    const result = await s.cleanup.beforeSave();
    const stage = calls.find(([url]) => url.endsWith('/stage'));
    assert.deepEqual(stage, ['/api/v1/games/aliens/metadata/thegamesdb/stage', { id: 1, fields: ['genre'], images: [{ index: 1, field: 'screenshot_path' }] }]);
    assert.deepEqual(s.board.done, [['screenshot_path', 'media/aliens/thegamesdb/1/x-screenshot_path.png']]);
    assert.equal(s.form.elements.player_count.value, '', 'player counts are never imported');
    assert.deepEqual(result, { fields: ['genre'], images: ['screenshot_path'] });
    assert.equal(calls.filter(([url]) => !url.endsWith('/stage')).length, 2, 'no hidden metadata PUT');
  } finally { s.restore(); }
});
test('a value edited after ticking is saved as typed, not re-imported', async () => {
  const calls = [];
  review.stage = async (url, body) => { calls.push(body); return { patch: {} }; };
  const s = fixture(review({ genre: 'Action', manufacturer: 'Capcom' }));
  try {
    await opened(s);
    s.form.elements.genre.value = 'Run and gun';
    await s.cleanup.beforeSave();
    assert.deepEqual(calls[0].fields, ['manufacturer']);
    assert.equal(s.form.elements.genre.value, 'Run and gun');
  } finally { s.restore(); }
});
test('nothing chosen means no import request', async () => {
  let stages = 0;
  review.stage = async () => { stages++; return { patch: {} }; };
  const s = fixture(review({ description: 'provider' }));
  try {
    assert.equal(await s.cleanup.beforeSave(), null, 'before any review');
    await opened(s);
    assert.equal(s.cleanup.pending(), 0);
    assert.equal(await s.cleanup.beforeSave(), null);
    assert.equal(stages, 0);
  } finally { s.restore(); }
});
test('an image path changed during the import stops the save', async () => {
  let finish;
  review.stage = () => new Promise((resolve) => { finish = resolve; });
  const s = fixture(review({}, [{ kind: 'screenshot' }]));
  try {
    await opened(s);
    s.use(0, 'Screenshot').click();
    const saving = s.cleanup.beforeSave();
    s.form.elements.screenshot_path.value = 'media/aliens/mine.png';
    finish({ patch: { screenshot_path: 'media/aliens/thegamesdb/1/x.png' } });
    await assert.rejects(saving, /changed while importing/);
    assert.equal(s.form.elements.screenshot_path.value, 'media/aliens/mine.png');
    assert.deepEqual(s.board.done, []);
  } finally { s.restore(); }
});
test('an import that returns no path for a chosen image stops the save', async () => {
  review.stage = async () => ({ patch: { logo_path: 'media/aliens/thegamesdb/1/x.png' } });
  const s = fixture(review({}, [{ kind: 'screenshot' }]));
  try {
    await opened(s);
    s.use(0, 'Screenshot').click();
    await assert.rejects(s.cleanup.beforeSave(), /did not return the screenshot image/);
    assert.deepEqual(s.board.done, []);
  } finally { s.restore(); }
});
test('one image per slot and one slot per image; pressing again or Undo on the board unchooses', async () => {
  const s = fixture(review({}, [{ kind: 'banner' }, { kind: 'fanart' }]));
  try {
    await opened(s);
    s.use(0, 'Marquee').click();
    assert.equal(s.use(0, 'Marquee').attributes['aria-pressed'], 'true');
    s.use(1, 'Marquee').click();
    assert.equal(s.use(0, 'Marquee').attributes['aria-pressed'], 'false', 'the slot moved to the other image');
    assert.equal(s.use(1, 'Marquee').attributes['aria-pressed'], 'true');
    s.use(1, 'Logo').click();
    assert.deepEqual(Object.keys(s.board.chosen), ['logo_path'], 'the image moved to the other slot');
    s.use(1, 'Logo').click();
    assert.deepEqual(Object.keys(s.board.chosen), [], 'pressing again unchooses');
    s.use(0, 'Artwork').click();
    s.cleanup.forget('artwork_path');
    assert.equal(s.use(0, 'Artwork').attributes['aria-pressed'], 'false');
    assert.equal(s.cleanup.pending(), 0);
  } finally { s.restore(); }
});
test('every candidate image previews at once through the authenticated provider route', async () => {
  const requests = [];
  const fetch = async (url, options) => { requests.push([url, options]); return url.endsWith('/status') ? { ok: true, json: async () => ({ configured: true, last_live_monthly_allowance: null }) } : { ok: true, blob: async () => 'png' }; };
  const s = fixture(review({}, [{ kind: 'boxart' }, { kind: 'screenshot' }, { kind: 'clearlogo' }]), { fetch });
  try {
    await opened(s); await new Promise((resolve) => setImmediate(resolve));
    const previews = requests.filter(([url]) => url.endsWith('/image'));
    assert.deepEqual(previews.map(([, options]) => JSON.parse(options.body)), [{ id: 1, index: 0 }, { id: 1, index: 1 }, { id: 1, index: 2 }]);
    assert.equal(previews[0][1].headers.Authorization, 'Bearer test-only');
  } finally { s.restore(); }
});
test('the editor imports before saving and hands the modules a callable fetch', () => {
  const source = fs.readFileSync(require.resolve('../control-plane/server/static/admin/app.js'), 'utf8').replace(/\r\n/g, '\n');
  const save = source.slice(source.indexOf('async function saveGameMetadata('), source.indexOf('function metadataFromForm('));
  assert.ok(save.indexOf('cleanupMetadataProvider.beforeSave()') > 0);
  assert.ok(save.indexOf('cleanupMetadataProvider.beforeSave()') < save.indexOf('metadataFromForm(form)'), 'chosen imports are in the form before it is read');
  // The browser's fetch throws "Illegal invocation" when called as another object's method.
  assert.match(source, /const request = \(\.\.\.args\) => fetch\(\.\.\.args\);/);
  assert.doesNotMatch(source, /FourPlayMetadataEditor\.bind\([^)]*\bfetch,/);
  assert.doesNotMatch(source, /Apply approved choices/);
});
