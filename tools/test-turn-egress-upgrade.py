"""Portable checks for the TURN egress policy upgrade; no privileged or live writes."""
import contextlib
import hashlib
import importlib.util
import io
import json
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

directory = Path(__file__).resolve().parents[1] / "deploy/systemd"
sys.path.insert(0, str(directory))
spec = importlib.util.spec_from_file_location("turn_egress_upgrade", directory / "upgrade-turn-egress-policy.py")
upgrade = importlib.util.module_from_spec(spec)
spec.loader.exec_module(upgrade)
stage, bundle, policy = upgrade.stage, upgrade.bundle, upgrade.policy
UID, LOCAL, PUBLIC = 105, "192.168.20.68", "45.24.46.155"


class UpgradeTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        root = Path(self.temporary.name)
        self.baseline, self.candidate, self.provenance_dir = root / "turn", root / "policy1", root / "candidate"
        stack = contextlib.ExitStack()
        self.addCleanup(stack.close)
        self.addCleanup(self.temporary.cleanup)
        # Fixture files are not root-owned; the metadata checks have their own tests.
        for target, value in [(stage, "check_metadata"), (stage, "protected_ancestors"), (stage, "verify_binary"),
                              (bundle.candidate, "verify_installed")]:
            stack.enter_context(patch.object(target, value, lambda *args, **kwargs: None))
        stack.enter_context(patch.object(stage, "DESTINATION", self.baseline))
        stack.enter_context(patch.object(bundle, "DESTINATION", self.candidate))
        stack.enter_context(patch.object(bundle.candidate, "DESTINATION", self.provenance_dir))
        self.provenance = bundle.candidate.receipt("b" * 64)
        self.provenance_dir.mkdir()
        (self.provenance_dir / "candidate-receipt.json").write_text(json.dumps(self.provenance))
        self.write(policy.legacy_egress_rules)

    def render(self, renderer):
        with upgrade.rendering(renderer):
            baseline = stage.contents(UID, LOCAL, PUBLIC, "a" * 64, "b" * 64)
            candidate = bundle.contents(UID, LOCAL, PUBLIC, "c" * 64, self.provenance,
                                        hashlib.sha256(baseline["stage-receipt.json"]).hexdigest())
        return {self.baseline: baseline, self.candidate: candidate}

    def write(self, renderer):
        for path, files in self.render(renderer).items():
            path.mkdir(exist_ok=True)
            for name, data in files.items():
                (path / name).write_bytes(data)

    def on_disk(self):
        return {path: {item.name: item.read_bytes() for item in path.iterdir()} for path in (self.baseline, self.candidate)}

    def test_upgrade_replaces_only_the_policy_and_receipts(self):
        before = self.on_disk()
        old, new = upgrade.plan(UID)
        self.assertEqual(old, before)
        self.assertEqual(upgrade.apply(old, new), 4)
        after = self.on_disk()
        self.assertEqual(after, self.render(policy.egress_rules))
        for path in after:
            changed = {name for name in after[path] if after[path][name] != before[path][name]}
            self.assertEqual(changed, {"egress.nft", "stage-receipt.json" if path == self.baseline else "deployment-receipt.json"})
        self.assertIn(b"meta skuid 105 jump relay", after[self.candidate]["egress.nft"])
        self.assertIn(b"static-auth-secret=" + b"c" * 64, after[self.candidate]["turnserver.conf"])
        self.assertIsNone(upgrade.plan(UID))  # A second run is a no-op.
        self.assertFalse(any(name.startswith(".") for files in after.values() for name in files))

    def test_bundle_that_is_neither_policy_is_refused_without_writes(self):
        unit = self.baseline / "4play-turn.service"
        unit.write_bytes(unit.read_bytes() + b"# local edit\n")
        before = self.on_disk()
        with self.assertRaises(ValueError):
            upgrade.plan(UID)
        self.assertEqual(self.on_disk(), before)

    def test_failed_write_restores_every_replaced_file(self):
        before = self.on_disk()
        old, new = upgrade.plan(UID)
        real, calls = upgrade.replace, []
        def flaky(path, data):
            calls.append(path)
            if len(calls) == 3:
                raise OSError("disk full")
            real(path, data)
        with patch.object(upgrade, "replace", flaky), self.assertRaises(OSError):
            upgrade.apply(old, new)
        self.assertEqual(self.on_disk(), before)

    def test_post_write_verification_failure_rolls_back(self):
        before = self.on_disk()
        old, new = upgrade.plan(UID)
        with patch.object(upgrade, "matches", lambda *args: False), self.assertRaises(RuntimeError):
            upgrade.apply(old, new)
        self.assertEqual(self.on_disk(), before)

    def test_loaded_table_or_active_turn_is_refused(self):
        with patch.object(upgrade.units, "check_inactive", lambda: None), \
             patch.object(upgrade.subprocess, "run", return_value=SimpleNamespace(returncode=0)):
            with self.assertRaises(ValueError): upgrade.check_stopped()
        with patch.object(upgrade.units, "check_inactive", lambda: None), \
             patch.object(upgrade.subprocess, "run", return_value=SimpleNamespace(returncode=1)):
            upgrade.check_stopped()
        def active():
            raise ValueError("Refusing installation while a TURN unit may be active")
        with patch.object(upgrade.units, "check_inactive", active), self.assertRaises(ValueError):
            upgrade.check_stopped()

    def test_describe_needs_no_privileges_and_changes_nothing(self):
        before = self.on_disk()
        with patch.object(sys, "argv", ["upgrade", "--describe"]), \
             patch.object(upgrade.subprocess, "run") as run, contextlib.redirect_stdout(io.StringIO()):
            upgrade.main()
        run.assert_not_called()
        self.assertEqual(self.on_disk(), before)


if __name__ == "__main__":
    unittest.main()
