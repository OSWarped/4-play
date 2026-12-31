"""Exact-target nginx activation/rollback tests; never touches live nginx."""
import contextlib
import importlib.util
import io
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("protected_activation", ROOT / "deploy/nginx/activate-protected-edge.py")
activation = importlib.util.module_from_spec(spec); spec.loader.exec_module(activation)


@unittest.skipUnless(os.name == "posix", "Linux symlink semantics required")
class ActivationTests(unittest.TestCase):
    @contextlib.contextmanager
    def fixture(self):
        with tempfile.TemporaryDirectory() as temporary, contextlib.ExitStack() as stack:
            root = Path(temporary)
            site, enabled = root / "site", root / "enabled"
            site.write_bytes(activation.staging.render(True).encode()); enabled.symlink_to(site)
            marker = root / "unrelated"; marker.write_bytes(b"keep")
            for name, value in (("SITE", site), ("ENABLED", enabled)):
                stack.enter_context(patch.object(activation.staging, name, value))
            # Fixture ownership substitutes for the real root metadata checks.
            def preflight():
                if not enabled.is_symlink() or enabled.readlink() != site: raise ValueError("wrong link")
                content = site.read_bytes()
                if content not in (activation.staging.render(True).encode(), activation.candidate()): raise ValueError("unknown config")
                return content
            stack.enter_context(patch.object(activation, "preflight", side_effect=preflight))
            run = stack.enter_context(patch.object(activation, "run"))
            yield site, enabled, marker, run

    def test_activation_preserves_other_files_link_and_private_keys(self):
        with self.fixture() as (site, enabled, marker, run):
            verify = unittest.mock.Mock()
            activation.switch(activation.candidate(), verify)
            self.assertEqual(site.read_bytes(), activation.candidate())
            self.assertEqual(enabled.readlink(), site); self.assertEqual(marker.read_bytes(), b"keep")
            verify.assert_called_once()
            self.assertEqual([call.args[0] for call in run.call_args_list], [
                ["/usr/sbin/nginx", "-t"], ["/usr/sbin/nginx", "-t"], ["/usr/bin/systemctl", "reload", "nginx"]])

    def test_syntax_reload_and_postcheck_failures_restore_staging(self):
        for failure in (2, 3, "postcheck"):
            with self.subTest(failure=failure), self.fixture() as (site, enabled, marker, run), contextlib.redirect_stdout(io.StringIO()):
                calls = 0
                def command(_args):
                    nonlocal calls
                    calls += 1
                    if calls == failure: raise RuntimeError("fixture")
                run.side_effect = command
                verify = unittest.mock.Mock(side_effect=RuntimeError("postcheck") if failure == "postcheck" else None)
                with self.assertRaises(RuntimeError): activation.switch(activation.candidate(), verify)
                self.assertEqual(site.read_bytes(), activation.staging.render(True).encode())
                self.assertEqual(enabled.readlink(), site); self.assertEqual(marker.read_bytes(), b"keep")
                self.assertEqual(run.call_args_list[-1].args[0], ["/usr/bin/systemctl", "reload", "nginx"])

    def test_initial_nginx_failure_leaves_files_untouched(self):
        with self.fixture() as (site, _, _, run):
            run.side_effect = RuntimeError("existing nginx failure")
            with self.assertRaises(RuntimeError): activation.switch(activation.candidate(), lambda: None)
            self.assertEqual(site.read_bytes(), activation.staging.render(True).encode())

    def test_idempotence_and_explicit_rollback(self):
        with self.fixture() as (site, _, _, run):
            activation.switch(activation.candidate(), lambda: None)
            run.reset_mock()
            activation.switch(activation.candidate(), lambda: None)
            self.assertEqual(run.call_count, 1)  # syntax check only; no reload
            activation.switch(activation.staging.render(True).encode(), lambda: None)
            self.assertEqual(site.read_bytes(), activation.staging.render(True).encode())

    def test_unknown_configuration_and_wrong_link_refuse_all_mutation(self):
        for broken in ("config", "link"):
            with self.fixture() as (site, enabled, marker, run):
                if broken == "config": site.write_bytes(b"custom")
                else: enabled.unlink(); enabled.symlink_to(marker)
                before = site.read_bytes()
                with self.assertRaises(ValueError): activation.switch(activation.candidate(), lambda: None)
                self.assertEqual(site.read_bytes(), before); run.assert_not_called()


