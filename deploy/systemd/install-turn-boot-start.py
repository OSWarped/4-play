#!/usr/bin/env python3
"""Make the guarded host-only TURN relay start at boot; starts nothing now.

Copies the commissioning tools into a root-owned snapshot (so boot never runs
files the login user can edit), checks that the snapshot verifies the staged
bundle and installed units, then installs and enables 4play-turn-boot.service.
The verified relay units stay byte-identical and disabled; at boot the new unit
runs start-local-only-turn.py --apply with every existing check. Rerun --apply
after pulling changes to the TURN tools or upgrading the bundle. --remove
disables the boot start and deletes the snapshot; it never stops TURN or
touches nft tables.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import secrets
import shutil
import stat
import subprocess
import sys
import tempfile

import importlib.util
spec = importlib.util.spec_from_file_location("boot_turn_stage", Path(__file__).with_name("stage-private-turn.py"))
stage = importlib.util.module_from_spec(spec)
sys.path.insert(0, str(Path(__file__).resolve().parent))
spec.loader.exec_module(stage)

ROOT = Path(__file__).resolve().parents[2]
SNAPSHOT = Path("/usr/local/lib/4play-turn-boot")
UNIT = Path("/etc/systemd/system/4play-turn-boot.service")
NAME = UNIT.name
RECEIPT = "snapshot-receipt.json"
BOOT = "deploy/systemd/start-turn-at-boot.py"
FILES = (
    BOOT,
    "deploy/systemd/start-local-only-turn.py",
    "deploy/systemd/turn_local_guard.py",
    "deploy/systemd/install-tested-turn-units.py",
    "deploy/systemd/stage-tested-turn-candidate.py",
    "deploy/systemd/stage-private-turn.py",
    "deploy/systemd/private_turn_bundle.py",
    "deploy/systemd/install-coturn-policy-candidate.py",
    "deploy/systemd/install-private-coturn.py",
    "deploy/systemd/build-coturn-policy-candidate.py",
    "deploy/systemd/build-private-coturn.py",
    "deploy/systemd/coturn-relay-policy-errors.patch",
    "tools/turn_socket_observation.py",
    "tools/test-turn-local-guard.py",
    "tools/test-coturn-loopback.py",
    "tools/test-private-turn-service.py",
    "tools/test-private-turn-egress.py",
)
UNIT_TEXT = f"""[Unit]
Description=4-Play guarded host-only TURN relay start at boot
Wants=network-online.target
After=network-online.target ufw.service
ConditionPathExists={(SNAPSHOT / BOOT).as_posix()}

[Service]
Type=oneshot
ExecStart=/usr/bin/python3 -E -s {(SNAPSHOT / BOOT).as_posix()}
TimeoutStartSec=900

