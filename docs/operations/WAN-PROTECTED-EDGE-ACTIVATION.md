# Activate invitation-protected public HTTPS (media still closed)

Prerequisites confirmed by the operator: private TURN commissioning, application
credential delivery, enrollment configuration/token rotation, application
restarts, LAN gameplay, and all checks in `check-local-wan-edge.py --run` passed.
That includes actual local nginx/Rust invitation redemption, secure cookies,
origin/header restrictions, catalog/WAN ICE reads, runtime-host API denial,
seat/host-token refusal on the Admin API and immediate rejection after
revocation. This is **not** proof of internet media.

The control plane must already run the remote-Admin gate
([ADR-0008](../adr/ADR-0008-remote-admin-through-protected-edge.md)). Rebuild and
restart it before activating; otherwise the post-check finds the seat token
accepted through the edge and rolls back. To enable remote Admin, set a long random
`FOURPLAY_ADMIN_API_TOKEN` in the control plane's private environment, distinct
from the seat and runtime-host tokens, and restart it. Without it, remote Admin
stays disabled (every raw API call through the edge returns 401).

## Activate only the arcade website

On the Linux server:

```bash
cd ~/src/4-play
git pull --ff-only origin main
python3 tools/test-protected-edge-activation.py
sudo python3 deploy/nginx/activate-protected-edge.py --apply
```

The helper reruns the real local invitation gate before activation. That creates
and revokes one additional short-lived fixture invitation (retained for audit).
Do not run activation as a recurring monitor. No invitation or cookie is printed.

It accepts only the exact managed TLS staging or reviewed protected contents,
with the original root-owned enabled symlink. It atomically replaces only the
managed site's contents, checks `nginx -t`, reloads nginx, then verifies live HTTPS
asset access, required admission, the Admin page, token-protected Admin API
routes that refuse the seat and runtime-host tokens, and blocked runtime-host
routes. Validation,
reload or HTTP postcheck failure restores/reloads the previous known contents.
Unknown/customized files or links are refused instead of overwritten.

### Upgrading to the template without the old client pages (ADR-0012)

This template drops the old client pages and routes `/play`'s own scripts. The
running site and control plane must change together:

1. Build the control plane that serves `/play/seat.js` and test-start it on
   port 8091 as usual.
2. Restart `4play-control-plane.service`. From here until step 3 finishes,
   public `/play` cannot load its scripts: the old site does not route
   `/play/seat.js`. LAN `/play` on port 8080 already works.
3. Immediately run `sudo python3 deploy/nginx/activate-protected-edge.py
   --apply`. Its gate runs the new template against the restarted control
   plane, so it must come after step 2. If it fails, it restores the previous
   site; then either fix and rerun it, or restore the previous control-plane
   binary from `~/4play-backups/` and restart, so the old site and the old
   `/play` match again.

The live post-check then requires `/play`, `/play/seat.js`, `/play/app-logo.png`
and the tester page to return 200, `/` and `/client-v5?seat=lobby&game=tmnt` to
redirect to `/play` (the second keeping only `seat` and `game`), and the old
files and `/api/v1/attract` to return 404.

The managed filename stays `/etc/nginx/sites-available/4play-arcade-staging` and
the existing enabled symlink stays in place. After activation, its **contents**
are the protected candidate, not the staging page. Keeping one enabled entry
avoids a duplicate hostname/gap while switching. Do not infer status from the
filename, and do not rerun `prepare-public-edge.py` against the protected site.

The helper does not edit keys, other virtual hosts, application services,
certificates, UFW/router rules or the local-only TURN guard. Existing trivia and
other sites retain their configurations. Check those sites normally afterward.

## Browser check

On a phone with **Wi-Fi disabled**, visit:

`https://arcade.blakemilam.com/play` (before ADR-0012, `/client-v5`)

An uninvited browser should be sent to the invitation form. It must not see the
game catalog until it redeems a valid invitation. `/admin` loads its sign-in page,
and `/api/v1/games` returns 401 unless the Admin token is entered there.
Runtime-host routes such as `/api/v1/runtime-hosts/<id>/heartbeat` return 404.

For an owner-only login test, issue a fresh one-hour, one-browser invitation as
`blake` (no sudo). Use the code only in the browser form, never a URL or chat:

```bash
./target/release/4play-tester-access issue \
  --database "$HOME/.local/share/4play/tester-access/access.sqlite3" \
  --hours 1 --seats 1
```

