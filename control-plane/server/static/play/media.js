/* Receiver diagnostics and credential scheduling: never buffer media or expose grants. */
(() => {
  class CredentialRenewal {
    constructor(delay, renew, environment = globalThis) {
      this.env = environment;
      this.renew = renew;
      this.timer = null;
      this.stopped = false;
      this.deadline = null;
      this.delay = Number.isSafeInteger(delay) && delay >= 1000 && delay <= 3600000 ? delay : null;
      this.tick = () => {
        if (this.stopped || this.deadline === null || this.env.performance.now() < this.deadline) return;
        // A promotion/leave transition may briefly own negotiation. Retry the
        // scheduling decision, not a failed network request, on the next tick.
        if (this.renew() !== false) this.stop();
      };
    }
    start() {
      if (this.stopped || this.timer !== null || this.delay === null) return;
      this.deadline = this.env.performance.now() + this.delay;
      this.timer = this.env.setInterval(this.tick, 1000);
      this.env.document?.addEventListener("visibilitychange", this.tick);
    }
    stop() {
      this.stopped = true;
      if (this.timer !== null) this.env.clearInterval(this.timer);
      this.timer = null;
      this.env.document?.removeEventListener("visibilitychange", this.tick);
    }
  }
  class BrowserMediaMonitor {
    constructor(peer, report, environment = globalThis) {
      this.peer = peer;
      this.report = report;
      this.env = environment;
      this.timer = null;
      this.stopped = false;
      this.busy = false;
      this.previous = new Map();
      this.lastProgress = null;
      this.lastSound = null;
      this.startedAt = 0;
      this.sampledAt = 0;
    }

    start() {
      if (this.timer !== null || this.stopped) return;
      this.startedAt = this.sampledAt = this.env.performance.now();
      this.timer = this.env.setInterval(() => this.sample(), 1000);
      this.sample();
    }

    async sample() {
      if (this.stopped || this.busy) return;
      this.busy = true;
      try {
        const stats = await this.peer.getStats();
        if (this.stopped) return;
        const now = this.env.performance.now();
        let frames = 0, dropped = 0, lost = 0, jitter = 0, fps = 0;
        let video = false, progressed = false, sounded = false, rtt = null, decodeCounter = false;
        const next = new Map();
        stats.forEach((entry) => {
          if (entry.type === "candidate-pair" && entry.state === "succeeded" && entry.nominated) {
            rtt = entry.currentRoundTripTime ?? rtt;
          }
          if (entry.type !== "inbound-rtp") return;
          const kind = entry.kind || entry.mediaType;
          if (kind === "audio") {
            // Packets, not loudness: a quiet game still sends them.
            const progress = entry.packetsReceived ?? entry.bytesReceived ?? 0;
            sounded ||= progress > (this.previous.get(entry.id)?.progress ?? 0);
            next.set(entry.id, { progress });
          }
          if (kind !== "video") return;
          video = true;
          const count = entry.framesDecoded ?? 0;
          const progress = entry.framesDecoded ?? entry.bytesReceived ?? 0;
          decodeCounter ||= typeof entry.framesDecoded === "number";
          frames += count;
          dropped += entry.framesDropped ?? 0;
          lost += entry.packetsLost ?? 0;
          jitter = Math.max(jitter, entry.jitter ?? 0);
          const old = this.previous.get(entry.id);
          progressed ||= progress > (old?.progress ?? 0);
          if (old && entry.timestamp > old.timestamp && count >= old.frames) {
            fps += (count - old.frames) * 1000 / (entry.timestamp - old.timestamp);
          }
          next.set(entry.id, { frames: count, progress, timestamp: entry.timestamp });
        });
        this.previous = next;
        if (progressed) this.lastProgress = now;
        if (sounded) this.lastSound = now;
        const connected = this.peer.connectionState === "connected";
        // Time without a connection is the connection's trouble, not the picture's or
        // the sound's: each gets its full allowance again once connected.
        // So is a page that slept: nothing was watched, so nothing is known to have stopped.
        if (!connected || now - this.sampledAt > 5000) this.startedAt = now;
        this.sampledAt = now;
        const quiet = (last) => connected && now - Math.max(last ?? 0, this.startedAt) >= 3000;
        const stalled = quiet(this.lastProgress);
        // Only sound that was there can stop, and without a picture either the picture is
        // what to report.
        const silent = this.lastSound !== null && !stalled && quiet(this.lastSound);
        this.report({ video, frames, dropped, lost, jitterMs: jitter * 1000,
          rttMs: rtt === null ? null : rtt * 1000, fps, stalled, silent, progressed, decodeCounter });
      } catch {
        if (!this.stopped) this.report(null); // Some browsers omit receiver stats.
      } finally {
        this.busy = false;
      }
    }

    stop() {
      this.stopped = true;
      if (this.timer !== null) this.env.clearInterval(this.timer);
      this.timer = null;
      this.previous.clear();
    }
  }
  BrowserMediaMonitor.CredentialRenewal = CredentialRenewal;
  if (typeof module !== "undefined" && module.exports) module.exports = BrowserMediaMonitor;
  else globalThis.FourPlayBrowserMediaMonitor = BrowserMediaMonitor;
})();
