#!/usr/bin/env python3
"""Switch only the managed arcade site to invitation-protected HTTPS, with rollback.

No TURN guard, UFW/router, application service or unrelated nginx site changes.
The existing managed site filename/symlink is retained; only its exact known
contents are eligible for replacement. Public gameplay is not yet media-ready.
"""
import argparse
import importlib.util
import os
from pathlib import Path
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "deploy/systemd"))


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec); spec.loader.exec_module(module)
    return module


staging = load("protected_edge_staging", Path(__file__).with_name("prepare-public-edge.py"))
edge = load("protected_edge_checks", ROOT / "tools/check-local-wan-edge.py")
setup = load("protected_edge_enrollment", ROOT / "deploy/systemd/configure-wan-enrollment.py")


def run(args):
    return subprocess.run(args, check=True, capture_output=True, timeout=180)


def candidate():
    return Path(__file__).with_name("arcade-public.conf.example").read_bytes()


# The current Admin block, exactly as in arcade-public.conf.example.
ADMIN_BLOCK = b'''
    # Administration console. Its page and static assets need no credential
    # and keep the server-level headers above, which strip Authorization.
    location ^~ /admin/ { proxy_pass http://127.0.0.1:8080; }
    location = /admin { proxy_pass http://127.0.0.1:8080; }
    location = /health { proxy_pass http://127.0.0.1:8080; }

    # Admin API allowlist: exactly the raw routes the console calls; runtime-host
    # routes stay unreachable. Defining any proxy_set_header here discards ALL
    # server-level ones, so the full set is repeated; keep both lists in step.
    # The edge headers mark the request as remote, and the control plane then
    # accepts only FOURPLAY_ADMIN_API_TOKEN (never the seat or runtime-host token).
    location ~ ^/api/v1/(games(?:/[^/]+/metadata(?:/thegamesdb/stage)?)?|runtime-hosts|sessions|active-sessions|experimental/webrtc/status|sessions/cleanup-stale|sessions/[^/]+(?:/notes|/stop|/spectators(?:/[^/]+)?)?|admin/(?:tester-invitations(?:/[^/]+)?|game-imports(?:/.*)?|games/[^/]+/deletion)|metadata/thegamesdb/.*|assets/.*)$ {
        proxy_set_header Host arcade.blakemilam.com;
        include /etc/nginx/snippets/4play-wan-edge-key.conf;
        proxy_set_header X-4Play-Client-IP $remote_addr;
        proxy_set_header Authorization $http_authorization;
        proxy_set_header X-Forwarded-For "";
        proxy_set_header Forwarded "";
        proxy_set_header X-4Play-Browser-IP "";
        proxy_set_header X-4Play-Media-Profile "";
        proxy_set_header X-4Play-Admission-Hash "";
        # Asset uploads (10 MiB) and game-import chunks (4 MiB).
        client_max_body_size 11m;
        proxy_read_timeout 5m;
        send_timeout 5m;
        proxy_pass http://127.0.0.1:8080;
    }
'''

# The Admin block while Client V5's attract editor existed: the allowlist also
# held /api/v1/attract. The current block (without it) is byte for byte the
# block installed on 2026-12-27, before attract was added. Upgrade source only.
ATTRACT_ADMIN_BLOCK = ADMIN_BLOCK.replace(b"|active-sessions|", b"|active-sessions|attract|")
if ATTRACT_ADMIN_BLOCK == ADMIN_BLOCK:
    raise RuntimeError("ADMIN_BLOCK no longer names active-sessions")

# An earlier unreleased draft of the Admin block. Its API location dropped the
# server-level edge headers; accept it only so an edge running it can upgrade.
DRAFT_ADMIN_BLOCK = b'''
    # The administration console is public only at the TLS edge and still
    # requires its bearer token for every operation. Forward Authorization only
    # for this deliberately allowlisted surface; gameplay routes keep stripping it.
    location ^~ /admin/ {
        proxy_set_header Authorization $http_authorization;
        proxy_pass http://127.0.0.1:8080;
    }
    location = /admin {
        proxy_set_header Authorization $http_authorization;
        proxy_pass http://127.0.0.1:8080;
    }
    location = /health { proxy_pass http://127.0.0.1:8080; }
    location ~ ^/api/v1/(games(?:/[^/]+/metadata)?|runtime-hosts|sessions|active-sessions|experimental/webrtc/status|sessions/cleanup-stale|sessions/[^/]+(?:/notes|/stop|/spectators(?:/[^/]+)?)?|admin/(?:tester-invitations(?:/[^/]+)?|game-imports(?:/.*)?|games/[^/]+/deletion)|metadata/thegamesdb/.*|assets/.*)$ {
        proxy_set_header Authorization $http_authorization;
        proxy_read_timeout 5m;
        send_timeout 5m;
        proxy_pass http://127.0.0.1:8080;
    }
'''

