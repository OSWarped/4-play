# ADR-0010: Start the guarded TURN relay at boot through its commissioning checks

- Status: Proposed
- Date: 2026-12-27

## Context

The private TURN relay (`4play-turn.service`, user `turnserver`) has only ever
been started by an operator running
`sudo python3 deploy/systemd/start-local-only-turn.py --apply`. That tool:

- verifies the staged bundle in `/etc/4play-turn-policy1` byte for byte, and
  checks that the installed unit files match it, have no drop-ins and are
  inactive and disabled;
- refuses if either managed nft table (`inet fourplay_turn`,
  `inet fourplay_turn_local_only`) already exists;
- reruns the ingress packet test in disposable namespaces;
- loads the host-only ingress guard, then starts the relay, which pulls in the
  egress table through `4play-turn-egress.service`;
- checks the running binary, the non-root user and the confinement, and probes
  real UDP and TCP allocations;
- on any failure after loading a table, stops the relay and keeps the tables.

Neither table is persistent, and both relay units were deliberately left
disabled while commissioning was under way. Commissioning is finished: the
protected edge depends on the relay, and its gate (`tools/check-local-wan-edge.py`)
refuses while TURN is stopped. After every reboot the relay stayed off until
someone ran the tool by hand.

Simply enabling `4play-turn.service` would start the relay without the ingress
guard, and every existing verifier requires the relay units to stay disabled.

## Decision

A separate unit, `4play-turn-boot.service`, runs the unchanged commissioning
tool at boot. `deploy/systemd/install-turn-boot-start.py --apply`:

1. Copies the 17 files the start path loads (the boot wrapper, the
   commissioning tool, the bundle, staging and candidate verifiers, the coturn
   patch and the tool modules it imports) into a root-owned snapshot,
   `/usr/local/lib/4play-turn-boot`, with a receipt of their SHA-256 hashes.
   Boot therefore never runs files the login user can edit in `~/src/4-play`.
2. Runs the snapshot's `start-turn-at-boot.py --check`, which verifies the
   staged bundle and installed units using the snapshot's own code, before the
   snapshot replaces any earlier one.
3. Installs and enables the boot unit (a oneshot wanted by
   `multi-user.target`, after `network-online.target` and `ufw.service`). It
   starts nothing. The relay units stay byte-identical and disabled.

Any failure rolls back: the unit is removed and disabled again if it was new,
and the earlier snapshot is restored. `--remove` disables the boot start and
deletes the snapshot. It never stops TURN or touches nft tables.

At boot `start-turn-at-boot.py` runs `start-local-only-turn.py --apply` up to 12
times, 10 seconds apart. It retries only while the host is untouched after a
failed attempt: no managed table loaded and the relay inactive. That covers the
LAN address not being assigned yet; the reference host has no network-wait
service, so `network-online.target` is reached immediately. Once an attempt
has loaded a table, a failure is final and the restrictions stay fail-closed,
exactly as after a failed manual start. If a managed table exists or the relay
is active before the first attempt, it does nothing.

## Alternatives considered

- **Enable `4play-turn.service`.** The relay would start without the ingress
  guard, the commissioning checks would be skipped, and the verifiers that
  require disabled units would refuse every later step.
- **Add a guard oneshot and make the relay require it.** This changes the
  verified unit bytes, so both bundles and the installed units would need a
  migration like ADR-0009's. The boot start would still skip the bundle
  verification, the namespace test and the probes.
- **Run the tool from the checkout.** A unit running
  `~/src/4-play/deploy/systemd/start-local-only-turn.py` as root would let any
  edit or `git pull` in the login user's checkout run as root at the next boot,
  without sudo.
- **Persist the tables with `nftables.service`.** The tool refuses while the
  tables exist, so this would also need the tool changed. The relay would
  still start unchecked.

## Consequences

### Benefits

- After a reboot TURN comes back with the same checks as a manual start, and
  the edge gate can pass without an operator.
- The relay units, bundles and verifiers are unchanged.

### Costs and risks

- The snapshot is a copy. After pulling changes to the TURN tools, or after a
  bundle upgrade, rerun `install-turn-boot-start.py --apply`. A stale snapshot
  fails its bundle verification before it changes anything, so TURN stays
  stopped after the next reboot, with the reason in the journal.
- Boot reaches `multi-user.target` only after the boot start finishes. One
  attempt takes seconds; the worst case, every attempt failing early, is about
  three minutes, and `TimeoutStartSec` is 15 minutes.
- A relay that fails at boot is still visible only in the journal
  (`journalctl -u 4play-turn-boot.service`) and through the edge check.

## Validation

- `tools/test-turn-boot-start.py` (portable):
  - Retry rules: a first-attempt success; no attempt while a table exists or the
    relay is active; retries only while the host is untouched; a final failure
    once a table was loaded; and the attempt budget.
  - The snapshot list equals the files the start path loads, found by
    following the sibling files and imports each one names. Copies of the boot
    wrapper and the commissioning tool run from their own snapshot tree.
  - The unit runs the snapshot with `-E -s`, from outside `/home`, and names
    neither relay unit.
  - The installer's install, rerun and remove paths; its rollback after a
    failed enable or a failed snapshot check; and its refusals of a conflicting
    unit, an unknown directory and a boot start that is still running. It never
    starts or stops a service.
- The retry and attempt tests patch `subprocess.run`, not the wrapper's own
  `run()`. The first reboot on the reference host (2026-12-27 12:16) failed
  before any attempt because `run()` and `attempt()` both passed `timeout`; a
  test that stubbed `run()` could not see it.
- On the reference host: `systemd-analyze verify` of the boot unit; the
  installer's preflight and `--apply`; then a reboot, after which
  `4play-turn-boot.service` reports success, both TURN units are active, and
  `tools/check-local-wan-edge.py --run` passes.

  Done 2026-12-27: after the fix, the reboot at 21:33 needed three attempts
  (the first two found the LAN address not yet assigned and changed nothing),
  TURN was running 29 seconds after boot, and the edge check passed.
