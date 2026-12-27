"""Portable checks for the TURN boot start; no privileged or live changes."""
import contextlib
import importlib.util
import io
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
DIRECTORY = ROOT / "deploy/systemd"
sys.path.insert(0, str(DIRECTORY))


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


boot = load("turn_boot_start", DIRECTORY / "start-turn-at-boot.py")
installer = load("turn_boot_installer", DIRECTORY / "install-turn-boot-start.py")


class Host:
    """Fake host state: managed tables and the relay's active state, per attempt."""

    def __init__(self, outcomes, tables=(), active=False):
        self.outcomes, self.tables, self.active, self.attempts, self.sleeps = list(outcomes), list(tables), active, 0, []

    def attempt(self):
        self.attempts += 1
        succeeded, tables = self.outcomes.pop(0)
        self.tables = list(tables)
        return succeeded

    def run(self):
        stack = contextlib.ExitStack()
        stack.enter_context(patch.object(boot, "attempt", self.attempt))
        stack.enter_context(patch.object(boot, "managed_tables", lambda: self.tables))
        stack.enter_context(patch.object(boot, "relay_inactive", lambda: not self.active))
        stack.enter_context(contextlib.redirect_stdout(io.StringIO()))
        stack.enter_context(contextlib.redirect_stderr(io.StringIO()))
        with stack:
            return boot.boot(attempts=4, delay=7, sleep=self.sleeps.append)


class BootTests(unittest.TestCase):
    def test_first_attempt_success(self):
        host = Host([(True, ["fourplay_turn", "fourplay_turn_local_only"])])
        self.assertEqual(host.run(), 0)
        self.assertEqual((host.attempts, host.sleeps), (1, []))

    def test_existing_table_or_active_relay_prevents_any_attempt(self):
        for host in (Host([], tables=["fourplay_turn"]), Host([], tables=["fourplay_turn_local_only"]), Host([], active=True)):
            self.assertEqual(host.run(), 1)
            self.assertEqual(host.attempts, 0)

    def test_retries_only_while_the_host_is_untouched(self):
        host = Host([(False, []), (False, []), (True, ["fourplay_turn"])])
        self.assertEqual(host.run(), 0)
        self.assertEqual((host.attempts, host.sleeps), (3, [7, 7]))

    def test_failure_after_loading_tables_is_final(self):
        host = Host([(False, []), (False, ["fourplay_turn_local_only"]), (True, [])])
        self.assertEqual(host.run(), 1)
        self.assertEqual(host.attempts, 2)

    def test_gives_up_after_the_attempt_budget(self):
        host = Host([(False, [])] * 4)
        self.assertEqual(host.run(), 1)
        self.assertEqual((host.attempts, host.sleeps), (4, [7, 7, 7]))

    def test_managed_tables_reads_only_the_two_inet_tables(self):
        listing = {"nftables": [{"metainfo": {}}, {"table": {"family": "inet", "name": "fourplay_turn"}},
                                {"table": {"family": "ip", "name": "fourplay_turn_local_only"}},
                                {"table": {"family": "inet", "name": "ufw"}},
                                {"table": {"family": "inet", "name": "fourplay_turn_local_only"}}]}
        with patch.object(boot, "run", lambda *a, **k: SimpleNamespace(stdout=json.dumps(listing))):
            self.assertEqual(boot.managed_tables(), ["fourplay_turn", "fourplay_turn_local_only"])

    def test_relay_inactive_requires_a_stopped_state(self):
        for code, state, expected in ((0, "active", False), (3, "activating", False), (3, "deactivating", False),
                                      (3, "inactive", True), (3, "failed", True), (4, "unknown", True)):
            with patch.object(boot, "run", lambda *a, **k: SimpleNamespace(returncode=code, stdout=state + "\n")):
                self.assertIs(boot.relay_inactive(), expected, state)

    def test_attempt_runs_the_unchanged_start_tool_with_apply(self):
        # Patch subprocess itself so the real run() wrapper and its keywords are exercised.
        calls = []

        def fake(args, **kwargs):
            calls.append((args, kwargs))
            return SimpleNamespace(returncode=0)
        with patch.object(boot.subprocess, "run", fake):
            self.assertTrue(boot.attempt())
        self.assertEqual(calls, [([sys.executable, "-E", "-s", str(DIRECTORY / "start-local-only-turn.py"), "--apply"],
                                  {"check": False, "timeout": 300})])

    def test_helpers_reach_subprocess_through_the_real_run(self):
        """No helper may pass a keyword that clashes with run()'s own: that was a TypeError at boot."""
        seen = []

        def fake(args, **kwargs):
            seen.append(kwargs["timeout"])
            if args[0] == "/usr/sbin/nft":
                return SimpleNamespace(returncode=0, stdout='{"nftables": []}')
            return SimpleNamespace(returncode=3, stdout="inactive\n")
        with patch.object(boot.subprocess, "run", fake):
            self.assertTrue(boot.untouched())
            boot.attempt()
        self.assertEqual(seen, [60, 60, 300])

    def test_run_executes_a_real_process(self):
        self.assertEqual(boot.run([sys.executable, "-c", "pass"], check=False).returncode, 0)
        self.assertEqual(boot.run([sys.executable, "-c", "pass"], check=False, timeout=30).returncode, 0)


