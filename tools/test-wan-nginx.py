"""Isolated nginx TLS routing/header tests. Never modifies or reloads live nginx."""
import http.server
import json
import re
from pathlib import Path
import shutil
import socket
import ssl
import subprocess
import tempfile
import threading
import time
import unittest
import urllib.error
import urllib.request

SOURCE = Path(__file__).resolve().parents[1] / "deploy/nginx/arcade-public.conf.example"
# Raw API paths the Admin console calls (static/admin/*.js); all must pass the edge.
ADMIN_API_PATHS = [
    "/api/v1/games", "/api/v1/games/aliens/metadata", "/api/v1/games/aliens/metadata/thegamesdb/stage",
    "/api/v1/runtime-hosts", "/api/v1/sessions", "/api/v1/active-sessions",
    "/api/v1/sessions/cleanup-stale",
    "/api/v1/experimental/webrtc/status", "/api/v1/sessions/s1", "/api/v1/sessions/s1/notes",
    "/api/v1/sessions/s1/stop", "/api/v1/sessions/s1/spectators", "/api/v1/sessions/s1/spectators/g1",
    "/api/v1/admin/tester-invitations", "/api/v1/admin/tester-invitations/i1", "/api/v1/admin/game-imports",
    "/api/v1/admin/game-imports/j1/files/f1/0", "/api/v1/admin/games/aliens/deletion",
    "/api/v1/metadata/thegamesdb/search", "/api/v1/assets/media/aliens/logo.png",
]
# Runtime-host and signaling routes must never be reachable through the edge.
BLOCKED_API_PATHS = [
    "/api/v1/runtime-hosts/reference-linux", "/api/v1/runtime-hosts/reference-linux/heartbeat",
    "/api/v1/runtime-hosts/reference-linux/catalog", "/api/v1/runtime-hosts/reference-linux/sessions",
    "/api/v1/runtime-hosts/reference-linux/sessions/s1/state", "/api/v1/sessions/s1/webrtc/offer",
    "/api/v1/sessions/s1/player-slots/1/release", "/api/v1/experimental/webrtc/test-pattern/offer",
    "/api/v1/games/aliens", "/api/v1",
    # Client V5's attract settings were removed with it (ADR-0012).
    "/api/v1/attract",
]


def locations(config):
    """(match, body) for every location block, assuming the file's simple brace layout."""
    found, index = [], 0
    while (start := config.find("location ", index)) >= 0:
        open_brace = config.index("{", start)
        depth, end = 0, open_brace
        for end in range(open_brace, len(config)):
            depth += {"{": 1, "}": -1}.get(config[end], 0)
            if depth == 0: break
        found.append((config[start + 9:open_brace].strip(), config[open_brace + 1:end]))
        index = end + 1
    return found


def header_names(text):
    return {line.split()[1].lower() for line in text.splitlines()
            if line.strip().startswith("proxy_set_header ")}


