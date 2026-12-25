# Browser-native media implementation plan

## Status on 2026-12-24

- W0–W2 are implemented: hosts advertise `web_rtc`, the runtime host runs one
  raw-FIFO publisher per session, and the control plane proxies session offers.
- W3 is implemented in `/client` and Clients V2–V5. Gameplay input moved to the
  WebRTC data channel, relayed into the existing authenticated UDP input.
- W4: touch controls for mobile browsers exist
  ([record](../testing/MOBILE-TOUCH-CONTROLS.md)). In-page Admin/Producer
  WebRTC feeds and an OBS browser-source capture page are not built; production
  feeds still use UDP MPEG-TS.
- Routed-LAN players and spectators were accepted on 2026-10-14. WAN access
  through an invitation-gated edge and TURN relay is staged; internet media
  acceptance is not recorded.
- Browser media is opt-in (`FOURPLAY_WEBRTC_SESSION_PUBLISHERS`) and
  [ADR-0006](../adr/ADR-0006-browser-native-media.md) is still *Proposed*;
  native seats keep UDP/FFplay.

## Progress on 2026-10-12

The reference user confirmed real MAME video playback and clean music after the
whole-frame `appsrc` bridge and sample-count audio timing changes. Browser gameplay
input is now implemented via an unordered WebRTC data channel, server-authorized
player slots, and the existing authenticated UDP receiver. Automated tests cover
the real SCTP-to-UDP transport, and the user confirmed successful in-browser
gameplay. The Escape exit follow-up is implemented with manual confirmation pending.
See [browser input validation](../testing/WEBRTC-BROWSER-INPUT.md) for deployment,
controls, and tests. The experimental publisher still supports one browser peer
per MAME session; concurrent browser players/spectators are subsequent work.

## Progress on 2026-10-13

Browser receiver recovery now has a dedicated reconnect action, once-per-second
receiver diagnostics (decoded FPS, dropped frames, packet loss, jitter, and RTT),
and a warning when connected video stops progressing for three seconds. Stats
are observational: they do not change playback buffers or add media queues.
Disconnect/ICE failure releases gameplay input; reconnect keeps the current seat
or spectator grant rather than claiming another slot. Failed signaling retains
the Leave action, and obsolete peer callbacks cannot update a replacement view.
Twelve deterministic Node tests and the control-plane/protocol/host-agent Rust
tests pass. Real browser recovery and the earlier Escape change still require
manual confirmation after deployment.

Cross-subnet testing is deferred at the project owner's request. The experimental
fixed `FOURPLAY_WEBRTC_BROWSER_HOST_IP` was a known multi-machine limitation, now
addressed by the client-address increment below. TCP 8080 access alone still does
not establish WebRTC media connectivity; UDP firewall and router checks remain.

### Subsequent multi-peer increment

The owner confirmed the recovery/Exit/fullscreen increment works. Independent
browser peers are now implemented behind the same experimental publisher setting:
one shared complete-frame FIFO reader feeds bounded per-peer VP8/Opus pipelines.
Reconnect replaces only the authorized player slot or server-derived spectator
seat/grant key. Player UDP sockets/sequences persist across peer replacement;
view-only peers cannot forward controller input. Failed/disconnected/unconnected
peers are reaped, and the default cap is eight receivers per session.

Real Linux integration tests decoded simultaneous audio/video for two players and
a spectator, rejected a spectator's attempted data channel input, verified both
player UDP streams, and proved P1 continues through P2 and spectator reconnects.
This is transport-level validation using generated frames, not manual shared MAME
acceptance or a long CPU/latency soak. See
[multi-peer validation](../testing/WEBRTC-MULTI-PEER.md).

The initial implementation encodes separately per receiver to isolate negotiation
and failures while reusing the validated low-latency pipeline. This trades CPU
for simpler isolation; shared encoding/SFU optimization remains future work after
reference-host resource measurements. No extra raw-media queue was introduced.

### Spectator actions increment

