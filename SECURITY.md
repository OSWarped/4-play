# Security Policy

4-Play is pre-release. Do not expose the control plane, runtime hosts, or media
and input ports directly to the internet. The only intended internet path is
the invitation-gated HTTPS edge described in
[the WAN tester rollout](docs/operations/WAN-TESTER-ROLLOUT.md), which is
staged but has no recorded acceptance yet.

## Reporting

Please report vulnerabilities privately to the repository owner rather than opening a public issue.

## Current model

Last reviewed: 2026-12-24.

Credentials:

- `FOURPLAY_SEAT_API_TOKEN` is a bearer token for `/api/v1`, used by native
  seats, `catalog-admin`, and the Admin console.
- `FOURPLAY_RUNTIME_HOST_API_TOKEN` is the bearer token runtime-host agents use.
- Bearer tokens are compared in constant time and accepted only in the
  `Authorization` header.
- Browser seats get a signed `HttpOnly`, `SameSite=Strict` cookie scoped to
  `/client-v2`. It is issued only to clients on `FOURPLAY_BROWSER_SEAT_NETWORKS`
  and `FOURPLAY_BROWSER_SEAT_ORIGINS`, is marked `Secure` when served over
  HTTPS, and reaches only a fixed set of seat routes; Admin, runtime-host, and
  global session routes are refused.
- WAN testers redeem an expiring, revocable invitation for a
  `__Secure-fourplay_tester` admission cookie. Invitation codes and admission
  credentials are stored only as domain-separated SHA-256 hashes and are shown
  once.
- Each player's time-limited session grant carries a 128-bit token that the
  session's UDP input endpoint enforces.
- `FOURPLAY_WAN_EDGE_KEY` and `FOURPLAY_WAN_TURN_SECRET` are delivered to
  services as systemd credentials. `FOURPLAY_THEGAMESDB_API_KEY` stays on the
  server; browsers call it only through the control plane.

Known gaps against the expectations below:

- `/api/v1` has no roles. Every route accepts either bearer token, so the seat
  token is also the Admin credential and the runtime-host token can call seat
  and Admin routes. Treat both as administrator secrets.
- The control plane defaults to `127.0.0.1:8080`, but the
  [server environment template](deploy/systemd/4play.env.example) binds
  `0.0.0.0:8080` over plain HTTP, so bearer tokens cross the LAN unencrypted.
  Keep the reference table on a trusted, isolated network.
- The example systemd units run as an ordinary login account and set no
  sandboxing options.
- Native seats' MPEG-TS media and UDP input are not encrypted; input packets
  are checked against the session grant token. WebRTC encrypts browser
  media (DTLS-SRTP) and data-channel input (DTLS).

## Security expectations

These are the project's goals; see *Current model* for where it falls short.

- Treat seat clients and local networks as untrusted.
- Authenticate every seat, operator, and runtime host.
- Authorize actions by role and resource.
- Never transmit secrets in logs or URLs.
- Bind emulator-control and media services to explicitly configured interfaces.
- Store service credentials outside the repository.
- Validate game-package manifests and filesystem paths.
- Prevent clients from supplying arbitrary emulator command-line arguments.
- Default to least privilege for runtime processes and device access.

## Remote administration

The protected WAN edge exposes the Admin console and only the raw `/api/v1`
routes it calls ([ADR-0008](docs/adr/ADR-0008-remote-admin-through-protected-edge.md)).
Through the edge those routes require `FOURPLAY_ADMIN_API_TOKEN`; the seat and
runtime-host tokens are refused. Leave the Admin token unset to keep remote
administration disabled. Runtime-host and signaling routes are never published.