def referenced(path):
    """Repository files a TURN tool loads: quoted sibling/tool file names and local imports."""
    text = path.read_text()
    names = set(re.findall(r"[\"/]([A-Za-z0-9_-]+\.(?:py|patch))\"", text))
    names |= {name + ".py" for name in re.findall(r"^from (\w+) import", text, re.MULTILINE)}
    found = set()
    for name in names:
        for folder in ("deploy/systemd", "tools"):
            if (ROOT / folder / name).is_file():
                found.add(f"{folder}/{name}")
    return found


class SnapshotContentsTests(unittest.TestCase):
    def test_snapshot_lists_exactly_what_the_boot_path_loads(self):
        closure, pending = set(), [installer.BOOT]
        while pending:
            name = pending.pop()
            if name not in closure:
                closure.add(name)
                pending.extend(referenced(ROOT / name))
        self.assertEqual(closure, set(installer.FILES))
        self.assertEqual(len(installer.FILES), len(set(installer.FILES)))

    def test_snapshot_copy_runs_from_its_own_tree(self):
        with tempfile.TemporaryDirectory() as directory:
            snapshot = Path(directory)
            installer.write_tree(snapshot, installer.sources())
            for script in (installer.BOOT, "deploy/systemd/start-local-only-turn.py"):
                result = subprocess.run([sys.executable, "-E", "-s", "-B", str(snapshot / script), "--describe"],
                                        capture_output=True, text=True, timeout=60, cwd=directory)
                self.assertEqual(result.returncode, 0, result.stderr)
            installer.verify_tree(snapshot, installer.sources())

    def test_verify_tree_detects_changed_or_extra_files_and_ignores_bytecode(self):
        files = {"deploy/systemd/a.py": b"a\n", "tools/b.py": b"b\n"}
        with tempfile.TemporaryDirectory() as directory:
            snapshot = Path(directory)
            installer.write_tree(snapshot, files)
            installer.verify_tree(snapshot, files)
            receipt = json.loads((snapshot / installer.RECEIPT).read_text())
            self.assertEqual(sorted(receipt["files"]), sorted(files))
            if os.name == "posix":
                self.assertEqual((snapshot / "tools/b.py").stat().st_mode & 0o777, 0o644)
                self.assertEqual((snapshot / "deploy").stat().st_mode & 0o777, 0o755)
            (snapshot / "tools/__pycache__").mkdir()
            (snapshot / "tools/__pycache__/b.pyc").write_bytes(b"x")
            installer.verify_tree(snapshot, files)
            (snapshot / "tools/b.py").write_bytes(b"changed\n")
            with self.assertRaises(ValueError):
                installer.verify_tree(snapshot, files)
            (snapshot / "tools/b.py").write_bytes(b"b\n")
            (snapshot / "tools/extra.py").write_bytes(b"")
            with self.assertRaises(ValueError):
                installer.verify_tree(snapshot, files)

    def test_unit_runs_the_snapshot_and_leaves_the_relay_units_alone(self):
        text = installer.UNIT_TEXT.decode()
        self.assertIn(f"ExecStart=/usr/bin/python3 -E -s /usr/local/lib/4play-turn-boot/{installer.BOOT}\n", text)
        self.assertIn(f"ConditionPathExists=/usr/local/lib/4play-turn-boot/{installer.BOOT}\n", text)
        self.assertIn("Type=oneshot\n", text)
        self.assertIn("[Install]\nWantedBy=multi-user.target\n", text)
        self.assertNotIn("4play-turn.service", text)
        self.assertNotIn("4play-turn-egress", text)
        self.assertNotIn("/home", text)
        self.assertEqual(installer.SNAPSHOT.as_posix(), "/usr/local/lib/4play-turn-boot")


class Systemd:
    def __init__(self, enabled=False, fail=None):
        self.calls, self.enabled, self.fail = [], enabled, fail

    def __call__(self, *args, check=True):
        self.calls.append(args)
        if args[0] in ("start", "stop", "restart") or "--now" in args:
            raise AssertionError("The installer must never start or stop a service")
        if args[0] == self.fail:
            raise subprocess.CalledProcessError(1, args)
        if args[0] == "enable": self.enabled = True
        if args[0] == "disable": self.enabled = False
        state = {"is-enabled": "enabled" if self.enabled else "disabled", "is-active": "inactive"}.get(args[0], "")
        return SimpleNamespace(stdout=state + "\n", returncode=0)


class InstallerTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        base = Path(self.temporary.name)
        (base / "lib").mkdir(); (base / "system").mkdir()
        self.snapshot, self.unit = base / "lib/4play-turn-boot", base / "system/4play-turn-boot.service"
        self.files = {"deploy/systemd/start-turn-at-boot.py": b"new\n", "tools/t.py": b"tool\n"}
        self.checked = []
        stack = contextlib.ExitStack()
        self.addCleanup(stack.close)
        for target, name, value in [(installer, "SNAPSHOT", self.snapshot), (installer, "UNIT", self.unit),
                                    (installer.stage, "check_metadata", lambda *a, **k: None),
                                    (installer.stage, "protected_ancestors", lambda *a, **k: None),
                                    (installer, "check_snapshot", self.checked.append)]:
            stack.enter_context(patch.object(target, name, value))

    def old_snapshot(self):
        self.snapshot.mkdir()
        installer.write_tree(self.snapshot, {"tools/old.py": b"old\n"})

    def contents(self, directory):
        return {path.relative_to(directory).as_posix(): path.read_bytes() for path in directory.rglob("*") if path.is_file()}

    def leftovers(self):
        return sorted(path.name for path in self.snapshot.parent.iterdir() if path.name != self.snapshot.name)

    def test_fresh_install_writes_snapshot_and_unit_and_enables_only(self):
        systemd = Systemd()
        with patch.object(installer, "systemctl", systemd):
            files, present = installer.preflight()
            self.assertFalse(present)
            installer.apply(self.files, present)
        installer.verify_tree(self.snapshot, self.files)
        self.assertEqual(self.unit.read_bytes(), installer.UNIT_TEXT)
        self.assertIn(("daemon-reload",), systemd.calls)
        self.assertIn(("enable", installer.NAME), systemd.calls)
        self.assertEqual(len(self.checked), 1)
        self.assertNotEqual(self.checked[0], self.snapshot)  # checked before it was moved into place
        self.assertEqual(self.leftovers(), [])

    def test_rerun_replaces_the_snapshot_and_keeps_the_unit(self):
        self.old_snapshot()
        self.unit.write_bytes(installer.UNIT_TEXT)
        systemd = Systemd(enabled=True)
        with patch.object(installer, "systemctl", systemd):
            installer.apply(self.files, installer.unit_present())
        installer.verify_tree(self.snapshot, self.files)
        self.assertNotIn(("enable", installer.NAME), systemd.calls)
        self.assertEqual(self.leftovers(), [])

    def test_failed_enable_restores_the_previous_state(self):
        self.old_snapshot()
        before = self.contents(self.snapshot)
        systemd = Systemd(fail="enable")
        with patch.object(installer, "systemctl", systemd), self.assertRaises(subprocess.CalledProcessError):
            installer.apply(self.files, False)
        self.assertEqual(self.contents(self.snapshot), before)
        self.assertFalse(self.unit.exists())
        self.assertIn(("disable", installer.NAME), systemd.calls)
        self.assertEqual(self.leftovers(), [])

    def test_failed_snapshot_check_changes_nothing(self):
        self.old_snapshot()
        before = self.contents(self.snapshot)
        systemd = Systemd()

        def refuse(directory):
            raise subprocess.CalledProcessError(1, ["check"])
        with patch.object(installer, "systemctl", systemd), patch.object(installer, "check_snapshot", refuse), \
                self.assertRaises(subprocess.CalledProcessError):
            installer.apply(self.files, False)
        self.assertEqual(self.contents(self.snapshot), before)
        self.assertFalse(self.unit.exists())
        self.assertNotIn(("daemon-reload",), systemd.calls)
        self.assertEqual(self.leftovers(), [])

    def test_refuses_a_conflicting_unit_or_unknown_directory(self):
        self.unit.write_bytes(installer.UNIT_TEXT + b"# edited\n")
        with self.assertRaises(ValueError):
            installer.unit_present()
        self.unit.unlink()
        self.snapshot.mkdir()
        (self.snapshot / "something").write_text("not ours")
        with patch.object(installer, "systemctl", Systemd()), self.assertRaises(ValueError):
            installer.preflight()

    def test_refuses_while_the_boot_start_is_running(self):
        systemd = Systemd()
        original = systemd.__call__

        def activating(*args, check=True):
            result = original(*args, check=check)
            return SimpleNamespace(stdout="activating\n", returncode=0) if args[0] == "is-active" else result
        with patch.object(installer, "systemctl", activating), self.assertRaises(ValueError):
            installer.preflight()

    def test_remove_disables_and_deletes_without_touching_turn(self):
        self.old_snapshot()
        self.unit.write_bytes(installer.UNIT_TEXT)
        systemd = Systemd(enabled=True)
        with patch.object(installer, "systemctl", systemd), contextlib.redirect_stdout(io.StringIO()):
            installer.remove()
        self.assertFalse(self.snapshot.exists())
        self.assertFalse(self.unit.exists())
        self.assertEqual(systemd.calls, [("disable", installer.NAME), ("daemon-reload",)])


if __name__ == "__main__":
    unittest.main()