# The site root and page routes before the old client pages were removed
# (ADR-0012), and the same parts of the current template.
ROOT_TO_V5 = b"    location = / { return 302 /client-v5; }\n"
ROOT_TO_PLAY = b"    location = / { return 302 /play; }\n"
PAGES_BLOCK = b"""    # Client V6, the only player page, and its scripts.
    location = /play { proxy_pass http://127.0.0.1:8080; }
    location = /play/ { proxy_pass http://127.0.0.1:8080; }
    location = /play/app.js { proxy_pass http://127.0.0.1:8080; }
    location = /play/styles.css { proxy_pass http://127.0.0.1:8080; }
    location = /play/seat.js { proxy_pass http://127.0.0.1:8080; }
    location = /play/input.js { proxy_pass http://127.0.0.1:8080; }
    location = /play/media.js { proxy_pass http://127.0.0.1:8080; }
    location = /play/spectator.js { proxy_pass http://127.0.0.1:8080; }
    location = /play/carousel.js { proxy_pass http://127.0.0.1:8080; }
    location = /play/app-logo.png {
        proxy_read_timeout 5m;
        send_timeout 5m;
        proxy_pass http://127.0.0.1:8080;
    }
    # The earlier public pages; the control plane redirects them to /play with
    # their game and seat.
    location = /client-v5 { proxy_pass http://127.0.0.1:8080; }
    location = /client-v5/ { proxy_pass http://127.0.0.1:8080; }
    location = /client-v4 { proxy_pass http://127.0.0.1:8080; }
    location = /client-v4/ { proxy_pass http://127.0.0.1:8080; }
    # The browser-seat API and tester sign-up keep their /client-v2 paths.
    location = /client-v2/bootstrap { proxy_pass http://127.0.0.1:8080; }
    location = /client-v2/webrtc-config { proxy_pass http://127.0.0.1:8080; }
    location = /client-v2/tester-access { proxy_pass http://127.0.0.1:8080; }
    location = /client-v2/tester-access.js { proxy_pass http://127.0.0.1:8080; }
    location = /client-v2/tester-access.css { proxy_pass http://127.0.0.1:8080; }
"""
OLD_PAGES_BLOCK = b"""    location = /client-v5 { proxy_pass http://127.0.0.1:8080; }
    location = /client-v5/ { proxy_pass http://127.0.0.1:8080; }
    location = /client-v5/experience.js { proxy_pass http://127.0.0.1:8080; }
    location = /client-v5/styles.css { proxy_pass http://127.0.0.1:8080; }
    location = /client-v5/app-logo.png {
        proxy_read_timeout 5m;
        send_timeout 5m;
        proxy_pass http://127.0.0.1:8080;
    }
    location = /play { proxy_pass http://127.0.0.1:8080; }
    location = /play/ { proxy_pass http://127.0.0.1:8080; }
    location = /play/app.js { proxy_pass http://127.0.0.1:8080; }
    location = /play/styles.css { proxy_pass http://127.0.0.1:8080; }
    location = /client-v4 { proxy_pass http://127.0.0.1:8080; }
    location = /client-v4/ { proxy_pass http://127.0.0.1:8080; }
    location = /client-v4/experience.js { proxy_pass http://127.0.0.1:8080; }
    location = /client-v4/styles.css { proxy_pass http://127.0.0.1:8080; }
    location = /client-v3/experience.js { proxy_pass http://127.0.0.1:8080; }
    location = /client-v3/styles.css { proxy_pass http://127.0.0.1:8080; }
    location = /client-v2/experience.js { proxy_pass http://127.0.0.1:8080; }
    location = /client-v2/styles.css { proxy_pass http://127.0.0.1:8080; }
    location = /client-v2/bootstrap { proxy_pass http://127.0.0.1:8080; }
    location = /client-v2/webrtc-config { proxy_pass http://127.0.0.1:8080; }
    location = /client-v2/tester-access { proxy_pass http://127.0.0.1:8080; }
    location = /client-v2/tester-access.js { proxy_pass http://127.0.0.1:8080; }
    location ~ ^/client/(app\\.js|input\\.js|media\\.js|spectator\\.js|carousel\\.js|styles\\.css)$ {
        proxy_pass http://127.0.0.1:8080;
    }
"""

