#!/usr/bin/env python3
"""Start the guarded host-only TURN relay at boot (run by 4play-turn-boot.service).

Each attempt runs the unchanged commissioning tool, start-local-only-turn.py
--apply, from the same root-owned snapshot: bundle and unit verification, the
isolated ingress test, both nft tables, the relay start and the local payload
probes. An attempt is retried only while the host is untouched afterwards (no
managed table loaded and the relay inactive), for example because the relay's
LAN address is not assigned yet. Once an attempt has loaded a table, a failure is
final: the restrictions stay fail-closed for review, exactly as after a manual
failure. --check verifies this snapshot against the staged bundle and the
installed units without starting or loading anything.
"""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import time

HERE = Path(__file__).resolve().parent
START = HERE / "start-local-only-turn.py"
TABLES = ("fourplay_turn", "fourplay_turn_local_only")
ATTEMPTS = 12
DELAY = 10


def run(args, timeout=60, **kwargs):
    return subprocess.run(args, timeout=timeout, **kwargs)


def managed_tables():
    listing = run(["/usr/sbin/nft", "-j", "list", "tables"], capture_output=True, text=True, check=True)
    return sorted(item["table"]["name"] for item in json.loads(listing.stdout).get("nftables", [])
                  if "table" in item and item["table"].get("family") == "inet" and item["table"].get("name") in TABLES)


def relay_inactive():
    status = run(["/usr/bin/systemctl", "is-active", "4play-turn.service"], capture_output=True, text=True, check=False)
    return status.returncode != 0 and status.stdout.strip() in ("inactive", "failed", "unknown")


def untouched():
    return not managed_tables() and relay_inactive()


def attempt():
    # -E -s: the boot environment and root's user site never alter the snapshot's imports.
    return run([sys.executable, "-E", "-s", str(START), "--apply"], check=False, timeout=300).returncode == 0


def boot(attempts=ATTEMPTS, delay=DELAY, sleep=time.sleep):
    if not untouched():
        print("A managed TURN table exists or the relay is active; not starting TURN at boot.", file=sys.stderr)
        return 1
    for number in range(1, attempts + 1):
        print(f"TURN boot start: attempt {number} of {attempts}", flush=True)
        if attempt():
            print("PASS: TURN started at boot through the guarded commissioning checks", flush=True)
            return 0
        if not untouched():
            print("TURN boot start failed after restrictions were loaded; they are retained fail-closed. Review the journal; do not remove tables or retry blindly.", file=sys.stderr)
            return 1
        if number < attempts:
            sleep(delay)
    print("TURN boot start failed before changing the host on every attempt; TURN stays stopped.", file=sys.stderr)
    return 1


def load(name, path):
    import importlib.util
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def check():
    """Verify this snapshot accepts the staged bundle and installed units; changes nothing."""
    import pwd
    start = load("boot_turn_start", START)
    account = pwd.getpwnam("turnserver")
    if account.pw_uid == 0 or os.getgrouplist(account.pw_name, account.pw_gid) != [account.pw_gid]:
        raise ValueError("Dedicated non-root account without supplemental groups required")
    files = start.installer.verify_bundle(account.pw_uid)
    start.installer.check_targets(files)
    start.check_loaded_units()
    print("PASS: this snapshot verifies the staged TURN bundle and the installed units")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--describe", action="store_true")
    args = parser.parse_args()
    if args.describe:
        print(f"Plan only: up to {ATTEMPTS} runs of start-local-only-turn.py --apply, {DELAY}s apart, each only while no managed table is loaded and the relay is inactive.")
        return 0
    if sys.platform != "linux" or os.geteuid() != 0: parser.error("Run as root on the Linux host")
    if args.check:
        check()
        return 0
    return boot()


if __name__ == "__main__": sys.exit(main())