class UpgradeHistoryTests(unittest.TestCase):
    # sha256 of the protected site installed on the reference host on 2026-12-27
    # (before /api/v1/attract was allowed). It must stay an accepted upgrade source.
    INSTALLED_2026_12_27 = "3e49419a4a0ab36aac3196cdbd04f8d7ee6b8e61171c8c51d7a1e06ecc6179f4"
    # sha256 of the site live on the reference host before /play was added (it
    # allows attract and serves Client V5 at the root).
    LIVE_BEFORE_PLAY = "bf40e9f624c17888511654ced6db442ca1dd9150ddf8dd9aa20f53b06d1caa3a"
    # sha256 of the site installed on the reference host until the old client
    # pages were removed (checked against /etc/nginx/sites-available on 2026-12-31).
    LIVE_BEFORE_REMOVAL = "4b2e33e647feb87a7c1d0c2e2a3bdd170da33e16090dced4abc4e2a772dba582"

    def setUp(self):
        # Compare the stored LF bytes, as on the Linux host; a Windows checkout may
        # convert the template to CRLF.
        lf = activation.candidate().replace(b"\r\n", b"\n")
        patcher = patch.object(activation, "candidate", lambda: lf)
        patcher.start(); self.addCleanup(patcher.stop)

    def test_the_installed_site_is_an_accepted_upgrade_source(self):
        import hashlib
        digests = [hashlib.sha256(config).hexdigest() for config in activation.previous_candidates()]
        self.assertIn(self.INSTALLED_2026_12_27, digests)
        self.assertNotEqual(hashlib.sha256(activation.candidate()).hexdigest(), self.INSTALLED_2026_12_27)

    def test_the_site_live_before_the_removal_is_the_newest_upgrade_source(self):
        import hashlib
        removal = activation.previous_candidates()[0]
        self.assertEqual(hashlib.sha256(removal).hexdigest(), self.LIVE_BEFORE_REMOVAL)
        self.assertEqual(removal, activation.before_removal())
        self.assertIn(b"return 302 /client-v5;", removal)
        self.assertNotEqual(removal, activation.candidate())

    def test_the_site_live_before_play_is_an_accepted_upgrade_source(self):
        import hashlib
        before_play = activation.previous_candidates()[1]
        self.assertEqual(hashlib.sha256(before_play).hexdigest(), self.LIVE_BEFORE_PLAY)
        self.assertNotIn(b"/play", before_play)

    def test_page_blocks_match_the_template_and_the_site_before_the_removal(self):
        self.assertEqual(activation.candidate().count(activation.PAGES_BLOCK), 1)
        self.assertEqual(activation.candidate().count(activation.ROOT_TO_PLAY), 1)
        for path in (b"/play", b"/play/", b"/play/app.js", b"/play/styles.css", b"/play/seat.js", b"/play/input.js",
                     b"/play/media.js", b"/play/spectator.js", b"/play/carousel.js",
                     b"/client-v5", b"/client-v4", b"/client-v2/tester-access.css"):
            self.assertIn(b"location = " + path + b" ", activation.PAGES_BLOCK)
        # The old pages' own files and the shared /client/ scripts are gone.
        for removed in (b"/client-v5/experience.js", b"/client-v4/styles.css", b"/client-v3/", b"/client-v2/experience.js",
                        b"^/client/", b"return 302 /client-v5"):
            self.assertNotIn(removed, activation.candidate())
        removal = activation.previous_candidates()[0]
        self.assertEqual(removal.count(activation.PLAY_BLOCK), 1)
        self.assertEqual(removal.count(activation.OLD_PAGES_BLOCK), 1)
        # Every earlier upgrade source predates /play and the new page block.
        for config in activation.previous_candidates():
            self.assertNotIn(activation.PAGES_BLOCK, config)
        for config in activation.previous_candidates()[1:]:
            self.assertNotIn(activation.PLAY_BLOCK, config)

    def test_admin_block_matches_the_template_without_attract(self):
        self.assertEqual(activation.candidate().count(activation.ADMIN_BLOCK), 1)
        self.assertNotIn(b"attract", activation.ADMIN_BLOCK)
        self.assertIn(b"|attract|", activation.ATTRACT_ADMIN_BLOCK)
        self.assertEqual(activation.previous_candidates()[0].count(activation.ATTRACT_ADMIN_BLOCK), 1)


