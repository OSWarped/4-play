#!/usr/bin/env python3
"""Upgrade both staged TURN bundles to the owner-matching egress policy.

The first policy started with "meta skuid != <relay uid> return". nftables
cannot read the owner of a packet sent after its socket was closed, so such
packets from every process fell through to the relay drops and stalled TCP
host-wide. This replaces only egress.nft and the two receipts in
/etc/4play-turn and /etc/4play-turn-policy1, and only when both bundles exactly
match the reviewed first policy. The secret, service units and installed unit
files are unchanged.

It never starts, stops or enables a service, and never loads or deletes nft
rules. TURN must be stopped and the inet fourplay_turn table removed first.
"""
import argparse
import contextlib
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys


def load(name, filename):
    spec = importlib.util.spec_from_file_location(name, Path(__file__).with_name(filename))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


units = load("egress_upgrade_units", "install-tested-turn-units.py")
bundle = units.bundle
stage = bundle.stage
policy = load("egress_upgrade_policy", "private_turn_bundle.py")
ROOT = Path(__file__).resolve().parents[2]
CHANGED = {"egress.nft", "stage-receipt.json", "deployment-receipt.json"}


@contextlib.contextmanager
def rendering(renderer):
    """Render the bundles with one egress policy; the stagers read stage.egress_rules."""
    original = stage.egress_rules
    stage.egress_rules = renderer
    try:
        yield
    finally:
        stage.egress_rules = original


def expected(uid, renderer):
    """Both bundles' full contents as the reviewed tools would stage them."""
    receipt = json.loads(stage.read_private(stage.DESTINATION / "stage-receipt.json"))
    provenance = json.loads(stage.read_private(bundle.candidate.DESTINATION / "candidate-receipt.json"))
    with rendering(renderer):
        baseline = stage.contents(uid, receipt["local_ip"], receipt["public_ip"],
                                  stage.existing_secret(stage.DESTINATION), receipt["binary_sha256"])
        baseline_hash = hashlib.sha256(baseline["stage-receipt.json"]).hexdigest()
        candidate = bundle.contents(uid, receipt["local_ip"], receipt["public_ip"],
                                    stage.existing_secret(bundle.DESTINATION), provenance, baseline_hash)
    return {stage.DESTINATION: baseline, bundle.DESTINATION: candidate}


def matches(directory, files):
    stage.protected_ancestors(directory)
    if {path.name for path in directory.iterdir()} != set(files):
        return False
    return all(stage.read_private(directory / name) == data for name, data in files.items())


def plan(uid):
    """Return (old, new) contents, refusing anything but the exact first policy."""
    stage.verify_binary(json.loads(stage.read_private(stage.DESTINATION / "stage-receipt.json"))["binary_sha256"])
    bundle.candidate.verify_installed()
    old, new = expected(uid, policy.legacy_egress_rules), expected(uid, policy.egress_rules)
    if all(matches(directory, files) for directory, files in new.items()):
        return None
    for directory, files in old.items():
        if not matches(directory, files):
            raise ValueError(f"{directory} does not match the reviewed first policy; refusing changes")
        changed = {name for name in files if files[name] != new[directory][name]}
        if not changed <= CHANGED:
            raise ValueError("Only egress.nft and receipts may change")
    return old, new


def replace(path, data):
    """Atomically swap one verified root-only file; never follow links."""
    stage.read_private(path)
    temporary = path.with_name("." + path.name + ".upgrade")
    if temporary.exists() or temporary.is_symlink():
        raise ValueError(f"Leftover {temporary}; inspect and remove it first")
    stage.write_exclusive(temporary, data)
    os.replace(temporary, path)
    if os.name == "posix":  # Persist the rename itself.
        descriptor = os.open(path.parent, os.O_RDONLY)
        try:
            os.fsync(descriptor)
        finally:
            os.close(descriptor)


def apply(old, new):
    """Replace the changed files; on any failure put every replaced file back."""
    done = []
    try:
        for directory in (stage.DESTINATION, bundle.DESTINATION):
            for name in sorted(CHANGED & set(new[directory])):
                if new[directory][name] != old[directory][name]:
                    replace(directory / name, new[directory][name])
                    done.append((directory / name, old[directory][name]))
        for directory, files in new.items():
            if not matches(directory, files):
                raise RuntimeError(f"{directory} did not verify after the upgrade")
    except BaseException:
        for path, data in reversed(done):
            replace(path, data)
        raise
    return len(done)


def check_stopped():
    units.check_inactive()
    table = subprocess.run(["/usr/sbin/nft", "list", "table", "inet", "fourplay_turn"],
                           capture_output=True, check=False, timeout=10)
    if table.returncode == 0:
        raise ValueError("Remove the inet fourplay_turn table (TURN stopped) before upgrading")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--describe", action="store_true")
    parser.add_argument("--apply", action="store_true")
    args = parser.parse_args()
    if args.describe and args.apply:
        parser.error("--describe cannot be combined with --apply")
    if args.describe:
        print("Plan only: verify both TURN bundles match the first egress policy; rerun the namespace egress test;")
        print("replace egress.nft and receipts. No service, firewall, unit file, secret, nginx or app change.")
        return
    if sys.platform != "linux" or os.geteuid() != 0:
        parser.error("Run with sudo on the Linux host; --describe needs no privileges")
    import pwd
    account = pwd.getpwnam("turnserver")
    if account.pw_uid == 0 or os.getgrouplist(account.pw_name, account.pw_gid) != [account.pw_gid]:
        raise ValueError("Expected a dedicated non-root account without supplemental groups")
    check_stopped()
    planned = plan(account.pw_uid)
    if planned is None:
        units.verify_bundle(account.pw_uid)
        print("Both bundles already use the owner-matching egress policy; unchanged")
        return
    if not args.apply:
        print("Verified both bundles match the first policy; --apply would replace egress.nft and receipts.")
        return
    # Prove the new policy in a private network namespace before writing it.
    subprocess.run([sys.executable, str(ROOT / "tools/test-private-turn-egress.py")], check=True, timeout=120)
    check_stopped()
    if plan(account.pw_uid) != planned:
        raise ValueError("Bundles changed during validation")
    count = apply(*planned)
    # The reviewed unit verifier now accepts the bundle, and the installed
    # unit files still match it (they never contain the policy itself).
    units.check_targets(units.verify_bundle(account.pw_uid))
    print(f"Replaced {count} file(s); both bundles now use the owner-matching egress policy.")
    print("No service started and no rules loaded. Start TURN with start-local-only-turn.py when ready.")


if __name__ == "__main__":
    main()