Only this explicit `issue` command prints a secret. Entering it should allow the
catalog to load. Keep the test private and **do not start a game or invite other
testers yet**: external media is still blocked by design. This checkpoint is
website enrollment only. Public WAN signaling/media/firewall acceptance follows.

Report whether the invitation page appeared, login/catalog worked, private routes
were denied, and your existing sites/LAN still work. Never send the invitation.

The gate needs the application services, `4play-turn.service` and
`4play-turn-egress.service` to be active, plus the TURN nftables guard tables.
If they are not, `--apply` fails before changing anything, with only the
suppressed-details message. The relay units stay disabled at boot. With
`deploy/systemd/install-turn-boot-start.py --apply` installed
([ADR-0010](../adr/ADR-0010-turn-boot-start.md)), `4play-turn-boot.service`
starts the relay through its guarded checks after a reboot; check
`journalctl -b -u 4play-turn-boot.service` if it is not running. Without it,
start it first with
`sudo python3 deploy/systemd/start-local-only-turn.py --apply` (see
[browser access](../testing/WAN-BROWSER-ACCESS.md)). A host staged with the first
TURN egress policy must run its one-time egress policy upgrade
([ADR-0009](../adr/ADR-0009-turn-egress-owner-match.md)) before starting TURN.

## Immediate rollback

```bash
sudo python3 deploy/nginx/activate-protected-edge.py --apply --restore-staging
```

This restores the known 503 page using the same validation/reload transaction;
it does not require the application or invitation database to be healthy.
It takes the public site down. A failed `--apply` without a `ROLLBACK:` line
changed nothing, so do not run this to recover from one.
Keys, invitations, application configuration and media restrictions are retained.
If a rollback fails, stop and report the token-safe output; do not open media
ports or disable unrelated sites as a workaround.

## Status

No activation result for this step is recorded in the repository. The managed
configuration has since gained Client V5 routes, longer artwork timeouts for
cellular clients, and an in-place upgrade from the previous protected contents
(`activate-protected-edge.py`). On 2026-12-26 the edge was confirmed serving the
public site, with the root redirecting to `/client-v5`. On 2026-12-27 the live
site, which held the earlier draft Admin block, was replaced with the template.
`--apply` failed at the gate because the TURN services were inactive, so the
template was installed with the script's `switch(candidate(), verify_public)`,
and every live post-check passed. The same day the guarded relay was started
host-only and `tools/check-local-wan-edge.py --run` passed in full. The template
has since added `/api/v1/attract` to the Admin API allowlist, and `--apply`
installed it on 2026-12-27 at 10:17:49 with the TURN services running: the gate
passed, and `/api/v1/attract` then returned the remote gate's 401 through the
edge. The template has since added the exact `/play` routes (Client V6
browse); the site installed that day, sha256 `bf40e9f6...`, is an accepted
upgrade source. Deploy a control plane that serves `/play` **before** rerunning
`--apply`: the live post-check requires `/play` to return 200, and otherwise
restores the previous site. On 2026-12-29, with the control plane already
serving `/play` (port 8080 returned 200 for it with the check's headers),
`--apply` passed the gate, `/client-v4` and the readiness wait, then failed on
`/play` and rolled back to the previous site. The readiness wait polled
`/client-v4`, which the old and new configurations both serve, so it could pass
while nginx's old workers were still answering; an old worker then returned 404
for `/play`. The wait now polls `/play`, which only the new configuration
serves, for up to five seconds. Rerun with that fix, `--apply` installed the
template at 19:08:35 the same day: `/play` and its assets returned 200 through
the edge, `/play/unknown` returned 404, and the other routes behaved as before.
The phone browser check above is still outstanding. The template has since
dropped the old client pages (ADR-0012); the site installed on 2026-12-29,
sha256 `4b2e33e6...` (matched against `/etc/nginx/sites-available` on
2026-12-31), is the newest accepted upgrade source. On 2026-12-31 the first
`--apply` ran after a restart that had come back on the old control plane
(the new build had not been made); its gate found `/play/seat.js` missing and
it changed nothing. After the build at `9990b02`, the 09:12:29 restart and
`--apply` installed the template at 09:12:34 (sha256 `ca4c7fdd...`, equal to
the repository's). Through the edge `/` and the old pages answer `302` to
`/play`, `/play` and its assets 200, and the old files and `/api/v1/attract`
404. Build before restarting: `--apply` checks the running control plane. After running or rerunning activation, record
the outcome of the browser check in
[browser access](../testing/WAN-BROWSER-ACCESS.md).