The browser spectator view now has a bottom actions overlay. It slides into view
on keyboard, pointer, or standard-gamepad activity and hides after 3.5 seconds of
inactivity. Keyboard focus, pointer hover, and an in-progress join keep it visible;
reduced-motion preferences disable animation. The menu offers joinable positions,
fullscreen, reconnect, and leave. Position availability refreshes every five
seconds without changing media buffers or sending spectator input.

Join transitions reserve/connect on the control plane before requesting an input
channel. Slot conflicts keep the original spectator stream; cancelled or failed
acquisition cleans up the newly acquired slot. A successful handoff remembers only
token-safe runtime metadata and releases the old spectator grant. Promotion swaps
the server-identified spectator peer for its player peer, including at capacity.
Real Linux WebRTC tests verify that promotion leaves the other players running;
browser menu/fullscreen/joystick feel still needs manual acceptance.
See [spectator overlay validation](../testing/WEBRTC-SPECTATOR-OVERLAY.md).

### Client-address metadata increment

The control-plane listener now captures each connection's TCP peer and forwards
its non-loopback address to the local publisher through a private header. It
ignores client-supplied `Forwarded`, `X-Forwarded-For`, and private address headers.
Both raw-session and test-pattern publishers accept the metadata only from a
loopback signaling caller, validate the IP, and prefer it over the old fixed-IP
fallback. Direct publisher callers use their TCP address instead of HTTP headers.

Automated checks cover both reference/subnet IPs, spoofed address headers, IPv6
normalization, invalid metadata rejection, legacy manual fallback, and the shipped
raw HTTP handler. Real WebRTC/media tests continue to pass. This removes one
configuration obstacle; it does not open firewall ports, bypass router ACLs, add
STUN/TURN, or establish cross-subnet playback acceptance. Direct LAN access to the
control plane and same-host loopback publishers remain the supported reference
topology. See [client address validation](../testing/WEBRTC-CLIENT-ADDRESS.md).

### Bounded ICE UDP increment (2026-10-14)

Both GStreamer publishers now configure a host-only UDP ICE pool before gathering
candidates, default `50000-50999`. ICE-TCP is explicitly disabled, and SDP answers
with TCP, out-of-range, non-host, or no usable candidates fail instead of silently
opening an unplanned transport. Start/count are configurable; overlap with the
input/media pools is rejected. The agent's readiness probe checks the actual ICE
properties before advertising WebRTC capability.

The new read-only firewall planner parses selected systemd environment values as
data, requires trusted host/subnet sources, and prints UFW/nftables examples. It
does not execute environment contents, apply rules, or expose tokens.

Automated Linux tests cover bounded candidates, simultaneous decoded media/input,
promotion/reconnect, native ICE object cleanup, standalone test-pattern playback,
and an exhausted port range failing closed. A GStreamer 1.26.2 default-agent
floating-reference issue discovered during testing has a narrowly guarded native
ownership compatibility fix; critical errors are fatal in the integration checks.
The owner confirmed successful joining-player and spectator playback from
`192.168.0.186` across the routed LAN on 2026-10-14. Longer latency/resource tests
remain separate gates. See [bounded UDP validation](../testing/WEBRTC-BOUNDED-UDP.md).

### Repeatable stability/resource increment (2026-10-14)

The local multi-peer integration fixture now offers an optional timed soak with
decoded video/audio progress checks, input lease renewal and authenticated input
verification for every active player, periodic P2 reconnects, and continued
playback checks for unaffected peers. Process-local RSS, CPU, thread and descriptor
samples are emitted as token-free JSON records. A configurable combined-fixture
RSS ceiling can fail a run; no unmeasured production memory limit is invented.

These generated-media measurements include the publisher and three software
receivers in one process. They are not MAME host-only resource estimates, browser
latency measurements, music-sync acceptance, or a substitute for longer real
gameplay. See [automated soak guidance](../testing/WEBRTC-AUTOMATED-SOAK.md).

## Goal

Move the normal player/spectator video path from an external FFplay window into
the 4-Play client UI without increasing gameplay latency.

The target experience is:

