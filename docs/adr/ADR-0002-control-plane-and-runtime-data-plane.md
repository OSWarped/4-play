# ADR-0002: Separate Control Plane from Real-Time Runtime Traffic

- Status: Proposed
- Date: 2026-07-27

## Context

4-Play needs centralized discovery and orchestration, but controller input and gameplay media are latency-sensitive. Routing all traffic through the central API server would simplify topology while adding bandwidth, latency, and a single performance bottleneck.

## Proposed decision

The control-plane server would own identity, catalog, session state, host selection, and authorization.

After allocation, a seat would connect directly to the assigned runtime host for controller input, video, and audio using short-lived session-scoped credentials.

The server and runtime host agent may run on the same physical Linux machine in the first deployment.

## Alternatives considered

- relay all real-time traffic through the central server
- run a full emulator locally at every seat
- use a single monolithic process with no logical boundary

## Expected consequences

### Benefits

- preserves the terminal experience
- reduces unnecessary latency and bandwidth concentration
- allows runtime hosts to scale independently
- permits mixed Linux and Windows runtime hosts later

### Costs and risks

- more connection negotiation
- runtime hosts expose controlled network endpoints
- identity and authorization must be enforced consistently
- observability must correlate events across components
- direct connections may complicate reconnect and preview reuse

## Validation required

This ADR may move to Accepted after the Phase 1A feasibility work demonstrates that:

1. one seat can send input and receive synchronized video and audio from a runtime host on the wired reference network
2. the selected transport meets provisional latency and jitter goals
3. reconnect behavior is understandable and recoverable
4. runtime-host endpoints can be secured with session-scoped authorization
5. the approach does not prevent an efficient shared preview strategy

If these conditions are not met, relaying, hybrid routing, or local execution alternatives shall be reconsidered.

## Validation evidence (2026-12-24)

Status is unchanged; accepting this ADR is the project owner's decision. The
evidence against the conditions above:

1. Met. Phase 1A streamed synchronized video and audio to a Windows seat and
   accepted its input over the wired reference network
   ([Phase 1A decision](../testing/PHASE-1A-DECISION.md)).
2. Not measured objectively. Subjective play was accepted and objective timing
   was explicitly deferred rather than blocking (see the
   [roadmap](../ROADMAP.md#phase-1a--remote-play-feasibility)).
3. Met. Runtime loss returns seats to browsing, and player slots have reconnect
   leases ([Phase 1C](../testing/PHASE-1C-VALIDATION.md),
   [Phase 2](../testing/PHASE-2-SHARED-SESSION-VALIDATION.md)).
4. Met on the LAN. Each session's UDP input endpoint enforces a 128-bit,
   time-limited grant token; UDP media is not encrypted.
5. Met for the current scale: low-cost still previews and spectator media
   fan-out work without relaying through the control plane.

The browser path follows the same split: the control plane proxies only WebRTC
signaling, and media flows directly from the runtime host's per-session
publisher. For WAN testers, a TURN relay is the deliberate hybrid exception
this ADR anticipated.