class NginxTests(unittest.TestCase):
    def test_candidate_never_proxies_unscoped_routes(self):
        config = SOURCE.read_text(encoding="utf-8")
        self.assertNotIn("location / { proxy_pass", config)
        self.assertIn("location / { return 404; }", config)
        self.assertNotIn("$request ", config)
        self.assertNotIn("$request_uri $status", config)
        self.assertIn('proxy_set_header Authorization "";', config)

    def test_admin_api_location_repeats_every_server_level_header(self):
        # nginx drops ALL inherited proxy_set_header directives in a location that
        # defines any, so a partial list silently stops overwriting forged headers.
        config = SOURCE.read_text(encoding="utf-8")
        server = config[config.index("listen 443 ssl;"):]
        blocks = locations(server)
        top_level = server
        for _match, body in blocks: top_level = top_level.replace(body, "")
        inherited = header_names(top_level) | {"x-4play-edge-key"}
        self.assertIn("include /etc/nginx/snippets/4play-wan-edge-key.conf;", top_level)
        overriding = [(match, body) for match, body in blocks if "proxy_set_header" in body]
        self.assertEqual([match for match, _ in overriding], [next(m for m, _ in blocks if m.startswith("~ ^/api/v1/"))])
        match, body = overriding[0]
        names = header_names(body)
        if "include /etc/nginx/snippets/4play-wan-edge-key.conf;" in body: names.add("x-4play-edge-key")
        self.assertEqual(names, inherited)
        self.assertIn("proxy_set_header Authorization $http_authorization;", body)
        self.assertIn("client_max_body_size 11m;", body)
        for match, body in blocks:
            if match in ("^~ /admin/", "= /admin"):
                self.assertNotIn("Authorization", body, "the console page needs no credential")

    def test_admin_api_allowlist_matches_console_routes_only(self):
        config = SOURCE.read_text(encoding="utf-8")
        api = next(match for match, _ in locations(config) if match.startswith("~ ^/api/v1/"))
        pattern = re.compile(api[2:])
        for path in ADMIN_API_PATHS:
            self.assertRegex(path, pattern)
        for path in BLOCKED_API_PATHS:
            self.assertNotRegex(path, pattern)

    def test_every_api_path_in_the_admin_console_passes_the_edge(self):
        # A route added to Admin without the allowlist would 404 only through the
        # edge (as /api/v1/attract once did), so read the paths from the console itself.
        config = SOURCE.read_text(encoding="utf-8")
        pattern = re.compile(next(match for match, _ in locations(config) if match.startswith("~ ^/api/v1/"))[2:])
        admin = Path(__file__).resolve().parents[1] / "control-plane/server/static/admin"
        found = set()
        for script in admin.glob("*.js"):
            for literal in re.findall(r"[\"'`](/api/v1/[^\"'` ?]*)", script.read_text(encoding="utf-8")):
                path = re.sub(r"\$\{[^}]*\}", "x", literal)
                found.add(path + "x" if path.endswith("/") else path)
        self.assertNotIn("/api/v1/attract", found)
        self.assertGreater(len(found), 20)
        for path in sorted(found):
            self.assertRegex(path, pattern, f"Admin calls {path}, which the edge would block")

    def test_root_opens_play(self):
        config = SOURCE.read_text(encoding="utf-8")
        self.assertIn("location = / { return 302 /play; }", config)
        # The redirect target must itself be proxied, or the root would land on a 404.
        self.assertIn("location = /play { proxy_pass http://127.0.0.1:8080; }", config)

    def test_play_is_proxied_by_exact_paths_and_the_old_pages_are_gone(self):
        config = SOURCE.read_text(encoding="utf-8")
        for path in ("/play", "/play/", "/play/app.js", "/play/styles.css", "/play/seat.js", "/play/input.js",
                     "/play/media.js", "/play/spectator.js", "/play/carousel.js"):
            self.assertIn(f"location = {path} {{ proxy_pass http://127.0.0.1:8080; }}", config)
        self.assertIn("location = /play/app-logo.png {", config)
        # Exact matches only: no prefix route may expose other /play paths.
        self.assertNotRegex(config, r"location (\^~ |~ )?/play")
        # The old V4 and V5 addresses reach the control plane only to be redirected;
        # no earlier client's files or the shared /client/ scripts are routed.
        for path in ("/client-v5", "/client-v5/", "/client-v4", "/client-v4/"):
            self.assertIn(f"location = {path} {{ proxy_pass http://127.0.0.1:8080; }}", config)
        self.assertNotRegex(config, r"/client-v[2-5]/(experience\.js|styles\.css|app-logo\.png)|/client/|/client-v3|/webrtc-test")

    def test_live_isolated_tls_route_allowlist_and_edge_headers(self):
        nginx = shutil.which("nginx") or ("/usr/sbin/nginx" if Path("/usr/sbin/nginx").is_file() else None)
        openssl = shutil.which("openssl")
        if not nginx or not openssl:
            self.skipTest("Linux nginx/openssl required")

        class Backend(http.server.BaseHTTPRequestHandler):
            def do_PUT(self):
                self.rfile.read(int(self.headers.get("Content-Length", 0)))
                self.do_GET()

            def do_GET(self):
                encoded = json.dumps(dict(self.headers)).encode()
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(encoded)

            def log_message(self, *_args): pass

        def port():
            with socket.socket() as listener:
                listener.bind(("127.0.0.1", 0))
                return listener.getsockname()[1]

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            backend = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Backend)
            thread = threading.Thread(target=backend.serve_forever, daemon=True)
            thread.start()
            process = None
            try:
                subprocess.run([openssl, "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
                    "-subj", "/CN=localhost", "-keyout", str(root / "key.pem"), "-out", str(root / "cert.pem")],
                    check=True, capture_output=True, timeout=20)
                snippet = root / "edge.conf"
                snippet.write_text('proxy_set_header X-4Play-Edge-Key "test-edge-key";\n', encoding="utf-8")
                tls_port = port()
                text = SOURCE.read_text(encoding="utf-8").replace("listen 80;", f"listen 127.0.0.1:{port()};")
                text = text.replace("listen 443 ssl;", f"listen 127.0.0.1:{tls_port} ssl;")
                text = text.replace("/etc/letsencrypt/live/arcade.blakemilam.com/fullchain.pem", (root/"cert.pem").as_posix())
                text = text.replace("/etc/letsencrypt/live/arcade.blakemilam.com/privkey.pem", (root/"key.pem").as_posix())
                text = text.replace("/etc/nginx/snippets/4play-wan-edge-key.conf", snippet.as_posix())
                text = text.replace("/var/log/nginx/4play-wan-access.log", (root/"access.log").as_posix())
                text = text.replace("/var/log/nginx/4play-wan-error.log", (root/"error.log").as_posix())
                text = text.replace("http://127.0.0.1:8080", f"http://127.0.0.1:{backend.server_port}")
                config = root / "nginx.conf"
                # Keep every temp folder private: the defaults are the live nginx's
                # /var/lib/nginx folders, which a sudo run would take from www-data.
                temp = "".join(f"{name}_temp_path {root.as_posix()}/{name}-temp;\n"
                               for name in ("client_body", "proxy", "fastcgi", "uwsgi", "scgi"))
                config.write_text(f"daemon off;\nerror_log stderr;\npid {root.as_posix()}/nginx.pid;\nevents {{}}\nhttp {{\naccess_log off;\n{temp}{text}\n}}\n", encoding="utf-8")
                process = subprocess.Popen([nginx, "-e", "stderr", "-p", str(root), "-c", str(config)], stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
                # Only this throwaway self-signed fixture disables certificate validation.
                context = ssl._create_unverified_context()
                deadline = time.monotonic() + 8
                while True:
                    try:
                        with socket.create_connection(("127.0.0.1", tls_port), timeout=.2): break
                    except OSError:
                        if time.monotonic() >= deadline: self.fail("Isolated nginx failed to start")
                        time.sleep(.05)
                for path in ["/client", "/client/app.js", "/client-v5/experience.js", "/webrtc-test", "/api/v1/attract",
                             "/client-v4/unknown", "/play/unknown", "/play/app.json", "/sessions/123/offer", "/api/v1/runtime-hosts/reference-linux/heartbeat"]:
                    with self.assertRaises(urllib.error.HTTPError) as error:
                        urllib.request.urlopen(f"https://127.0.0.1:{tls_port}{path}", context=context, timeout=3)
                    self.assertEqual(error.exception.code, 404)
                forged = {"X-4Play-Edge-Key":"forged", "X-4Play-Client-IP":"8.8.8.8", "Forwarded":"for=8.8.8.8",
                          "X-Forwarded-For":"8.8.8.8", "X-4Play-Browser-IP":"8.8.8.8",
                          "X-4Play-Media-Profile":"wan", "X-4Play-Admission-Hash":"forged"}
                for path in ADMIN_API_PATHS:
                    request = urllib.request.Request(f"https://127.0.0.1:{tls_port}{path}",
                        headers={**forged, "Authorization": "Bearer admin-fixture"})
                    with urllib.request.urlopen(request, context=context, timeout=3) as response:
                        headers = {k.lower():v for k,v in json.load(response).items()}
                    self.assertEqual(headers["authorization"], "Bearer admin-fixture", path)
                    self.assertEqual(headers["host"], "arcade.blakemilam.com")
                    self.assertEqual(headers["x-4play-edge-key"], "test-edge-key")
                    self.assertEqual(headers["x-4play-client-ip"], "127.0.0.1")
                    for name in ["forwarded", "x-forwarded-for", "x-4play-browser-ip", "x-4play-media-profile", "x-4play-admission-hash"]:
                        self.assertNotIn(name, headers, path)
                for path in BLOCKED_API_PATHS:
                    with self.assertRaises(urllib.error.HTTPError) as error:
                        urllib.request.urlopen(f"https://127.0.0.1:{tls_port}{path}", context=context, timeout=3)
                    self.assertEqual(error.exception.code, 404, path)
                request = urllib.request.Request(f"https://127.0.0.1:{tls_port}/admin",
                    headers={**forged, "Authorization": "Bearer admin-fixture"})
                with urllib.request.urlopen(request, context=context, timeout=3) as response:
                    headers = {k.lower():v for k,v in json.load(response).items()}
                self.assertNotIn("authorization", headers)
                self.assertEqual(headers["x-4play-edge-key"], "test-edge-key")
                upload = f"https://127.0.0.1:{tls_port}/api/v1/assets/media/aliens/logo.png"
                for size, accepted in [(10 * 1024 * 1024, True), (12 * 1024 * 1024, False)]:
                    request = urllib.request.Request(upload, data=b"\0" * size, method="PUT",
                        headers={"Authorization": "Bearer admin-fixture"})
                    if accepted:
                        with urllib.request.urlopen(request, context=context, timeout=10) as response:
                            self.assertEqual(response.status, 200)
                    else:
                        with self.assertRaises(urllib.error.HTTPError) as error:
                            urllib.request.urlopen(request, context=context, timeout=10)
                        self.assertEqual(error.exception.code, 413)
                for path in ["/client-v4", "/client-v5", "/play", "/play/", "/play/app.js", "/play/styles.css", "/play/seat.js",
                             "/play/app-logo.png", "/client-v2/tester-access", "/client-v2/tester-access.css", "/client-v2/api/games"]:
                    request = urllib.request.Request(f"https://127.0.0.1:{tls_port}{path}", headers={
                        "Authorization":"Bearer should-not-pass", "X-4Play-Edge-Key":"forged", "X-4Play-Client-IP":"8.8.8.8",
                        "Forwarded":"for=8.8.8.8", "X-Forwarded-For":"8.8.8.8", "X-4Play-Media-Profile":"wan"})
                    with urllib.request.urlopen(request, context=context, timeout=3) as response:
                        headers = {k.lower():v for k,v in json.load(response).items()}
                    self.assertEqual(headers["host"], "arcade.blakemilam.com")
                    self.assertEqual(headers["x-4play-edge-key"], "test-edge-key")
                    self.assertEqual(headers["x-4play-client-ip"], "127.0.0.1")
                    for name in ["authorization", "forwarded", "x-forwarded-for", "x-4play-media-profile"]:
                        self.assertNotIn(name, headers)
            finally:
                if process:
                    process.terminate()
                    process.communicate(timeout=8)
                backend.shutdown()
                backend.server_close()
                thread.join(timeout=3)


if __name__ == "__main__": unittest.main()