```text
client UI
  ├─ game library / active sessions
  ├─ in-page game video
  ├─ join/spectate/actions overlay
  └─ keyboard/gamepad/touch input capture
```

FFplay and UDP MPEG-TS remain as the known-good fallback until browser-native
media proves itself under real gameplay.

## Non-negotiable latency requirements

Browser-native video must not ship as the default player path until it satisfies
these checks on the local network:

- controls still feel immediate while video is in-page/fullscreen;
- held direction and simultaneous button presses still work;
- audio remains synchronized to action within the range already achieved by the
  UDP/FFplay path;
- video does not introduce a persistent visible lag versus FFplay;
- frame drops are preferable to latency accumulation;
- session start/stop cleanup remains reliable;
- if the browser-native path fails, the client can fall back to UDP/FFplay.

Practical target for the first playable prototype:

- no perceptible input-to-photon regression versus FFplay;
- no growing buffer over time;
- no steady-state audio delay larger than the current good FFplay behavior.

## Architecture direction

WebRTC is the preferred player-seat media path.

```text
session-runtime / media publisher
  -> WebRTC media
  -> client RTCPeerConnection
  -> <video srcObject=remoteStream>

client input
  -> existing authenticated input channel initially
  -> optional WebRTC data channel later
```

The current UDP MPEG-TS path stays intact:

```text
session-runtime
  -> UDP MPEG-TS
  -> FFplay / OBS / diagnostics
```

This dual-path transition avoids risking the working game loop while WebRTC is
developed.

## Phase W0: Contracts and guardrails

Status: started.

Implemented:

- `MediaTransport` protocol enum:
  - `udp_mpeg_ts`
  - `web_rtc`
- runtime-host capability field:
  - `media_transports`
- session/spectator request field:
  - `media_transport`
- session/spectator grant field:
  - `media_transport`
- runtime assignment field:
  - `media_transport`
- serde defaults preserve legacy `udp_mpeg_ts` behavior;
- current runtime host advertises only `udp_mpeg_ts`;
- current clients explicitly request `udp_mpeg_ts`;
- control plane rejects `web_rtc` requests with `unsupported_media_transport`
  until the publisher exists.
- `/webrtc-test` static diagnostics page with:
  - browser WebRTC/WebCodecs/MSE capability checks;
  - recv-only `RTCPeerConnection` lifecycle scaffold;
  - manual SDP offer/answer fields for early publisher experiments;
  - browser receiver stats for decoded frames, dropped frames, jitter, RTT, and
    packet loss;
  - placeholder `<video>` surface for future remote streams;
  - explicit latency guardrail notes.

Exit criteria:

- existing FFplay gameplay unaffected;
- protocol tests confirm legacy JSON defaults to `udp_mpeg_ts`;
- control-plane tests confirm WebRTC fails fast instead of silently downgrading.

## Phase W1: Browser playback spike

Status: audio/video proof of concept passed on the reference LAN.

Goal: prove in-page video can meet the latency bar before touching the default
player flow.

Deliverables:

- `/webrtc-test` or equivalent development page;
- JavaScript client that can:
  - create an `RTCPeerConnection`;
  - create a recv-only SDP offer for manual or automated signaling;
  - exchange offer/answer through a test signaling endpoint;
  - attach the remote `MediaStream` to a `<video>`;
  - display connection state, jitter/packet stats, dropped frames when available;
- one host-side publisher path using the fastest available practical stack.

Implemented:

- `/webrtc-test` can create a recv-only peer for video-only or video+audio.
- Browser can signal the standalone publisher through HTTP `/offer`.
- Browser can signal the standalone publisher through the authenticated
  control-plane experimental WebRTC proxy.
- Runtime-host-agent can optionally supervise the test-pattern publisher
  lifecycle with `FOURPLAY_WEBRTC_TEST_PATTERN_SUPERVISED=1`, which is the
  first step away from a standalone side service.
- The control plane exposes the production-shaped
  `POST /api/v1/sessions/{session_id}/webrtc/offer` contract.