class ReloadWaitTests(unittest.TestCase):
    """nginx reloads asynchronously: old workers may answer for a moment."""

    def test_the_newest_path_tells_the_target_from_every_upgrade_source(self):
        path = activation.NEWEST_PUBLIC_PATH.encode()
        route = b"location = " + path + b" { proxy_pass http://127.0.0.1:8080; }"
        lf = activation.candidate().replace(b"\r\n", b"\n")
        with patch.object(activation, "candidate", lambda: lf):
            self.assertIn(route, activation.candidate())
            for config in activation.previous_candidates():
                self.assertNotIn(route, config)
        self.assertNotIn(route, activation.staging.render(True).encode())

    def test_public_verification_waits_for_the_newest_path(self):
        with patch.object(activation, "wait_for_status", side_effect=RuntimeError("stop")) as wait, contextlib.redirect_stdout(io.StringIO()):
            with self.assertRaisesRegex(RuntimeError, "stop"): activation.verify_public()
        wait.assert_called_once_with(200, activation.NEWEST_PUBLIC_PATH)

    def test_wait_retries_while_old_workers_answer(self):
        answers = [(404, {}, b""), (404, {}, b""), (200, {}, b"")]
        with patch.object(activation.edge, "request", side_effect=answers) as request, patch.object(activation.time, "sleep") as sleep:
            activation.wait_for_status(200, "/play")
        self.assertEqual([call.args for call in request.call_args_list], [(443, "/play")] * 3)
        self.assertEqual(sleep.call_count, 2)

    def test_wait_gives_up_after_the_handover_window(self):
        clock = iter([0, 1, 6])
        # A finite list of answers: a wait that ignored its deadline fails here instead of hanging.
        with patch.object(activation.edge, "request", side_effect=[(404, {}, b"")] * 5), patch.object(activation.time, "sleep"), \
                patch.object(activation.time, "monotonic", side_effect=lambda: next(clock)):
            with self.assertRaisesRegex(RuntimeError, "Unexpected HTTP status"):
                activation.wait_for_status(200, "/play")


class PlanTests(unittest.TestCase):
    def test_plan_is_unprivileged_and_does_not_run_checks(self):
        with patch.object(sys, "argv", ["activate"]), patch.object(activation, "run") as run, patch.object(activation, "preflight") as preflight, contextlib.redirect_stdout(io.StringIO()):
            activation.main(); run.assert_not_called(); preflight.assert_not_called()

    @unittest.skipUnless(sys.platform == "linux", "Linux root flow with privileges mocked")
    def test_failed_live_admission_gate_prevents_switch(self):
        with patch.object(sys, "argv", ["activate", "--apply"]), patch.object(activation.os, "geteuid", return_value=0), patch.object(
            activation, "preflight", return_value=activation.staging.render(True).encode()
        ), patch.object(activation, "run", side_effect=RuntimeError("gate failed")), patch.object(activation, "switch") as switch:
            with self.assertRaises(RuntimeError): activation.main()
            switch.assert_not_called()

    @unittest.skipUnless(sys.platform == "linux", "Linux root flow with privileges mocked")
    def test_restore_staging_does_not_depend_on_application_health(self):
        with patch.object(sys, "argv", ["activate", "--apply", "--restore-staging"]), patch.object(activation.os, "geteuid", return_value=0), patch.object(
            activation, "preflight", return_value=activation.candidate()
        ), patch.object(activation, "run") as run, patch.object(activation, "switch") as switch:
            activation.main(); run.assert_not_called()
            switch.assert_called_once_with(activation.staging.render(True).encode(), activation.verify_staging)


if __name__ == "__main__": unittest.main()