[Install]
WantedBy=multi-user.target
""".encode()


def sources(root=ROOT):
    files = {}
    for name in FILES:
        metadata = (root / name).lstat()
        if not stat.S_ISREG(metadata.st_mode) or metadata.st_size > 1024 * 1024:
            raise ValueError(f"Expected a regular source file: {name}")
        files[name] = (root / name).read_bytes()
    return files


def receipt(files):
    return (json.dumps({"files": {name: hashlib.sha256(data).hexdigest() for name, data in sorted(files.items())}},
                       indent=2, sort_keys=True) + "\n").encode()


def write_tree(directory, files):
    for name, data in {**files, RECEIPT: receipt(files)}.items():
        path = directory / name
        for parent in reversed(path.relative_to(directory).parents[:-1]):
            (directory / parent).mkdir(mode=0o755, exist_ok=True)
            os.chmod(directory / parent, 0o755)
        descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o644)
        with os.fdopen(descriptor, "wb") as stream:
            stream.write(data); stream.flush(); os.fsync(stream.fileno())
        os.chmod(path, 0o644)


def verify_tree(directory, files):
    expected = {**files, RECEIPT: receipt(files)}
    found = {path.relative_to(directory).as_posix() for path in directory.rglob("*")
             if path.is_file() and "__pycache__" not in path.parts}
    if found != set(expected) or any((directory / name).read_bytes() != data for name, data in expected.items()):
        raise ValueError("Snapshot differs from its sources")


def check_snapshot(directory):
    subprocess.run([sys.executable, "-E", "-s", "-B", str(directory / BOOT), "--check"], check=True, timeout=120)


def check_existing_snapshot(path=None):
    """An existing snapshot may only be replaced or removed if it is ours."""
    path = path or SNAPSHOT
    if not (path.exists() or path.is_symlink()):
        return False
    stage.check_metadata(path.lstat(), directory=True)
    try:
        json.loads((path / RECEIPT).read_text())["files"]
    except (OSError, ValueError, KeyError, TypeError):
        raise ValueError("Unrecognized snapshot directory; refusing to replace or remove it") from None
    return True


def unit_present(path=None):
    path = path or UNIT
    if not (path.exists() or path.is_symlink()):
        return False
    stage.check_metadata(path.lstat())
    if path.read_bytes() != UNIT_TEXT:
        raise ValueError(f"Conflicting unit: {path.name}; refusing overwrite")
    return True


def systemctl(*args, check=True):
    return subprocess.run(["/usr/bin/systemctl", *args], capture_output=True, text=True, check=check, timeout=30)


def enabled():
    return systemctl("is-enabled", NAME, check=False).stdout.strip() == "enabled"


def preflight():
    stage.protected_ancestors(SNAPSHOT.parent)
    stage.protected_ancestors(UNIT.parent)
    if systemctl("is-active", NAME, check=False).stdout.strip() == "activating":
        raise ValueError("The boot start is running; wait for it to finish")
    check_existing_snapshot()
    present = unit_present()
    return sources(), present


def fsync_directory(path):
    if os.name != "posix": return
    descriptor = os.open(path, os.O_RDONLY)
    try: os.fsync(descriptor)
    finally: os.close(descriptor)


def apply(files, present):
    temporary = Path(tempfile.mkdtemp(prefix=".4play-turn-boot.new-", dir=SNAPSHOT.parent))
    old = swapped = created = None
    was_enabled = enabled()
    try:
        os.chmod(temporary, 0o755)
        write_tree(temporary, files)
        verify_tree(temporary, files)
        check_snapshot(temporary)
        verify_tree(temporary, files)
        if check_existing_snapshot():
            old = SNAPSHOT.with_name(".4play-turn-boot.old-" + secrets.token_hex(4))
            os.rename(SNAPSHOT, old)
        os.rename(temporary, SNAPSHOT)
        swapped = True
        fsync_directory(SNAPSHOT.parent)
        if not present:
            descriptor = os.open(UNIT, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o644)
            created = True
            with os.fdopen(descriptor, "wb") as stream:
                stream.write(UNIT_TEXT); stream.flush(); os.fsync(stream.fileno())
            os.chmod(UNIT, 0o644)
        systemctl("daemon-reload")
        unit_present()
        if not was_enabled:
            systemctl("enable", NAME)
        if not enabled():
            raise RuntimeError("Boot unit is not enabled")
    except Exception:
        if not was_enabled:
            systemctl("disable", NAME, check=False)
        if created:
            UNIT.unlink()
        if created or swapped:
            systemctl("daemon-reload", check=False)
        if swapped:
            shutil.rmtree(SNAPSHOT)
            if old: os.rename(old, SNAPSHOT)
        elif temporary.exists():
            shutil.rmtree(temporary)
        raise
    if old: shutil.rmtree(old)


def remove():
    stage.protected_ancestors(SNAPSHOT.parent)
    stage.protected_ancestors(UNIT.parent)
    snapshot, present = check_existing_snapshot(), unit_present()
    if present:
        systemctl("disable", NAME)
        UNIT.unlink()
        systemctl("daemon-reload")
    if snapshot:
        shutil.rmtree(SNAPSHOT)
    print("Boot start removed. TURN, its units and nft tables are unchanged; start it manually after a reboot.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--describe", action="store_true")
    parser.add_argument("--apply", action="store_true")
    parser.add_argument("--remove", action="store_true")
    args = parser.parse_args()
    if sum((args.describe, args.apply, args.remove)) > 1:
        parser.error("choose one of --describe, --apply or --remove")
    if args.describe:
        print(f"Plan only: copy {len(FILES)} TURN tool files to a root-owned {SNAPSHOT}; check it verifies the staged bundle;")
        print(f"install and enable {NAME}, which runs the guarded start at boot. Nothing starts now; relay units stay disabled.")
        return
    if sys.platform != "linux" or os.geteuid() != 0:
        parser.error("Run with sudo on the Linux host; --describe is unprivileged")
    if args.remove:
        remove()
        return
    files, present = preflight()
    if not args.apply:
        with tempfile.TemporaryDirectory() as directory:
            write_tree(Path(directory), files)
            check_snapshot(Path(directory))
        print("Preflight passed: a snapshot of these tools verifies the staged bundle. --apply installs it; nothing changed.")
        return
    apply(files, present)
    digest = hashlib.sha256(receipt(files)).hexdigest()[:16]
    print(f"PASS: installed snapshot of {len(files)} files (receipt {digest}) and enabled {NAME}.")
    print("Nothing was started. At the next boot TURN starts through start-local-only-turn.py --apply's checks.")


if __name__ == "__main__": main()