- Session WebRTC signaling still fails closed by default, but the control plane
  can now proxy offers to an explicitly configured
  `FOURPLAY_WEBRTC_SESSION_PUBLISHER_URL_TEMPLATE` once a runtime-host-owned
  publisher service exists.
- `ConnectionGrant` and `SpectatorGrant` include optional token-safe
  `webrtc_signaling` metadata for future browser-native media handoff.
- Browser attaches the remote stream directly to an in-page `<video>`.
- Browser diagnostics log track attach/mute/unmute/end events.
- Receiver stats include decoded frames, dropped frames, audio samples decoded,
  packet loss, jitter, and RTT where available.
- The browser-served seat client now shows WebRTC readiness from the control
  plane and includes an in-page receiver scaffold that can post an SDP offer to
  a token-safe per-session `webrtc_signaling.offer_path` when a future runtime
  host supplies one.
- `tools/webrtc-gst-test-pattern.py` publishes a VP8 video test pattern and
  optional Opus audio ticks through GStreamer `webrtcbin`.
- `tools/webrtc-gst-raw-media-plan.py` records the planned GStreamer pipeline
  for future MAME raw FIFO input (`video.raw` BGR0/BGRX frames and `audio.pcm`
  signed 16-bit stereo PCM) without changing the live session-runtime path.
- `session-runtime` can optionally tee its existing raw MAME media bridge to
  secondary WebRTC raw FIFOs with `--webrtc-video-path` and
  `--webrtc-audio-path`. This preserves the current UDP/FFplay path and avoids
  attaching multiple readers to MAME's original FIFOs.
- `tools/webrtc-gst-raw-session-publisher.py` is the first true-MAME publisher
  spike. It reads the secondary raw FIFOs, encodes VP8/Opus with GStreamer
  `webrtcbin`, and accepts SDP offers on `/sessions/{session_id}/offer`.
- The publisher rewrites browser `.local` mDNS candidates to the HTTP request
  source IP for this spike.
- When signaling is proxied through the control plane, the publisher accepts
  `FOURPLAY_WEBRTC_BROWSER_HOST_IP` so candidate rewriting uses the real browser
  seat IP instead of `127.0.0.1`.
- The publisher defaults Opus payload type to `111`, matching Chrome/Edge's
  usual WebRTC Opus offer.

Validated:

- On 2026-10-11, the browser rendered the generated VP8 video test pattern.
- On 2026-10-11, the browser also received audible generated Opus audio ticks
  with the same in-page media surface.
- On 2026-10-11, the browser received generated audio/video through the
  authenticated control-plane proxy after setting
  `FOURPLAY_WEBRTC_BROWSER_HOST_IP=192.168.20.10`.

Candidate publisher stacks, in preferred experiment order:

1. GStreamer WebRTC pipeline if available on the Linux host.
2. Rust WebRTC publisher if dependency and codec integration are practical.
3. FFmpeg to a small WHIP/WebRTC gateway.

Latency gates:

- compare WebRTC test pattern latency against FFplay test pattern;
- confirm no growing delay after 10 minutes;
- confirm audio/video sync with an av-sync test pattern;
- record CPU load and dropped frames.

Current host readiness note:

- `deploy/systemd/check-browser-media-prereqs.sh` validates the GStreamer and
  Python GI packages needed for the spike.
- Do not enable `media_transport: "web_rtc"` in normal clients until the host
  advertises WebRTC support and the latency gates pass.

## Phase W2: Runtime-host WebRTC capability

Goal: make WebRTC a first-class optional media transport.

Control-plane changes:

- hosts advertise `web_rtc` only when the publisher stack is available;
- session creation may request `media_transport: "web_rtc"`;
- control plane allocates or returns a WebRTC signaling handoff;
  - first contract is implemented and guarded:
    `POST /api/v1/sessions/{session_id}/webrtc/offer`;
- grants expose only safe browser-facing signaling metadata.
  - protocol field is in place as optional `webrtc_signaling`;

Runtime-host changes:

