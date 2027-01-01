# Systemd Reference Server Setup

These files are the Phase 3 reference deployment templates for the Linux
runtime/control server.

## Install

From the server repository:

```bash
cd ~/src/4-play
sudo deploy/systemd/install-reference-server.sh
```

The installer:

- creates `/etc/4play/4play.env` from `4play.env.example` if it does not
  already exist
- installs the control-plane, runtime-host-agent, and optional experimental
  WebRTC spike publisher unit files
- reloads systemd
- does not start services automatically

Review the environment file before starting services:

```bash
sudo nano /etc/4play/4play.env
```

The reference deployment should use the checked-in test catalog unless a
site-specific catalog has been created:

```text
FOURPLAY_CATALOG_PATH=/home/blake/src/4-play/catalog/test-catalog.json
```

Then enable and start:

```bash
sudo systemctl enable --now 4play-control-plane.service
sudo systemctl enable --now 4play-runtime-host-agent.service
```

Demanding games need the processor at full clock; with the `powersave` governor
NFL Blitz 2000 ran 3 to 4% slow. This sets `performance` now and at every boot
(stopping the service goes back to `powersave`). On a host that is already set
up, install just this unit; it restarts nothing else:

```bash
sudo install -m 0644 deploy/systemd/4play-cpu-performance.service /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now 4play-cpu-performance.service
```

For browser-native media spike testing, there are two temporary publisher
ownership modes.

The older standalone mode uses a separate systemd service. It listens only on
`127.0.0.1:18080`; the browser talks to it through the authenticated
control-plane proxy configured by `FOURPLAY_WEBRTC_TEST_PATTERN_PUBLISHER_URL`.

```bash
sudo systemctl enable --now 4play-webrtc-spike-publisher.service
sudo systemctl restart 4play-control-plane.service
```

The newer roadmap-aligned mode lets the runtime-host agent own the publisher
lifecycle. Use this mode when testing host-agent supervision, and stop/disable
the standalone publisher service first so both processes do not compete for
`127.0.0.1:18080`:

```bash
sudo systemctl disable --now 4play-webrtc-spike-publisher.service
sudo sed -i 's|^FOURPLAY_WEBRTC_TEST_PATTERN_SUPERVISED=.*|FOURPLAY_WEBRTC_TEST_PATTERN_SUPERVISED=1|' /etc/4play/4play.env
sudo systemctl restart 4play-runtime-host-agent.service
sudo systemctl restart 4play-control-plane.service
```

Real per-session WebRTC publishers are now available as an experimental,
opt-in path. Leave this off for normal FFplay/UDP operation. When testing
browser-native real-session media, verify prerequisites first:

```bash
cd ~/src/4-play
bash deploy/systemd/check-browser-media-prereqs.sh
```

Then enable the runtime-host-owned raw-session publishers and the matching
control-plane proxy template:

```bash
sudo sed -i 's|^FOURPLAY_WEBRTC_SESSION_PUBLISHERS=.*|FOURPLAY_WEBRTC_SESSION_PUBLISHERS=1|' /etc/4play/4play.env
sudo sed -i 's|^FOURPLAY_WEBRTC_SESSION_PUBLISHER_URL_TEMPLATE=.*|FOURPLAY_WEBRTC_SESSION_PUBLISHER_URL_TEMPLATE=http://127.0.0.1:{webrtc_signal_port}/sessions/{session_id}/offer|' /etc/4play/4play.env
sudo systemctl restart 4play-control-plane.service 4play-runtime-host-agent.service
```

Default session publisher ports are deterministic:

```text
webrtc_signal_port = 43000 + (input_udp_port - 42000)
```

So a session using input port `42001` gets WebRTC signaling port `43001`.
The runtime-host agent only advertises `web_rtc` when the flag is enabled, the
publisher script is present, and the GStreamer raw-media WebRTC stack is
present.

For the reference headless MAME runtime, skip startup warnings and game-info
screens so games can begin producing raw media without local UI
acknowledgement:

```bash
sudo sed -i 's/^skip_warnings .*/skip_warnings             1/' /opt/4play/config/mame/ui.ini
sudo sed -i 's/^skip_gameinfo .*/skip_gameinfo             1/' /opt/4play/config/mame/mame.ini
sudo systemctl restart 4play-runtime-host-agent.service
```

Check status:

```bash
systemctl status \
  4play-control-plane.service \
  4play-runtime-host-agent.service \
  4play-webrtc-spike-publisher.service
```

Run diagnostics:

```bash
cd ~/src/4-play
tools/phase-3-diagnostics.sh
```

If the service installation created a fresh control-plane database, restore the
reference presentation metadata and placeholder assets:

```bash
cd ~/src/4-play
FOURPLAY_CONTROL_PLANE_URL=http://127.0.0.1:8080 \
FOURPLAY_SEAT_API_TOKEN=phase-1c-seat-token-2026 \
./target/release/catalog-admin seed-known-metadata

FOURPLAY_CONTROL_PLANE_URL=http://127.0.0.1:8080 \
FOURPLAY_SEAT_API_TOKEN=phase-1c-seat-token-2026 \
./target/release/catalog-admin seed-placeholders \
  --asset-root /home/blake/src/4-play/data/assets \
  --update-metadata

FOURPLAY_CONTROL_PLANE_URL=http://127.0.0.1:8080 \
FOURPLAY_SEAT_API_TOKEN=phase-1c-seat-token-2026 \
./target/release/catalog-admin report
```

## Firewall

Generate the firewall plan from the same environment file used by systemd:

```bash
cd ~/src/4-play
FOURPLAY_ENV_FILE=/etc/4play/4play.env \
FOURPLAY_TRUSTED_SOURCE=192.168.20.0/24 \
tools/phase-3-firewall-plan.sh
```

For the default reference ranges, this prints:

```bash
sudo ufw allow from 192.168.20.0/24 to any port 8080 proto tcp
sudo ufw allow from 192.168.20.0/24 to any port 41000:41099 proto udp
sudo ufw allow from 192.168.20.0/24 to any port 42000:42099 proto udp
```

If the host does not use `ufw`, apply equivalent rules for the active firewall.
The planner also prints nftables-style equivalents.

Browser WebRTC uses a separate bounded ICE UDP pool, default `50000:50999`.
The legacy `41000` media and `42000` input ranges above are not its media policy.
Print source-restricted WebRTC commands from the actual systemd environment:

```bash
sudo python3 tools/webrtc-firewall-plan.py \
  --env-file /etc/4play/4play.env \
  --source 192.168.20.0/24 \
  --source 192.168.0.186
```

This command only reads selected configuration and prints a plan; it never applies
rules or executes environment-file contents. Review the output before applying.
Only one firewall manager should own the rules. See
[bounded WebRTC UDP validation](../../docs/testing/WEBRTC-BOUNDED-UDP.md) for
activation, diagnostics, limitations, and removal of the temporary all-UDP rule.
