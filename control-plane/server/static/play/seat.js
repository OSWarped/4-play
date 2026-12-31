/* The /play page's browser seat: sign-in, API paths and media configuration.
   The seat cookie is HttpOnly and shared API secrets never enter JS. The paths
   under /client-v2/ are the browser-seat API, kept from the V2 client. */
(function (root) {
  "use strict";
  const headers = { "X-4Play-Client": "v2" };
  const TESTER_ACCESS = "/client-v2/tester-access";

  // Maps an /api/v1 path to the browser-seat facade; anything else is refused.
  function apiUrl(path, origin = root.location.origin) {
    const url = new root.URL(path, origin);
    if (url.origin !== origin || !url.pathname.startsWith("/api/v1/") || url.search || url.hash) throw Error("Invalid client API path");
    return `/client-v2/api/${url.pathname.slice("/api/v1/".length)}`;
  }

  async function waitForSession(initial, load, pause, timeout = 45000, clock = () => Date.now()) {
    const deadline = clock() + timeout;
    let session = initial;
    while (true) {
      if (["launch_failed", "allocation_failed", "runtime_lost", "stopped", "stopping", "terminated", "unhealthy"].includes(session.state)) {
        throw Error(session.failure_reason || "The game could not start. Please choose another game.");
      }
      if (session.state === "active" && session.connection_grant?.webrtc_signaling?.offer_path) return session;
      if (clock() >= deadline) throw Error("The game is taking too long to start. Check Active sessions before starting another.");
      await pause(500);
      session = await load(initial.id);
    }
  }

  // Only the tester gate's own refusal sends the browser to the sign-up page.
  function testerRedirect(status, body) {
    if (status === 401 && body?.code === "tester_access_required") root.location.replace(TESTER_ACCESS);
  }

  async function mediaConfiguration() {
    const response = await root.fetch("/client-v2/webrtc-config", { credentials: "same-origin", cache: "no-store", headers });
    const result = await response.json();
    if (!response.ok) {
      testerRedirect(response.status, result);
      throw Error(result.message || "Media configuration unavailable.");
    }
    return result;
  }

  async function bootstrap() {
    const response = await root.fetch("/client-v2/bootstrap", { method: "POST", credentials: "same-origin", headers: { ...headers, "Content-Type": "application/json" }, body: "{}" });
    if (!response.ok) {
      const error = await response.json().catch(() => ({}));
      testerRedirect(response.status, error);
      throw Error(error.message || "This seat could not connect. Please ask the site operator.");
    }
    return response.json();
  }

  const artworkEnvironment = {
    URL: root.URL, AbortController: root.AbortController,
    fetch: (path, options) => root.fetch(apiUrl(path), { ...options, credentials: "same-origin" }),
  };

  const api = { apiUrl, waitForSession, headers, mediaConfiguration, bootstrap, artworkEnvironment, TESTER_ACCESS };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  root.FourPlaySeat = api;
})(typeof window === "undefined" ? globalThis : window);