- launch WebRTC publisher per session or per spectator grant;
  - first manual tool exists as `tools/webrtc-gst-raw-session-publisher.py`;
  - `runtime-host-agent` can now start a raw-session publisher beside each
    launched session when `FOURPLAY_WEBRTC_SESSION_PUBLISHERS=1`;
  - the initial routing model is deterministic:
    `webrtc_signal_port = 43000 + (input_udp_port - 42000)` by default;
  - the control plane session publisher template supports
    `{webrtc_signal_port}`, `{session_id}`, `{input_udp_port}`,
    `{media_udp_port}`, and `{runtime_host_id}` placeholders;
- bind publisher lifecycle to session lifecycle;
- expose health/state to the agent;
- cleanly stop publishers on session stop, runtime loss, and stale cleanup.

Latency gates:

- WebRTC session must not slow or destabilize existing UDP session launch;
- UDP and WebRTC can run side-by-side for the same session during migration;
- a failed WebRTC publisher must not kill the MAME session if UDP fallback is
  still available.

## Phase W3: Client UI integration

Goal: replace FFplay for normal player/spectator use when WebRTC is available.

Client changes:

- request `web_rtc` only when the user/client is configured for browser media;
- create `RTCPeerConnection` from the safe handoff;
- render in-page `<video>`;
  - initial scaffold is implemented in `/client` and stays dormant until grants
    include `webrtc_signaling`;
- keep overlay/menu controls in the same UI surface;
- allow fullscreen on the page/video element;
- keep FFplay fallback button/path.

Input strategy:

- keep the existing authenticated input channel initially to avoid changing two
  latency-sensitive systems at once;
- later evaluate WebRTC data channels for input only if they improve deployment
  or reliability without adding latency.

Later: browser input uses an unordered data channel whose messages the
publisher relays into the existing authenticated UDP input; see
[browser input](../testing/WEBRTC-BROWSER-INPUT.md).

Latency gates:

- gameplay with in-page video must feel as tight as current FFplay;
- keyboard focus must remain correct in windowed and fullscreen modes;
- gamepad input must keep working when video is focused/fullscreen;
- Esc/Stop must tear down video and session cleanly.

## Phase W4: Producer and mobile follow-through

After player seats are stable:

- Admin/Producer console can open WebRTC spectator feeds in-page;
- OBS can use a browser source for WebRTC spectator/capture pages;
- mobile clients can use the same browser video plus touch overlay model;
- UDP MPEG-TS remains available for OBS/diagnostics where it is still useful.

## Current next development steps

1. Manually validate simultaneous browser players/spectators and reconnect in a
   real MAME session; keep the existing UDP/FFplay path available.
2. Record CPU/memory and latency during longer multi-peer play before accepting
   this as the normal shared-session transport or increasing the peer cap.
3. Validate the implemented spectator actions overlay and spectator-to-open-player
   transition, including keyboard/gamepad navigation, fullscreen, slot conflicts,
   and leaving while a join is pending.
4. Routed-LAN joining and spectating are manually accepted from `192.168.0.186`.
   Retain the bounded ICE port configuration/firewall guidance for other installs.
   Explicit reverse-proxy/NAT trust and STUN/TURN support remain subsequent work.
5. Validate longer browser gameplay soaks, resource ceilings, audio sync, and
   latency against the accepted FFplay experience before making WebRTC default.
6. Follow through with Admin/Producer browser capture and later mobile controls.

Later: item 4 was accepted on 2026-10-14, an
[automated soak](../testing/WEBRTC-AUTOMATED-SOAK.md) covers part of items 2
and 5, and mobile touch controls from item 6 exist. Longer real-gameplay soaks
and Admin/Producer browser capture remain open.

### End-user client V2 draft

The separate `/client-v2` draft adds operator-approved automatic browser seats,
animated cover browsing, automatic browser-viewer handoff, and the mobile
landscape layout correction. See [CLIENT-V2.md](CLIENT-V2.md) for the access
boundary and [validation](../testing/CLIENT-V2-VALIDATION.md) for activation.
This does not remove V1 or change the WebRTC latency/soak acceptance gates above.