# Client V6 browse (/play). Configs from before it lack exactly these lines.
PLAY_BLOCK = b"""    location = /play { proxy_pass http://127.0.0.1:8080; }
    location = /play/ { proxy_pass http://127.0.0.1:8080; }
    location = /play/app.js { proxy_pass http://127.0.0.1:8080; }
    location = /play/styles.css { proxy_pass http://127.0.0.1:8080; }
"""

LONG_LOGO = b"""    location = /client-v5/app-logo.png {
        proxy_read_timeout 5m;
        send_timeout 5m;
        proxy_pass http://127.0.0.1:8080;
    }
"""
SHORT_LOGO = b"    location = /client-v5/app-logo.png { proxy_pass http://127.0.0.1:8080; }\n"
ARTWORK_ASSETS = b"""    # Artwork can be several megabytes. Cellular clients may legitimately take
    # longer than the short API timeout without indicating a dead upstream.
    location ^~ /client-v2/api/assets/ {
        proxy_read_timeout 5m;
        send_timeout 5m;
        proxy_pass http://127.0.0.1:8080;
    }
"""


def replaced(config, old, new):
    if config.count(old) != 1:
        raise ValueError("arcade-public.conf.example no longer matches the upgrade history")
    return config.replace(old, new)


def before_removal():
    """The config live until the old client pages were removed (ADR-0012)."""
    config = replaced(candidate(), ROOT_TO_PLAY, ROOT_TO_V5)
    config = replaced(config, PAGES_BLOCK, OLD_PAGES_BLOCK)
    return replaced(config, ADMIN_BLOCK, ATTRACT_ADMIN_BLOCK)


def previous_candidates():
    """Earlier managed public configs, accepted only as upgrade sources."""
    removal = before_removal()
    before_play = replaced(removal, PLAY_BLOCK, b"")
    before_admin = replaced(before_play, ATTRACT_ADMIN_BLOCK, b"")
    before_artwork = replaced(replaced(before_admin, LONG_LOGO, SHORT_LOGO), ARTWORK_ASSETS, b"")
    admin_draft = replaced(before_play, ATTRACT_ADMIN_BLOCK, DRAFT_ADMIN_BLOCK)
    before_attract = replaced(before_play, ATTRACT_ADMIN_BLOCK, ADMIN_BLOCK)
    return (removal, before_play, before_admin, before_artwork, admin_draft, before_attract)


def preflight():
    for parent in (staging.SITE.parent, staging.ENABLED.parent):
        setup.delivery.stage.protected_ancestors(parent)
    metadata = staging.SITE.lstat()
    setup.delivery.stage.check_metadata(metadata)
    if metadata.st_size > 65536:
        raise ValueError("Unexpected managed site size")
    previous = staging.SITE.read_bytes()
    if previous not in (staging.render(True).encode(), candidate(), *previous_candidates()):
        raise ValueError("Unknown/customized arcade configuration")
    if not staging.ENABLED.is_symlink() or staging.ENABLED.readlink() != staging.SITE or staging.ENABLED.lstat().st_uid != 0:
        raise ValueError("Unknown enabled arcade site")
    return previous


# The newest route in the template. Only the new configuration serves it, so
# waiting for it shows nginx's new workers are answering.
NEWEST_PUBLIC_PATH = "/play/seat.js"


