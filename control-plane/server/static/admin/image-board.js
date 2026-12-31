/* The game editor's image board: all four images on screen at once, each with its
   own preview, path, Upload, Remove and Undo. Nothing is published until Save
   metadata; Remove only clears the reference, never the file on the server. A
   TheGamesDB image chosen in the provider panel shows here as pending and is
   imported when the editor saves (metadata-provider.js). */
(function (root) {
  const SLOTS = [
    { field: 'screenshot_path', label: 'Screenshot', use: 'The cabinet screen and the details photo.' },
    { field: 'artwork_path', label: 'Artwork / flyer', use: 'The arcade flyer, and the photo when there is no screenshot.' },
    { field: 'marquee_path', label: 'Marquee', use: 'The lit sign above the cabinet.' },
    { field: 'logo_path', label: 'Logo', use: 'The title shown over the art.' },
  ];
  const FIELDS = SLOTS.map((slot) => slot.field);

  function markup(game, escape) {
    const metadata = game.metadata || {};
    return `<fieldset id="image-board" class="image-board">
      <legend>Images</legend>
      <p class="muted">Every image for this game. Upload or remove one here, or choose TheGamesDB artwork below; nothing is published until Save metadata. Removing an image keeps its file on the server.</p>
      <div class="image-slots">${SLOTS.map(({ field, label, use }) => `
        <section class="image-slot" data-image-slot="${field}">
          <header><strong>${escape(label)}</strong><small>${escape(use)}</small></header>
          <div class="image-slot-preview" data-slot-preview></div>
          <p class="image-slot-pending" data-slot-pending hidden>From TheGamesDB · imported when you save <button type="button" class="secondary small" data-slot-cancel>Cancel</button></p>
          <label class="image-slot-path"><span>File path</span>
            <input name="${field}" type="text" value="${escape(metadata[field] ?? '')}" placeholder="media/${escape(game.id)}/${field.replace('_path', '')}.png" /></label>
          <div class="image-slot-actions">
            <label class="button-like"><input type="file" accept="image/png,image/jpeg,image/gif,image/webp,image/svg+xml" data-slot-file />Upload…</label>
            <button type="button" class="secondary" data-slot-remove>Remove</button>
            <button type="button" class="secondary" data-slot-undo hidden>Undo</button>
          </div>
          <p class="image-slot-status" data-slot-status role="status"></p>
        </section>`).join('')}
      </div>
    </fieldset>`;
  }

  // Uploads one file into a slot: validate first, then an authenticated existence
  // check with a confirmation before any overwrite, then the PUT. Only this slot's
  // path changes, and only after the upload succeeds.
  async function upload({ gameId, field, file, input, deps }) {
    const Upload = deps.upload;
    const path = Upload.suggestedPath(gameId, field, file);
    Upload.validateUpload(path, file);
    const existing = await deps.fetch(Upload.assetUrl(path), { headers: deps.headers(), cache: 'no-store' });
    if (existing.ok) {
      if (!deps.confirm(`Replace the existing file?\n\n${path}\n\nThe file at that path is overwritten.`)) return { cancelled: true, path };
    } else if (existing.status !== 404) {
      throw new Error(`Could not check ${path} (${existing.status}).`);
    }
    await deps.putRaw(Upload.assetUrl(path), file);
    input.value = path;
    return { cancelled: false, path };
  }

  function bind(form, game, deps) {
    const saved = Object.fromEntries(FIELDS.map((field) => [field, game.metadata?.[field] ?? '']));
    const pending = new Map(); // field -> { url, label }
    const owned = new Set();
    const versions = new Map(); // field -> latest preview request
    let closed = false;
    const slots = new Map([...form.querySelectorAll('[data-image-slot]')].map((element) => [element.dataset.imageSlot, element]));
    const dirty = () => { form.dataset.dirty = 'true'; };

    function show(field, node) { slots.get(field).querySelector('[data-slot-preview]').replaceChildren(node); }
    function note(field, text) { slots.get(field).querySelector('[data-slot-status]').textContent = text; }
    function empty(field, text, detail) {
      const box = root.document.createElement('div'); box.className = 'image-slot-empty';
      const strong = root.document.createElement('strong'); strong.textContent = text; box.append(strong);
      if (detail) { const small = root.document.createElement('small'); small.textContent = detail; box.append(small); }
      show(field, box);
    }
    function image(field, url, alt) {
      const element = root.document.createElement('img'); element.src = url; element.alt = alt;
      show(field, element);
    }
    function own(url) { owned.add(url); return url; }

    async function refresh(field) {
      const slot = slots.get(field), input = form.elements[field];
      slot.querySelector('[data-slot-undo]').hidden = input.value.trim() === saved[field] && !pending.has(field);
      slot.querySelector('[data-slot-remove]').disabled = !input.value.trim() && !pending.has(field);
      slot.querySelector('[data-slot-pending]').hidden = !pending.has(field);
      slot.classList.toggle('pending', pending.has(field));
      if (pending.has(field)) {
        const choice = pending.get(field);
        if (choice.url) image(field, choice.url, `${choice.label} from TheGamesDB`); else empty(field, 'TheGamesDB image', 'Its preview is still loading.');
        return;
      }
      const path = input.value.trim();
      if (!path) { empty(field, 'No image'); return; }
      const request = (versions.get(field) || 0) + 1;
      versions.set(field, request);
      empty(field, 'Loading…');
      try {
        const response = await deps.fetch(deps.upload.assetUrl(path), { headers: deps.headers(), cache: 'no-store' });
        if (!response.ok) throw new Error(response.status === 404 ? 'The file is not on the server.' : `Preview failed (${response.status}).`);
        const blob = await response.blob();
        if (closed || versions.get(field) !== request) return;
        image(field, own(root.URL.createObjectURL(blob)), `${field.replace('_path', '')} preview`);
      } catch (error) {
        if (!closed && versions.get(field) === request) empty(field, 'Missing file', String(error.message || error));
      }
    }

    for (const [field, slot] of slots) {
      const input = form.elements[field];
      input.addEventListener('change', () => { note(field, ''); refresh(field); });
      slot.querySelector('[data-slot-file]').addEventListener('change', async (event) => {
        const file = event.target.files?.[0];
        event.target.value = '';
        if (!file) return;
        note(field, 'Uploading…');
        try {
          const result = await upload({ gameId: game.id, field, file, input, deps });
          if (result.cancelled) { note(field, 'Upload cancelled; the existing file was kept.'); return; }
          pending.delete(field); dirty();
          note(field, `Uploaded to ${result.path}. Save metadata to keep it.`);
          refresh(field);
        } catch (error) { note(field, String(error.message || error)); }
      });
      slot.querySelector('[data-slot-remove]').addEventListener('click', () => {
        pending.delete(field); input.value = ''; dirty();
        note(field, 'Removed when you save. The file stays on the server.');
        refresh(field);
      });
      slot.querySelector('[data-slot-undo]').addEventListener('click', () => {
        pending.delete(field); input.value = saved[field]; deps.onUndo?.(field);
        note(field, ''); refresh(field);
      });
      slot.querySelector('[data-slot-cancel]').addEventListener('click', () => {
        pending.delete(field); deps.onUndo?.(field); note(field, ''); refresh(field);
      });
      refresh(field);
    }

    return {
      // A TheGamesDB image waiting to be imported into a slot.
      choose(field, url, label) {
        if (!slots.has(field)) return;
        pending.set(field, { url, label }); dirty();
        note(field, ''); refresh(field);
      },
      unchoose(field) { if (pending.delete(field)) refresh(field); },
      chosen(field) { return pending.get(field) || null; },
      // After the import: the slot now holds the imported file's path.
      imported(field, path) { pending.delete(field); form.elements[field].value = path; refresh(field); },
      refresh,
      cleanup() { closed = true; for (const url of owned) root.URL.revokeObjectURL(url); owned.clear(); },
    };
  }

  const api = { SLOTS, FIELDS, markup, upload, bind };
  root.FourPlayImageBoard = api;
  if (typeof module !== 'undefined' && module.exports) module.exports = api;
})(typeof window !== 'undefined' ? window : globalThis);
