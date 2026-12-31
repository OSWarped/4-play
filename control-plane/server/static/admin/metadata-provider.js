/* TheGamesDB in the game editor. Search, pick a match, then:
   - tick a value to put it in the editor (untick to put yours back);
   - choose images for the image board (image-board.js) with "Use as" buttons.
   Save metadata imports the chosen images and records the import (beforeSave), then
   saves the editor. Nothing is published before that, and player counts, controls and
   ROM identity are never imported. */
(function (root) {
  const descriptiveFields = ['sort_title', 'description', 'genre', 'release_year', 'manufacturer'];
  const imageFields = ['artwork_path', 'screenshot_path', 'marquee_path', 'logo_path'];
  const imageLabels = { screenshot_path: 'Screenshot', artwork_path: 'Artwork', marquee_path: 'Marquee', logo_path: 'Logo' };
  function searchTitle(title) { return String(title || '').replace(/\s*\([^)]*\)/g, '').trim(); }
  function defaultImageField(kind) {
    return ({ screenshot: 'screenshot_path', titlescreen: 'screenshot_path', clearlogo: 'logo_path', banner: 'marquee_path' })[kind] || 'artwork_path';
  }
  function approvedPatch(patch) {
    return Object.fromEntries(Object.entries(patch || {}).filter(([field]) => [...descriptiveFields, ...imageFields].includes(field)));
  }
  function label(field) { return field.replaceAll('_', ' '); }

  function bind(form, game, api) {
    const doc = root.document;
    const panel = form.querySelector('#provider-panel');
    const query = panel.querySelector('#provider-query');
    const results = panel.querySelector('#provider-results');
    const button = panel.querySelector('#provider-search');
    const readiness = panel.querySelector('#provider-status');
    const board = api.board || null;
    query.value = searchTitle(game.display_name || game.id);
    query.addEventListener('keydown', (event) => {
      if (event.key === 'Enter') { event.preventDefault(); if (!button.disabled) button.click(); }
    });
    let version = 0, busy = false;
    let review = null; // { id, request, values: field -> value, rows: field -> checkbox, previous: field -> value }
    const choices = new Map(); // image field -> { index, buttons }
    const urls = new Set();
    function clearImages() { for (const url of urls) root.URL.revokeObjectURL(url); urls.clear(); }
    const escape = api.escapeHtml;
    if (api.fetch && readiness) {
      api.fetch('/api/v1/metadata/thegamesdb/status', { headers: api.headers() }).then(async (response) => {
        if (!response.ok) throw new Error('Provider configuration could not be checked.');
        const status = await response.json();
        if (!form.isConnected) return;
        readiness.textContent = status.configured ? `TheGamesDB is configured on the server. Seven-day cache.${status.last_live_monthly_allowance === null ? '' : ` Last live monthly allowance: ${status.last_live_monthly_allowance} (not a fresh quota check).`}` : 'TheGamesDB is not configured. Set FOURPLAY_THEGAMESDB_API_KEY on the Linux server; do not enter that key in this browser.';
      }).catch((error) => { if (form.isConnected) readiness.textContent = String(error); });
    }
    function live(request) { return version === request && form.isConnected; }
    function errorMessage(error) { results.innerHTML = `<p class="pill bad">${escape(String(error))}</p>`; }
    function element(tag, properties = {}) { return Object.assign(doc.createElement(tag), properties); }
    function dirty() { form.dataset.dirty = 'true'; }

    // Ticked values whose editor field still holds TheGamesDB's value: an edit made
    // after ticking is the operator's own and is saved as typed.
    function tickedFields() {
      if (!review) return [];
      return [...review.rows].filter(([field, box]) => box.checked && form.elements[field]
        && form.elements[field].value === String(review.values[field])).map(([field]) => field);
    }
    function summary() {
      const fields = tickedFields().length, images = choices.size;
      const text = !fields && !images ? ''
        : `TheGamesDB: ${fields ? `${fields} ${fields === 1 ? 'value' : 'values'} in the editor` : ''}${fields && images ? ', ' : ''}${images ? `${images} ${images === 1 ? 'image' : 'images'} to import` : ''}. Save metadata to keep ${fields + images === 1 ? 'it' : 'them'}.`;
      if (review?.status) review.status.textContent = text;
      api.onPending?.(text);
    }
    function forget(field) {
      const choice = choices.get(field);
      if (!choice) return;
      choices.delete(field);
      for (const option of choice.buttons) option.setAttribute('aria-pressed', 'false');
      summary();
    }
    function resetReview() {
      for (const field of [...choices.keys()]) { board?.unchoose(field); forget(field); }
      review = null; summary();
    }

    button.addEventListener('click', async () => {
      if (busy) return;
      busy = true; button.disabled = true;
      const request = ++version; resetReview(); clearImages();
      results.textContent = 'Searching TheGamesDB Arcade catalog…';
      try {
        const response = await api.post('/api/v1/metadata/thegamesdb/search', { query: query.value.trim() });
        if (!live(request)) return;
        results.replaceChildren();
        results.append(element('p', { className: 'muted', textContent: `${response.note || ''} Choose a match to review. No metadata has changed.` }));
        for (const candidate of response.candidates || []) {
          const match = element('button', { type: 'button', textContent: `${candidate.title} · ${candidate.release_year || 'year unknown'} · Arcade · #${candidate.id}` });
          match.addEventListener('click', () => open(candidate.id)); results.append(match);
        }
        if (!response.candidates?.length) results.append('No arcade matches. Try a shorter title.');
      } catch (error) { if (live(request)) errorMessage(error); }
      finally { busy = false; button.disabled = false; }
    });

    function fieldRow(field, value) {
      const current = form.elements[field]?.value.trim() || '';
      const row = element('label', { className: 'provider-field' });
      const box = element('input', { type: 'checkbox', checked: !current });
      box.dataset.providerField = field;
      const text = element('span');
      text.append(element('strong', { textContent: label(field) }), element('small', { textContent: `Yours: ${current || '(empty)'}` }), element('span', { textContent: String(value) }));
      row.append(box, text);
      box.addEventListener('change', () => apply(field, box.checked));
      review.rows.set(field, box);
      return row;
    }
    // Ticking writes TheGamesDB's value into the editor; unticking restores the
    // operator's value, unless they have edited the field since.
    function apply(field, on) {
      const input = form.elements[field];
      if (!input || !review) return;
      const value = String(review.values[field]);
      if (on) {
        if (input.value !== value) review.previous.set(field, input.value);
        input.value = value;
      } else if (input.value === value) {
        input.value = review.previous.get(field) ?? '';
      }
      dirty(); summary();
    }

    function imageCard(image, index, request) {
      const card = element('div', { className: 'provider-image' });
      const preview = element('div', { className: 'provider-image-preview', textContent: 'Loading…' });
      const caption = element('p', { textContent: [image.kind, image.side].filter(Boolean).join(' · ') });
      const uses = element('div', { className: 'provider-image-uses', role: 'group' });
      uses.setAttribute('aria-label', `Use image ${index + 1} as`);
      let url = null;
      const buttons = imageFields.map((field) => {
        const option = element('button', { type: 'button', className: `secondary small${field === defaultImageField(image.kind) ? ' suggested' : ''}`, textContent: imageLabels[field] });
        option.setAttribute('aria-pressed', 'false');
        option.addEventListener('click', () => {
          if (choices.get(field)?.index === index) { board?.unchoose(field); forget(field); return; }
          // One image per slot, and one slot per image.
          for (const [other, choice] of [...choices]) if (other === field || choice.index === index) { board?.unchoose(other); forget(other); }
          choices.set(field, { index, buttons: [option] });
          option.setAttribute('aria-pressed', 'true');
          board?.choose(field, url, imageLabels[field]);
          dirty(); summary();
        });
        return option;
      });
      uses.append(element('span', { className: 'muted', textContent: 'Use as' }), ...buttons);
      card.append(preview, caption, uses);
      // Every candidate's thumbnail loads at once, so all of them can be compared.
      if (api.fetch) {
        api.fetch('/api/v1/metadata/thegamesdb/image', { method: 'POST', headers: { ...api.headers(), 'Content-Type': 'application/json' }, body: JSON.stringify({ id: review.id, index }) })
          .then(async (response) => {
            if (!response.ok) throw new Error(`Preview failed (${response.status}).`);
            const blob = await response.blob();
            if (!live(request)) return;
            url = root.URL.createObjectURL(blob); urls.add(url);
            preview.replaceChildren(element('img', { src: url, alt: `${image.kind} ${index + 1}` }));
            for (const [field, choice] of choices) if (choice.index === index) board?.choose(field, url, imageLabels[field]);
          })
          .catch((error) => { if (live(request)) preview.textContent = String(error.message || error); });
      }
      return card;
    }

    async function open(id) {
      if (busy) return;
      busy = true; button.disabled = true;
      const request = ++version; resetReview(); clearImages();
      results.textContent = 'Loading candidate metadata and artwork choices…';
      try {
        const candidate = await api.post('/api/v1/metadata/thegamesdb/review', { id });
        if (!live(request)) return;
        review = { id, request, values: {}, rows: new Map(), previous: new Map(), status: null };
        results.replaceChildren(
          element('h4', { textContent: `${candidate.title} · Arcade · TheGamesDB #${id}` }),
          element('p', { className: 'muted', textContent: 'Tick a value to put it in the editor; untick to put yours back. Choose images for the board above. Save metadata imports and publishes them. Player counts, controls and ROM identity are never imported.' }));
        const fields = element('div', { className: 'provider-fields' });
        for (const field of descriptiveFields) {
          const value = candidate.metadata?.[field];
          if (value === null || value === undefined || value === '') continue;
          review.values[field] = value;
          fields.append(fieldRow(field, value));
        }
        results.append(fields);
        // Empty fields start ticked, so their values are in the editor at once.
        for (const [field, box] of review.rows) if (box.checked) apply(field, true);
        const media = element('div', { className: 'provider-images' });
        for (const [index, image] of (candidate.images || []).entries()) media.append(imageCard(image, index, request));
        results.append(media);
        review.status = element('p', { className: 'provider-summary' });
        review.status.setAttribute('role', 'status');
        results.append(review.status);
        summary();
      } catch (error) { if (live(request)) errorMessage(error); }
      finally { busy = false; button.disabled = false; }
    }

    // Called by Save metadata before it saves: imports the chosen images (and records
    // the ticked values) through the server, then puts the imported paths in the
    // editor. Throws, so nothing is saved, if the editor changed meanwhile.
    async function beforeSave() {
      if (!review) return null;
      const fields = tickedFields();
      const images = [...choices].map(([field, choice]) => ({ index: choice.index, field }));
      if (!fields.length && !images.length) return null;
      const request = version;
      const expected = Object.fromEntries(images.map(({ field }) => [field, form.elements[field]?.value]));
      const staged = await api.post(`/api/v1/games/${encodeURIComponent(game.id)}/metadata/thegamesdb/stage`, { id: review.id, fields, images });
      if (!live(request)) throw new Error('The editor changed while importing. Nothing was saved.');
      if (Object.entries(expected).some(([field, value]) => form.elements[field]?.value !== value)) {
        throw new Error('An image path changed while importing. Nothing was saved; check the images and save again.');
      }
      const patch = approvedPatch(staged.patch);
      for (const { field } of images) {
        if (typeof patch[field] !== 'string') throw new Error(`TheGamesDB did not return the ${imageLabels[field].toLowerCase()} image. Nothing was saved.`);
      }
      for (const { field } of images) {
        if (board) board.imported(field, patch[field]); else form.elements[field].value = patch[field];
        forget(field);
      }
      return { fields, images: images.map(({ field }) => field) };
    }

    const cleanup = () => { version++; clearImages(); };
    cleanup.beforeSave = beforeSave;
    cleanup.forget = forget;
    cleanup.pending = () => tickedFields().length + choices.size;
    return cleanup;
  }
  const api = { bind, searchTitle, defaultImageField, approvedPatch, descriptiveFields, imageFields };
  root.FourPlayMetadataEditor = api;
  if (typeof module !== 'undefined' && module.exports) module.exports = api;
})(typeof window !== 'undefined' ? window : globalThis);