def verify_public():
    wait_for_status(200, NEWEST_PUBLIC_PATH)
    print("PASS: live protected client reached HTTP 200")
    for path in ("/play", "/play/seat.js", "/play/app-logo.png", "/client-v2/tester-access"):
        edge.require(edge.request(443, path), 200)
        print(f"PASS: live asset {path} returned 200")
    edge.require_play_redirect(edge.request(443, "/"))
    edge.require_play_redirect(edge.request(443, "/client-v5?seat=lobby&game=tmnt"), "seat=lobby&game=tmnt")
    print("PASS: the site root and the old V5 address redirect to /play")
    for path in ("/sessions/123/offer", "/api/v1/runtime-hosts/reference-linux/heartbeat",
                 "/client/app.js", "/client-v5/experience.js", "/api/v1/attract"):
        edge.require(edge.request(443, path), 404)
        print(f"PASS: blocked route {path} returned 404")
    edge.require(edge.request(443, "/admin"), 200)
    print("PASS: live admin returned 200")
    for path in ("/api/v1/games", "/api/v1/sessions", "/api/v1/admin/tester-invitations"):
        edge.require(edge.request(443, path), 401, "authentication_required")
        print(f"PASS: protected admin API {path} returned 401")
    edge.reject_service_tokens(443, setup)
    edge.require(edge.request(443, "/client-v2/bootstrap", method="POST", data={}), 401, "tester_access_required")
    print("PASS: live bootstrap requires tester access")
    edge.require(edge.request(443, "/client-v2/api/games"), 401, "tester_access_required")
    print("PASS: live client API requires tester access")
    print("PASS: live HTTPS serves client/login and token-protected admin while blocking runtime APIs")


def verify_staging():
    wait_for_status(503)
    print("PASS: public arcade HTTPS restored to staging 503")


def wait_for_status(status, path="/play"):
    # nginx reload is asynchronous; allow old workers a short handover window.
    # `path` must answer `status` only under the target configuration: a path
    # both configurations serve alike would pass while old workers still answer.
    deadline = time.monotonic() + 5
    while True:
        response = edge.request(443, path)
        if response[0] == status: return
        if time.monotonic() >= deadline: edge.require(response, status)
        time.sleep(.1)


def switch(target, verify):
    previous = preflight()
    if target not in (staging.render(True).encode(), candidate()):
        raise ValueError("Unknown target configuration")
    run(["/usr/sbin/nginx", "-t"])
    if target == previous:
        verify()
        return
    # atomic_write changes only the exact known managed site, never its symlink,
    # certificates, private snippet, other virtual hosts or application settings.
    try:
        staging.atomic_write(staging.SITE, target)
        run(["/usr/sbin/nginx", "-t"])
        run(["/usr/bin/systemctl", "reload", "nginx"])
        verify()
    except BaseException:
        # Refuse to overwrite a third party's concurrent modification.
        current = preflight()
        if current not in (previous, target):
            raise RuntimeError("Managed site changed during rollback") from None
        staging.atomic_write(staging.SITE, previous)
        run(["/usr/sbin/nginx", "-t"])
        run(["/usr/bin/systemctl", "reload", "nginx"])
        print("ROLLBACK: restored and reloaded the previous managed arcade configuration")
        raise


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--apply", action="store_true")
    parser.add_argument("--restore-staging", action="store_true")
    args = parser.parse_args()
    if not args.apply:
        print(__doc__)
        print("Plan only. --apply runs the local admission gate before switching; --apply --restore-staging rolls back.")
        return
    if sys.platform != "linux" or os.geteuid() != 0:
        parser.error("--apply requires sudo on the reference Linux server")
    previous = preflight()
    if args.restore_staging:
        switch(staging.render(True).encode(), verify_staging)
        return
    if previous == candidate():
        verify_public()
        print("Protected site already installed; no configuration changed")
        return
    # Reprove authentication with the real keys and app processes immediately
    # before public activation. No secret-bearing output is forwarded.
    run(["/usr/bin/python3", str(ROOT / "tools/check-local-wan-edge.py"), "--run"])
    print("PASS: real local HTTPS invitation/revocation gate reconfirmed")
    switch(candidate(), verify_public)
    print("Protected public client enabled. Media ports/guard unchanged; external gameplay is NOT ready yet.")


if __name__ == "__main__":
    try:
        main()
    except (Exception, KeyboardInterrupt):
        raise SystemExit("Protected edge operation failed; secret-bearing details suppressed. Check token-safe rollback output; do not open media ports.") from None
