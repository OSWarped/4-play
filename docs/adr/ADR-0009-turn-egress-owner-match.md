# ADR-0009: Match the TURN relay user positively in its egress policy

- Status: Accepted
- Date: 2026-12-27

## Context

The private TURN relay runs as the dedicated `turnserver` user. A host nftables
table, `inet fourplay_turn`, limits where that user may send packets. It is
rendered by `deploy/systemd/private_turn_bundle.py`, staged as `egress.nft` in
`/etc/4play-turn` and `/etc/4play-turn-policy1`, and loaded by
`4play-turn-egress.service` before the relay starts.

The first policy began its output chain with:

```
meta skuid != <turnserver uid> return
```

followed by the relay restrictions, ending in `counter drop`. The intent was to
exempt every other process. But nftables can only read a packet's owner while
the packet belongs to a socket an application still holds. Once an application
calls `close()` with data still queued, the kernel sends the rest from an
orphaned socket. `meta skuid` then has no value, the rule does not match, and
the packet falls through to the drops. The same applies to some FINs, resets and
TIME_WAIT acknowledgements.

On the reference host this stalled TCP for every service whenever the table was
loaded: a response cut short wherever the server closed right after writing.
On 2026-12-27 it stopped nginx relaying a 200 KB `/api/v1/sessions` response to
Admin at about 114 KB. A namespace test that delays the reader so the sender
closes with data queued delivered 0 of 10 transfers under the first policy. The
host had also accumulated 43,203 TCP retransmission timeouts while the relay ran
from 2026-10-21 to 2026-12-05.

## Decision

The output chain selects the relay user positively and jumps to the unchanged
restrictions:

```
chain output {
  type filter hook output priority -10; policy accept;
  meta skuid <turnserver uid> jump relay
}
chain relay {
  ... the same nine rules, ending in counter drop ...
}
```

A packet whose owner cannot be read no longer matches, so it is accepted by the
chain policy.

The first renderer is kept as `legacy_egress_rules` only so that
`deploy/systemd/upgrade-turn-egress-policy.py` can recognise the installed
bundles. That tool runs only with TURN stopped and the table removed. It
requires both bundles to match the first policy exactly, reruns the namespace
egress test, then atomically replaces `egress.nft` and the two receipts and
restores every replaced file if anything fails. It never changes the secret,
service units, installed unit files, services or loaded rules.

## Alternatives considered

- **Keep the `!=` guard and add `ct state established accept` before the
  drops.** This would also pass the relay's own established traffic past its
  restrictions, and it still drops orphaned packets whose connection tracking
  is gone.
- **Match by cgroup (`socket cgroupv2`).** This has the same limitation: the
  cgroup is read through the socket.
- **Mark the relay's packets in the service and match the mark.** A mark set by
  the relay is set by the process being confined, which defeats the purpose.
- **Remove the egress policy.** The relay must not reach LAN or loopback
  services, so this is not acceptable.

## Consequences

### Benefits

- No process other than the relay can be affected by the policy, whatever the
  state of its sockets.
- The relay's restrictions are byte-for-byte unchanged.

### Costs and risks

- Orphaned packets from the relay itself are now accepted. The relay is
  configured with `no-tcp-relay`, so it opens no TCP connections to peers, and
  UDP has no orphaned sends. Its orphaned packets can only continue client
  connections on port 3478 that the policy already allowed.
- Hosts staged with the first policy need the one-time upgrade before TURN is
  started again. Until then every bundle verifier refuses them.

## Validation

- `tools/test-private-turn-bundle.py`: only the relay UID reaches the
  restrictions, there is no `!=`, and the restrictions match the first policy.
- `tools/test-private-turn-egress.py` (root, private namespace): the existing
  allow and deny cases, plus a non-relay TCP sender that closes with 400 KB
  queued, which must arrive in full.
- `tools/test-turn-egress-upgrade.py`: the upgrade changes only the policy and
  receipts, refuses bundles that match neither policy, rolls back on a failed
  write or failed verification, refuses while the table is loaded, and is a
  no-op on a second run.
- On the reference host: after the upgrade and `start-local-only-turn.py
  --apply`, closed-socket loopback transfers complete with TURN running, and
  `tools/check-local-wan-edge.py --run` passes.
