# Admin artwork uploads

## Workflow

1. Open `/admin`, save the API token, and select a game in the catalog editor.
2. The **Images** board shows all four images at once (Screenshot, Artwork /
   flyer, Marquee, Logo), each with its preview, its path, **Upload…**,
   **Remove** and **Undo** (since 2026-12-31; before that, one upload form with a
   drop-down choosing the destination field).
3. Click **Upload…** on the slot and choose a file. It goes to
   `media/<game>/<slot>.<extension>`, for example `media/aliens/screenshot.jpg`;
   a different path can still be typed into the slot's path field. Confirm
   replacement only when you intend to overwrite an existing file.
4. **Remove** clears the slot's reference (the file stays on the server);
   **Undo** restores the saved one.
5. Click **Save metadata** to publish. Refresh `/play` to see it.

JPEG, PNG, GIF, WebP and SVG images are supported. The server serves content types
based on destination extensions: renaming a JPEG to `.svg` does not convert it.
The Admin validates declared file type/filename against the destination before
uploading. This is a usability check, not a full image-content decoder or scanner.
The limit is 10 MiB; the server route's body limit now matches that advertised
limit instead of Axum's default 2 MiB. Other API routes retain their default limits.

Previews and the overwrite check use the actual protected `/api/v1/assets/...`
endpoint and bearer headers, not the nonexistent `/assets/...` alias. No token
is placed in asset URLs. Directly opening a protected URL in a new browser tab
still requires authorization; in-page previews fetch with the saved token.

## Reference artwork repair — 2026-10-14

The provided `Downloads/4-Play Images` folders contained a flyer, screenshot and
logo for both Aliens and Killer Instinct. Six original files were uploaded under
their original filenames in `media/aliens/` and `media/kinst/`, after confirming
those exact destinations did not exist. Catalog screenshot/artwork/logo/marquee
references were updated; descriptions, player counts and slot metadata were kept.
Both screenshots returned HTTP 200 and `image/jpeg` after the change. Existing
assets, including previously mislabeled files, were preserved and not deleted.

The reported failure included JPEG bytes stored in Aliens `screenshot.svg`, which
was returned as `image/svg+xml`; the catalog still referenced it. The old Admin
preview/overwrite endpoint also returned 404 even when the API asset existed.
The repair uses correctly named files, not content-type guessing.

## Tests and activation

```powershell
node --test tools/test-admin-asset-upload.cjs tools/test-admin-image-board.cjs
cargo test -p control-plane-server -- --test-threads=1
```

`tools/test-admin-asset-upload.cjs` covers suggestions, extension mismatches,
path safety and size limits; `tools/test-admin-image-board.cjs` covers the board:
validation before any request, the authenticated existence check, a refused
overwrite keeping the file and reference, Remove and Undo, pending TheGamesDB
images and releasing previews. Rust tests include uploads above 2 MiB and rejection
above 10 MiB without creating the oversized file.

Image/catalog changes are live immediately. The Admin fixes are embedded in the
control-plane binary: after deployment/build, restart the control-plane service
between games and hard-refresh `/admin`:

```bash
sudo systemctl restart 4play-control-plane.service
```

No runtime-host restart or firewall change is needed.
