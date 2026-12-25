const tokenInput = document.querySelector("#api-token");
const saveTokenButton = document.querySelector("#save-token");
const refreshButton = document.querySelector("#refresh");
const gameFilter = document.querySelector("#game-filter");
const createUserTokenButton = document.querySelector("#create-user-token");
const confirmCreateUserTokenButton = document.querySelector("#confirm-create-user-token");
const connectionDialog = document.querySelector("#connection-dialog");
const userTokenDialog = document.querySelector("#user-token-dialog");
const gameImportDialog = document.querySelector("#game-import-dialog");
const gameDetailsDialog = document.querySelector("#game-details-dialog");
const deleteGameDialog = document.querySelector("#delete-game-dialog");
let pendingDeletionGame = null;
let gameDetailsOpener = null;
let gameDetailsScrollY = 0;
// Initialize before any event handler can yield to the browser. The real loader
// is installed below after the import module is bound.
let loadGameImport = async () => {};
const viewMeta = {
  overview: ["Operations", "Overview"], sessions: ["Gameplay", "Sessions"],
  library: ["Content", "Library"], access: ["Security", "User access"], system: ["Infrastructure", "System"],
};

const state = {
  token: localStorage.getItem("fourplay.adminToken") || "",
  games: [],
  hosts: [],
  sessions: [],
  activeSessions: [],
  webrtcStatus: null,
  selectedSession: null,
  productionGrants: [],
  producerDestination: localStorage.getItem("fourplay.producerDestination") || "",
};

tokenInput.value = state.token;

document.querySelector("#connection-form").addEventListener("submit", connectAdmin);
document.querySelector("#toggle-token").addEventListener("click", () => {
  const showing = tokenInput.type === "text";
  tokenInput.type = showing ? "password" : "text";
  document.querySelector("#toggle-token").textContent = showing ? "Show" : "Hide";
});

refreshButton.addEventListener("click", refresh);
createUserTokenButton.addEventListener("click", () => userTokenDialog.showModal());
confirmCreateUserTokenButton.addEventListener("click", createUserToken);
gameFilter.addEventListener("input", renderGames);
document.querySelector("#open-connection").addEventListener("click", () => connectionDialog.showModal());
document.querySelector("#open-game-import").addEventListener("click", () => gameImportDialog.showModal());
document.querySelector("#close-game-import").addEventListener("click", () => gameImportDialog.close());
document.querySelector("#close-game-details").addEventListener("click", requestCloseGameDetails);
gameDetailsDialog.addEventListener("cancel", (event) => {
  event.preventDefault();
  requestCloseGameDetails();
});
gameDetailsDialog.addEventListener("click", (event) => {
  if (event.target === gameDetailsDialog) requestCloseGameDetails();
});
document.querySelector("#delete-game-form").addEventListener("submit", confirmDeleteGame);
document.querySelector("#mobile-menu").addEventListener("click", () => {
  const open = document.body.classList.toggle("nav-open");
  document.querySelector("#mobile-menu").setAttribute("aria-expanded", String(open));
});
document.querySelectorAll("[data-view], [data-go-view]").forEach((button) => {
  button.addEventListener("click", () => showView(button.dataset.view || button.dataset.goView));
});
window.addEventListener("hashchange", () => showView(location.hash.slice(1) || "overview", false));
showView(location.hash.slice(1) || "overview", false);
renderOperationsRunbook();
const attractSettings = FourPlayAttract.bind({
  panel: document.querySelector("#attract-panel"),
  games: () => state.games,
  request: async (method, path, body) => {
    const response = await fetch(path, {
      method, cache: "no-store",
      headers: { ...authHeaders(), ...(body === undefined ? {} : { "Content-Type": "application/json" }) },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    const result = await response.json().catch(() => ({}));
    if (!response.ok) throw Error(result.message || `${response.status} ${response.statusText}`);
    return result;
  },
});
loadGameImport = FourPlayGameImport.bind({
  panel: document.querySelector("#game-import-panel"), refreshed: refresh,
  request: async (path, body, method) => {
    const binary = body instanceof Blob;
    const response = await fetch(path, {
      method: method || (body === undefined ? "GET" : "POST"),
      headers: { ...authHeaders(), ...(body !== undefined ? {"Content-Type": binary ? "application/octet-stream" : "application/json"} : {}) },
      body: body === undefined ? undefined : binary ? body : JSON.stringify(body),
    });
    const result = await response.json();
    if (!response.ok) throw Error(result.message || "Game import request failed");
    return result;
  },
});

function authHeaders() {
  if (!state.token) return {};
  return { Authorization: `Bearer ${state.token}` };
}

async function fetchJson(path, protectedApi = true) {
  const response = await fetch(path, {
    headers: protectedApi ? authHeaders() : {},
  });
  if (!response.ok) {
    const body = await response.text();
    throw new Error(`${response.status} ${response.statusText}: ${body}`);
  }
  return response.json();
}

async function connectAdmin(event) {
  event.preventDefault();
  const result = document.querySelector("#connection-result");
  const candidate = tokenInput.value.trim();
  if (!candidate) {
    result.className = "connection-result bad";
    result.textContent = "Enter the seat API token first.";
    return;
  }
  saveTokenButton.disabled = true;
  saveTokenButton.textContent = "Testing…";
  result.className = "connection-result";
  result.textContent = "Testing this token against the server…";
  try {
    const response = await fetch("/api/v1/games", {headers:{Authorization:`Bearer ${candidate}`}, cache:"no-store"});
    if (!response.ok) {
      const detail = await response.text();
      throw new Error(`${response.status} ${response.statusText}${detail ? `: ${detail}` : ""}`);
    }
    state.token = candidate;
    localStorage.setItem("fourplay.adminToken", candidate);
    result.className = "connection-result good";
    result.textContent = "Connected. Loading the console…";
    setConnected(true);
    window.setTimeout(() => connectionDialog.close(), 250);
    await refresh();
  } catch (error) {
    result.className = "connection-result bad";
    result.textContent = `Connection failed: ${String(error.message || error)}`;
    setConnected(false);
  } finally {
    saveTokenButton.disabled = false;
    saveTokenButton.textContent = "Test and connect";
  }
}

async function refresh() {
  loadGameImport();
  loadUserTokens();
  refreshButton.disabled = true;
  refreshButton.textContent = "Refreshing…";
  setText("#health-status", "Loading…");
  try {
    const [health, hosts, games, sessions, activeSessions, webrtcStatus] = await Promise.all([
      fetchJson("/health", false),
      fetchJson("/api/v1/runtime-hosts"),
      fetchJson("/api/v1/games"),
      fetchJson("/api/v1/sessions"),
      fetchJson("/api/v1/active-sessions"),
      fetchJson("/api/v1/experimental/webrtc/status"),
    ]);

    state.hosts = hosts.hosts || [];
    state.games = games.games || [];
    state.sessions = sessions.sessions || [];
    state.activeSessions = activeSessions.sessions || [];
    state.webrtcStatus = webrtcStatus;

    setText("#health-status", health.status || "unknown");
    setText("#host-count", String(state.hosts.length));
    setText("#game-count", String(state.games.length));
    setText("#active-session-count", String(state.activeSessions.length));
    setText("#webrtc-status", webrtcSummary(webrtcStatus));

    renderHosts();
    renderActiveSessions();
    renderGames();
    attractSettings.load();
    renderDiagnostics();
    renderSnapshot({ health, hosts, activeSessions, sessions, webrtcStatus });
    setConnected(true);
    document.querySelector("#last-updated").textContent = `Updated ${new Date().toLocaleTimeString([], {hour:"numeric", minute:"2-digit"})}`;
  } catch (error) {
    setText("#health-status", "Error");
    setText("#webrtc-status", "Unknown");
    renderSnapshot({ error: String(error) });
    setConnected(false);
    toast(String(error), "bad");
  } finally {
    refreshButton.disabled = false;
    refreshButton.textContent = "Refresh";
  }
}

function showView(view, updateHash = true) {
  if (!viewMeta[view]) view = "overview";
  document.querySelectorAll("[data-admin-view]").forEach((section) => {
    const active = section.dataset.adminView === view;
    section.hidden = !active; section.classList.toggle("is-active", active);
  });
  document.querySelectorAll("#admin-navigation [data-view]").forEach((button) => {
    if (button.dataset.view === view) button.setAttribute("aria-current", "page"); else button.removeAttribute("aria-current");
  });
  [document.querySelector("#view-eyebrow").textContent, document.querySelector("#view-title").textContent] = viewMeta[view];
  document.body.classList.remove("nav-open");
  document.querySelector("#mobile-menu").setAttribute("aria-expanded", "false");
  if (updateHash && location.hash !== `#${view}`) history.pushState(null, "", `#${view}`);
  window.scrollTo({top: 0, behavior: "smooth"});
}

function setConnected(connected) {
  document.querySelector("#connection-dot").classList.toggle("connected", connected);
  document.querySelector("#connection-label").textContent = connected ? "Connected" : "Not connected";
  document.querySelector("#open-connection").textContent = connected ? "Connection" : "Connect";
  const alert = document.querySelector("#overview-alert");
  alert.classList.toggle("good", connected);
  alert.textContent = connected ? "All admin services responded successfully." : "Admin connection failed. Check the saved token and server availability.";
}

function toast(message, tone = "good") {
  const element = document.createElement("div");
  element.className = `toast ${tone}`; element.textContent = message;
  document.querySelector("#toast-region").append(element);
  window.setTimeout(() => element.remove(), 4000);
}

async function tokenRequest(path, options = {}) {
  const response = await fetch(path, { ...options, headers: { ...authHeaders(), ...(options.body ? {"Content-Type":"application/json"} : {}) } });
  if (response.status === 204) return null;
  const result = await response.json().catch(() => ({}));
  if (!response.ok) throw new Error(result.message || `Token request failed (${response.status})`);
  return result;
}

async function loadUserTokens() {
  const container = document.querySelector("#user-tokens");
  try {
    const result = await tokenRequest("/api/v1/admin/tester-invitations");
    const invitations = result.invitations || [];
    container.classList.remove("muted");
    replaceChildren(container, invitations.map(renderUserToken));
    if (!invitations.length) container.textContent = "No user tokens have been created.";
  } catch (error) {
    container.classList.add("muted");
    container.textContent = String(error.message || error);
  }
}

function renderUserToken(invitation) {
  const element = item();
  const expired = invitation.expires_ms !== null && invitation.expires_ms <= Date.now();
  const status = invitation.revoked ? "Revoked" : expired ? "Expired" : "Active";
  element.innerHTML = `<h3>${escapeHtml(invitation.label || `Access ${invitation.id.slice(0, 8)}`)}</h3>
    <span class="pill ${status === "Active" ? "good" : "bad"}">${status}</span>
    <span class="pill">${invitation.expires_ms === null ? "Never expires" : `Expires ${escapeHtml(new Date(invitation.expires_ms).toLocaleString())}`}</span>
    <span class="pill">${escapeHtml(String(invitation.used_seats))} / ${escapeHtml(String(invitation.max_seats))} enrolled</span>
    <p class="muted">Created ${escapeHtml(new Date(invitation.created_ms).toLocaleString())}</p>`;
  if (!invitation.revoked) {
    const button = document.createElement("button");
    button.type = "button"; button.className = "danger"; button.textContent = "Revoke";
    button.addEventListener("click", async () => {
      if (!confirm("Revoke this token and all browser access created from it?")) return;
      try { await tokenRequest(`/api/v1/admin/tester-invitations/${encodeURIComponent(invitation.id)}`, {method:"DELETE"}); toast("User access revoked"); await loadUserTokens(); }
      catch (error) { toast(error.message || String(error), "bad"); }
    });
    element.append(button);
  }
  return element;
}

async function createUserToken() {
  const lifetime = document.querySelector("#user-token-lifetime").value;
  const maxSeats = Number(document.querySelector("#user-token-seats").value);
  const label = document.querySelector("#user-token-label").value.trim();
  const output = document.querySelector("#new-user-token");
  try {
    confirmCreateUserTokenButton.disabled = true;
    const result = await tokenRequest("/api/v1/admin/tester-invitations", {method:"POST", body:JSON.stringify({label, lifetime_hours:lifetime === "forever" ? null : Number(lifetime), max_seats:maxSeats})});
    userTokenDialog.close();
    output.hidden = false;
    output.innerHTML = `<strong>Copy this token now—it will not be shown again.</strong><code>${escapeHtml(result.token)}</code><button type="button">Copy token</button>`;
    output.querySelector("button").addEventListener("click", async () => { await navigator.clipboard.writeText(result.token); toast("Invitation copied"); });
    await loadUserTokens();
  } catch (error) {
    output.hidden = false; output.textContent = String(error.message || error);
    userTokenDialog.close();
  } finally {
    confirmCreateUserTokenButton.disabled = false;
  }
}

function webrtcSummary(status) {
  if (!status) return "Unknown";
  const webRtcHostCount = status.web_rtc_runtime_hosts?.length || 0;
  if (status.session_publisher_available) {
    return `${webRtcHostCount} hosts`;
  }
  if (webRtcHostCount) {
    return "Hosts gated";
  }
  if (status.test_pattern_proxy_configured) {
    return "Spike only";
  }
  return "Off";
}

function renderHosts() {
  const container = document.querySelector("#hosts");
  replaceChildren(container, state.hosts.map(renderHost));
}

function renderHost(host) {
  const element = item();
  const statusClass = host.status === "online" ? "good" : "bad";
  element.innerHTML = `
    <h3>${escapeHtml(host.display_name || host.id)}</h3>
    <span class="pill ${statusClass}">${escapeHtml(host.status || "unknown")}</span>
    <span class="pill">${escapeHtml(host.capabilities?.operating_system || "unknown")}</span>
    <span class="pill">${escapeHtml(String(host.active_session_count ?? 0))} active</span>
    ${host.capabilities?.media_transports?.includes("web_rtc") ? `<span class="pill good">web_rtc</span>` : ""}
    <p class="muted">${escapeHtml(host.capabilities?.data_plane_address || "")}</p>
  `;
  return element;
}

function renderActiveSessions() {
  const container = document.querySelector("#active-sessions");
  replaceChildren(container, state.activeSessions.map(renderActiveSession));
  const overview = document.querySelector("#overview-sessions");
  replaceChildren(overview, state.activeSessions.slice(0, 4).map(renderActiveSession));
  document.querySelector("#nav-session-count").textContent = String(state.activeSessions.length);
}

function renderActiveSession(session) {
  const element = item();
  const fullSession = state.sessions.find((candidate) => candidate.id === session.id);
  const slots = (session.player_slots || [])
    .map((slot) => {
      const label = slot.label || `P${slot.player_number}`;
      const stateText = slot.seat_id
        ? `${slot.state || "occupied"} by ${slot.seat_id}`
        : slot.state || "open";
      return `<span class="pill">${escapeHtml(label)}: ${escapeHtml(stateText)}</span>`;
    })
    .join("");
  element.innerHTML = `
    <h3>${escapeHtml(session.display_name || session.game_id)}</h3>
    <span class="pill good">${escapeHtml(session.state || "active")}</span>
    <span class="pill">${escapeHtml(session.runtime_host_id || "")}</span>
    <span class="pill">${escapeHtml(String(session.active_spectator_count ?? 0))} spectators</span>
    <span class="pill">media ${escapeHtml(String(fullSession?.connection_grant?.media_udp_port || "unknown"))}</span>
    <div>${slots}</div>
    <button type="button" data-session-id="${escapeHtml(session.id)}">Production notes</button>
  `;
  element.querySelector("button").addEventListener("click", () => {
    showView("sessions");
    renderProduction(session);
  });
  return element;
}

function renderGames() {
  const query = gameFilter.value.trim().toLowerCase();
  const filtered = state.games.filter((game) => {
    const haystack = `${game.metadata?.sort_title || ""} ${game.display_name} ${game.id} ${game.metadata?.genre || ""}`.toLowerCase();
    return haystack.includes(query);
  }).sort((left, right) => {
    const leftName = left.display_name || left.id;
    const rightName = right.display_name || right.id;
    const leftSortTitle = left.metadata?.sort_title || leftName;
    const rightSortTitle = right.metadata?.sort_title || rightName;
    return leftSortTitle.localeCompare(rightSortTitle, undefined, { numeric: true, sensitivity: "base" })
      || leftName.localeCompare(rightName, undefined, { numeric: true, sensitivity: "base" });
  });
  const container = document.querySelector("#games");
  replaceChildren(container, filtered.map(renderGame));
  loadMediaPreviews(container);
}

function renderDiagnostics() {
  const container = document.querySelector("#diagnostics");
  const now = Date.now();
  const sessions = state.sessions || [];
  const nonterminal = sessions.filter((session) => !terminalSessionStates().has(session.state));
  const failed = sessions.filter((session) => failureSessionStates().has(session.state));
  const stopping = sessions.filter((session) => session.state === "stopping");
  const stale = nonterminal.filter((session) => {
    const updated = Number(session.updated_unix_ms || 0);
    return updated > 0 && now - updated > 10 * 60 * 1000;
  });
  const cards = [
    diagnosticMetric("Non-terminal", nonterminal.length, "Sessions still in progress or cleanup."),
    diagnosticMetric("Stopping", stopping.length, "Sessions waiting for runtime shutdown."),
    diagnosticMetric("Failed", failed.length, "Terminal sessions that need operator review."),
    diagnosticMetric("Stale >10m", stale.length, "Non-terminal sessions without recent updates."),
  ];
  const details = [...stale, ...failed].slice(0, 8).map(renderDiagnosticSession);
  container.classList.remove("muted");
  container.innerHTML = `
    <div class="diagnostic-grid">${cards.join("")}</div>
    <div class="form-actions">
      <button type="button" id="cleanup-stale-sessions">Request stale cleanup</button>
      <span class="muted">Gracefully stops non-terminal sessions older than 10 minutes.</span>
    </div>
    <div id="cleanup-result"></div>
    <div class="stack">
      ${
        details.length
          ? details.join("")
          : `<p class="muted">No stale or failed sessions found.</p>`
      }
    </div>
  `;
  document.querySelector("#cleanup-stale-sessions").addEventListener("click", cleanupStaleSessions);
  container.querySelectorAll("[data-stop-diagnostic-session]").forEach((button) => {
    button.addEventListener("click", () => {
      const session = state.sessions.find(
        (candidate) => candidate.id === button.dataset.stopDiagnosticSession,
      );
      if (session) {
        stopSession(session);
      }
    });
  });
}

async function cleanupStaleSessions() {
  const result = document.querySelector("#cleanup-result");
  const confirmed = window.confirm(
    "Request graceful stop for every non-terminal session that has not updated in more than 10 minutes?",
  );
  if (!confirmed) {
    return;
  }
  result.innerHTML = `<p class="pill warn">Requesting stale cleanup...</p>`;
  try {
    const cleanup = await postJson("/api/v1/sessions/cleanup-stale", {
      stale_after_ms: 10 * 60 * 1000,
    });
    result.innerHTML = renderCleanupResult(cleanup);
    await refresh();
  } catch (error) {
    result.innerHTML = `<p class="pill bad">${escapeHtml(String(error))}</p>`;
  }
}

function renderCleanupResult(cleanup) {
  const requested = cleanup.requested || [];
  const stopped = requested
    .map(
      (session) => `
        <li>
          ${escapeHtml(session.game_id || session.session_id)}
          <span class="pill warn">${escapeHtml(session.state || "stopping")}</span>
          <span class="pill">${escapeHtml(String(Math.round((session.age_ms || 0) / 1000)))}s old</span>
        </li>
      `,
    )
    .join("");
  return `
    <div class="item">
      <h3>Stale cleanup requested</h3>
      <span class="pill ${requested.length ? "warn" : "good"}">${escapeHtml(String(cleanup.requested_count || 0))} stop requests</span>
      <span class="pill">${escapeHtml(String(cleanup.skipped_count || 0))} skipped</span>
      ${
        stopped
          ? `<ul>${stopped}</ul>`
          : `<p class="muted">No stale non-terminal sessions needed cleanup.</p>`
      }
    </div>
  `;
}

function renderOperationsRunbook() {
  const container = document.querySelector("#operations-runbook");
  if (!container) return;
  const steps = [
    {
      title: "Cleanup + smoke",
      description: "Gracefully clean stale sessions, then run the normal Phase 3 smoke check.",
      command: `cd ~/src/4-play
FOURPLAY_CONTROL_PLANE_URL=http://127.0.0.1:8080 \\
FOURPLAY_SEAT_API_TOKEN=<seat-api-token> \\
tools/phase-3-cleanup-sessions.sh --smoke`,
    },
    {
      title: "Strict idle smoke",
      description: "Use before/after physical table testing when no sessions should be active.",
      command: `cd ~/src/4-play
FOURPLAY_CONTROL_PLANE_URL=http://127.0.0.1:8080 \\
FOURPLAY_SEAT_API_TOKEN=<seat-api-token> \\
FOURPLAY_PHASE3_STRICT_IDLE=1 \\
FOURPLAY_PHASE3_STRICT_METADATA=1 \\
tools/phase-3-systemd-smoke.sh`,
    },
    {
      title: "Diagnostics bundle",
      description: "Collect the server state, listeners, services, child processes, and recent logs.",
      command: `cd ~/src/4-play
tools/phase-3-diagnostics.sh`,
    },
    {
      title: "Soak monitor",
      description: "Observe a family/party play session without controlling games or seats.",
      command: `cd ~/src/4-play
FOURPLAY_CONTROL_PLANE_URL=http://127.0.0.1:8080 \\
FOURPLAY_SEAT_API_TOKEN=<seat-api-token> \\
tools/phase-3-soak-monitor.sh \\
  --seconds 7200 \\
  --sample-seconds 30`,
    },
    {
      title: "Acceptance check",
      description: "Create a compact acceptance artifact after a soak run.",
      command: `cd ~/src/4-play
FOURPLAY_CONTROL_PLANE_URL=http://127.0.0.1:8080 \\
FOURPLAY_SEAT_API_TOKEN=<seat-api-token> \\
tools/phase-3-acceptance-check.sh \\
  --soak-results /tmp/4play-phase-3-soak-YYYYMMDD-HHMMSS`,
    },
  ];
  container.innerHTML = `
    <p class="muted">
      These commands are intentionally shown before browser execution is wired in. Run them from SSH on the Linux server.
    </p>
    <div class="runbook-grid">
      ${steps.map(renderRunbookStep).join("")}
    </div>
  `;
  container.querySelectorAll("[data-copy-command]").forEach((button) => {
    button.addEventListener("click", async () => {
      const index = Number(button.dataset.copyCommand || -1);
      const command = steps[index]?.command;
      if (!command) return;
      await navigator.clipboard.writeText(command);
      button.textContent = "Copied";
      window.setTimeout(() => {
        button.textContent = "Copy";
      }, 1400);
    });
  });
}

function renderRunbookStep(step, index) {
  return `
    <article class="item runbook-card">
      <h3>${escapeHtml(step.title)}</h3>
      <p class="muted">${escapeHtml(step.description)}</p>
      <pre class="command">${escapeHtml(step.command)}</pre>
      <button type="button" data-copy-command="${escapeHtml(String(index))}">Copy</button>
    </article>
  `;
}

function terminalSessionStates() {
  return new Set(["stopped", "allocation_failed", "launch_failed", "runtime_lost", "terminated"]);
}

function failureSessionStates() {
  return new Set(["allocation_failed", "launch_failed", "runtime_lost", "unhealthy", "terminated"]);
}

function diagnosticMetric(label, value, description) {
  const tone = value > 0 ? "warn" : "good";
  return `
    <article class="diagnostic-card">
      <span class="label">${escapeHtml(label)}</span>
      <strong class="${tone}">${escapeHtml(String(value))}</strong>
      <p class="muted">${escapeHtml(description)}</p>
    </article>
  `;
}

function renderDiagnosticSession(session) {
  const updated = Number(session.updated_unix_ms || 0);
  const age = updated ? `${Math.round((Date.now() - updated) / 1000)}s since update` : "unknown age";
  const canStop = !terminalSessionStates().has(session.state);
  return `
    <div class="item">
      <h3>${escapeHtml(session.game_id || session.id)}</h3>
      <span class="pill warn">${escapeHtml(session.state || "unknown")}</span>
      <span class="pill">${escapeHtml(session.runtime_host_id || "unknown host")}</span>
      <span class="pill">${escapeHtml(age)}</span>
      <p class="muted">${escapeHtml(session.failure_reason || "No failure reason recorded.")}</p>
      ${
        canStop
          ? `<button class="danger" type="button" data-stop-diagnostic-session="${escapeHtml(session.id)}">Request stop</button>`
          : ""
      }
    </div>
  `;
}

function renderGame(game) {
  const element = item();
  const metadata = game.metadata || {};
  const previewPath = primaryMediaPath(metadata);
  element.classList.add("clickable", "game-card");
  element.tabIndex = 0;
  element.setAttribute("role", "button");
  element.setAttribute("aria-label", `Edit ${game.display_name || game.id}`);
  element.innerHTML = `
    ${previewPath ? mediaPreview(previewPath, game.display_name || game.id, "game-thumbnail") : ""}
    <h3>${escapeHtml(game.display_name || game.id)}</h3>
    <span class="pill">${escapeHtml(game.id)}</span>
    <span class="pill">${escapeHtml(metadata.genre || "unknown genre")}</span>
    <span class="pill">${escapeHtml(String(metadata.player_count || game.availability?.[0]?.profile?.max_players || "?"))} players</span>
  `;
  const open = () => renderGameEditor(game, element);
  element.addEventListener("click", open);
  element.addEventListener("keydown", (event) => {
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      open();
    }
  });
  return element;
}

let cleanupMetadataProvider = null;
window.addEventListener("pagehide", () => cleanupMetadataProvider?.());
function renderGameEditor(game, opener = gameDetailsOpener) {
  cleanupMetadataProvider?.();
  const metadata = game.metadata || {};
  const slotCount = metadata.player_count || game.availability?.[0]?.profile?.max_players || 1;
  const previewPath = primaryMediaPath(metadata);
  const editor = document.querySelector("#game-editor");
  editor.classList.remove("muted");
  editor.innerHTML = `
    <form id="metadata-form" class="metadata-form">
      <div class="section-heading">
        <div>
          <p class="eyebrow">Metadata editor</p>
          <h3>${escapeHtml(game.display_name || game.id)}</h3>
        </div>
        <span class="pill">${escapeHtml(game.id)}</span>
      </div>
      <div class="metadata-preview-panel">
        ${
          previewPath
            ? mediaPreview(previewPath, game.display_name || game.id, "metadata-preview")
            : `<p class="muted">No preview media path is set yet.</p>`
        }
        <div>
          <p class="muted">
            Preview uses screenshot, artwork, marquee, or logo metadata in that order.
          </p>
          ${mediaLinks(metadata)}
        </div>
      </div>
      ${metadataInput("Sort title", "sort_title", metadata.sort_title)}
      ${metadataInput("Genre", "genre", metadata.genre)}
      ${metadataInput("Manufacturer", "manufacturer", metadata.manufacturer)}
      ${metadataInput("Release year", "release_year", metadata.release_year, "number", "e.g. 1989")}
      ${metadataInput("Player count", "player_count", metadata.player_count, "number", "1-16")}
      ${metadataInput("Attract priority", "attract_priority", metadata.attract_priority, "number", "1 shows first; blank follows the slide order")}
      ${metadataTextarea("Description", "description", metadata.description)}
      ${metadataTextarea("Control notes", "control_notes", metadata.control_notes)}
      <fieldset class="stream-profile-editor">
        <legend>Streaming performance</legend>
        <p class="muted">Override the captured video size for demanding games. Changes apply to newly started sessions.</p>
        <label>
          <span>Preset</span>
          <select id="stream-profile-preset">
            <option value="automatic">Automatic (game default)</option>
            <option value="quality">Quality (320 pixels wide)</option>
            <option value="balanced">Balanced (288 pixels wide)</option>
            <option value="performance">Performance (256 pixels wide)</option>
            <option value="custom">Custom</option>
          </select>
        </label>
        <div class="metadata-grid">
          ${metadataInput("Stream width", "stream_width", metadata.stream_width, "number", "even, 64-1920")}
          ${metadataInput("Stream height", "stream_height", metadata.stream_height, "number", "even, 64-1080")}
        </div>
      </fieldset>
      <div class="metadata-grid">
        ${metadataInput("Artwork path", "artwork_path", metadata.artwork_path, "text", "media/game/artwork.png")}
        ${metadataInput("Marquee path", "marquee_path", metadata.marquee_path, "text", "media/game/marquee.png")}
        ${metadataInput("Screenshot path", "screenshot_path", metadata.screenshot_path, "text", "media/game/screenshot.png")}
        ${metadataInput("Logo path", "logo_path", metadata.logo_path, "text", "media/game/logo.png")}
      </div>
      <details class="asset-upload-editor">
        <summary>Upload artwork/media asset</summary>
        <p class="muted">
          Choose a file to suggest a destination with the correct extension. Upload it,
          then click Save metadata to publish the image reference. Maximum file size: 10 MiB.
        </p>
        <label>
          <span>Destination asset path</span>
          <input id="asset-upload-path" type="text" placeholder="media/${escapeHtml(game.id)}/screenshot.png" />
        </label>
        <label>
          <span>Apply uploaded path to</span>
          <select id="asset-upload-field">
            <option value="screenshot_path">Screenshot path</option>
            <option value="marquee_path">Marquee path</option>
            <option value="artwork_path">Artwork path</option>
            <option value="logo_path">Logo path</option>
          </select>
        </label>
        <label>
          <span>File</span>
          <input id="asset-upload-file" type="file" />
        </label>
        <button id="upload-asset" type="button">Upload asset</button>
        <div id="asset-upload-result"></div>
      </details>
      <details id="provider-panel" class="provider-panel">
        <summary>Find metadata &amp; artwork on TheGamesDB</summary>
        <p class="muted">Server-side API key required. Search arcade matches, review changes, then Save metadata. Your own artwork and edits are preserved unless you explicitly select replacements.</p>
        <p id="provider-status" class="muted" role="status">Checking server provider configuration…</p>
        <div class="form-actions">
          <input id="provider-query" type="search" aria-label="TheGamesDB arcade title search" />
          <button id="provider-search" type="button">Search Arcade</button>
        </div>
        <div id="provider-results" class="stack" aria-live="polite"></div>
      </details>
      <details class="player-slot-editor">
        <summary>Player slot metadata</summary>
        <p class="muted">
          Optional labels, character names, and per-player artwork for seat selection and future overlays.
        </p>
        <div class="player-slot-grid">
          ${renderPlayerSlotFields(metadata.player_slots || [], slotCount)}
        </div>
      </details>
      <section class="danger-zone">
        <div><strong>Danger zone</strong><p class="muted">Permanently remove this game, its records, owned ROMs, and media.</p></div>
        <button id="open-delete-game" class="danger" type="button">Delete game…</button>
      </section>
      <div class="form-actions metadata-actions">
        <button type="submit">Save metadata</button>
        <button id="cancel-metadata-edit" class="secondary" type="button">Close</button>
      </div>
      <div id="metadata-result"></div>
    </form>
  `;
  const form = editor.querySelector("#metadata-form");
  form.dataset.dirty = "false";
  const markMetadataDirty = (event) => {
    if (event.target.matches("[name]")) form.dataset.dirty = "true";
  };
  form.addEventListener("input", markMetadataDirty);
  form.addEventListener("change", markMetadataDirty);
  bindStreamProfileEditor(form, game);
  cleanupMetadataProvider = FourPlayMetadataEditor.bind(form, game, { post: postJson, fetch, headers: authHeaders, escapeHtml });
  form.addEventListener("submit", (event) => saveGameMetadata(event, game));
  editor.querySelector("#cancel-metadata-edit").addEventListener("click", requestCloseGameDetails);
  editor.querySelector("#upload-asset").addEventListener("click", () => uploadAsset(form));
  editor.querySelector("#open-delete-game").addEventListener("click", () => openGameDeletion(game));
  const uploadPath = form.querySelector("#asset-upload-path");
  const uploadFile = form.querySelector("#asset-upload-file");
  const uploadField = form.querySelector("#asset-upload-field");
  let suggestedUploadPath = "";
  function suggestUploadPath() {
    const file = uploadFile.files?.[0];
    if (!file || (uploadPath.value.trim() && uploadPath.value !== suggestedUploadPath)) return;
    suggestedUploadPath = FourPlayAssetUpload.suggestedPath(game.id, uploadField.value, file);
    uploadPath.value = suggestedUploadPath;
  }
  uploadFile.addEventListener("change", suggestUploadPath);
  uploadField.addEventListener("change", suggestUploadPath);
  loadMediaPreviews(editor);
  if (!gameDetailsDialog.open) {
    gameDetailsOpener = opener || document.activeElement;
    gameDetailsScrollY = window.scrollY;
    gameDetailsDialog.showModal();
  }
}

function requestCloseGameDetails() {
  const form = gameDetailsDialog.querySelector("#metadata-form");
  if (form?.dataset.dirty === "true" && !window.confirm("Discard your unsaved game changes?")) return;
  closeGameDetails();
}

function closeGameDetails() {
  cleanupMetadataProvider?.();
  cleanupMetadataProvider = null;
  gameDetailsDialog.querySelector("#metadata-form")?.setAttribute("data-dirty", "false");
  if (gameDetailsDialog.open) gameDetailsDialog.close();
  window.scrollTo({ top: gameDetailsScrollY, behavior: "auto" });
  gameDetailsOpener?.focus?.({ preventScroll: true });
  gameDetailsOpener = null;
}

async function openGameDeletion(game) {
  pendingDeletionGame = game;
  const plan = document.querySelector("#delete-game-plan");
  const result = document.querySelector("#delete-game-result");
  const confirmation = document.querySelector("#delete-game-confirmation");
  const submit = document.querySelector("#confirm-delete-game");
  plan.className = "stack muted";
  plan.textContent = "Loading deletion preview…";
  result.textContent = "";
  confirmation.value = "";
  confirmation.placeholder = game.id;
  document.querySelector("#delete-game-confirm-label").textContent = `Type ${game.id} to confirm`;
  submit.disabled = true;
  deleteGameDialog.showModal();
  try {
    const value = await tokenRequest(`/api/v1/admin/games/${encodeURIComponent(game.id)}/deletion`);
    const files = value.files || [];
    plan.className = "stack";
    plan.innerHTML = `
      <div class="notice"><strong>This cannot be undone.</strong> The catalog entry, game records, primary ROM/CHD files, and game-specific pictures will be removed.</div>
      <div class="item"><strong>${escapeHtml(game.display_name || game.id)}</strong>
        <p class="muted">${escapeHtml(String(value.records?.sessions || 0))} historical sessions · ${escapeHtml(formatBytes(value.bytes || 0))}</p>
        ${files.length ? `<ul>${files.map(file => `<li>${escapeHtml(file.kind)}: ${escapeHtml(file.path)} (${escapeHtml(formatBytes(file.bytes || 0))})</li>`).join("")}</ul>` : `<p class="muted">No owned files were found; records and the manifest entry will still be removed.</p>`}
      </div>
      <p class="muted">Preserved: ${escapeHtml((value.preserves || []).join(", "))}. This protects other games that share dependencies.</p>
      ${value.blocked ? `<p class="notice">Deletion is blocked while this game has an active or stopping session.</p>` : ""}`;
    submit.disabled = Boolean(value.blocked);
  } catch (error) {
    plan.className = "stack";
    plan.innerHTML = `<p class="notice">${escapeHtml(String(error.message || error))}</p>`;
  }
}

async function confirmDeleteGame(event) {
  event.preventDefault();
  if (!pendingDeletionGame) return;
  const confirmation = document.querySelector("#delete-game-confirmation");
  const result = document.querySelector("#delete-game-result");
  const submit = document.querySelector("#confirm-delete-game");
  if (confirmation.value !== pendingDeletionGame.id) {
    result.className = "connection-result bad";
    result.textContent = `Type ${pendingDeletionGame.id} exactly.`;
    return;
  }
  submit.disabled = true;
  submit.textContent = "Deleting…";
  result.className = "connection-result";
  result.textContent = "Removing catalog, records, ROMs, and media…";
  try {
    const game = pendingDeletionGame;
    await deleteJson(`/api/v1/admin/games/${encodeURIComponent(game.id)}/deletion`, { confirmation: game.id });
    pendingDeletionGame = null;
    deleteGameDialog.close();
    closeGameDetails();
    toast(`${game.display_name || game.id} was permanently deleted.`);
    await refresh();
  } catch (error) {
    result.className = "connection-result bad";
    result.textContent = String(error.message || error);
  } finally {
    submit.disabled = false;
    submit.textContent = "Permanently delete";
  }
}

function formatBytes(value) {
  if (!Number.isFinite(value) || value <= 0) return "0 B";
  const units = ["B", "KiB", "MiB", "GiB"];
  const index = Math.min(Math.floor(Math.log(value) / Math.log(1024)), units.length - 1);
  return `${(value / (1024 ** index)).toFixed(index ? 1 : 0)} ${units[index]}`;
}

function primaryMediaPath(metadata) {
  return (
    metadata.screenshot_path ||
    metadata.artwork_path ||
    metadata.marquee_path ||
    metadata.logo_path ||
    ""
  );
}

function assetUrl(path) {
  return FourPlayAssetUpload.assetUrl(path);
}

function mediaPreview(path, alt, className) {
  return `
    <span class="${escapeHtml(className)}" data-media-preview="${escapeHtml(path)}" data-media-alt="${escapeHtml(alt)} preview">
      <span class="muted">Loading preview...</span>
    </span>
  `;
}

function mediaLinks(metadata) {
  const links = [
    ["screenshot", metadata.screenshot_path],
    ["artwork", metadata.artwork_path],
    ["marquee", metadata.marquee_path],
    ["logo", metadata.logo_path],
  ]
    .filter(([, path]) => path)
    .map(([label, path]) => `
      <a class="pill" href="${escapeHtml(assetUrl(path))}" target="_blank" rel="noreferrer">
        ${escapeHtml(label)}
      </a>
    `)
    .join("");
  return links || `<p class="muted">No media links available.</p>`;
}

async function loadMediaPreviews(root = document) {
  const previews = root.querySelectorAll("[data-media-preview]");
  await Promise.all(
    Array.from(previews).map(async (preview) => {
      const path = preview.dataset.mediaPreview;
      if (!path) {
        return;
      }
      try {
        const response = await fetch(assetUrl(path), { headers: authHeaders() });
        if (!response.ok) {
          throw new Error(`${response.status} ${response.statusText}`);
        }
        const blob = await response.blob();
        const objectUrl = URL.createObjectURL(blob);
        const image = document.createElement("img");
        image.src = objectUrl;
        image.alt = preview.dataset.mediaAlt || "media preview";
        image.loading = "lazy";
        image.addEventListener("load", () => URL.revokeObjectURL(objectUrl), { once: true });
        preview.replaceChildren(image);
      } catch (error) {
        preview.classList.add("missing-media");
        preview.innerHTML = `
          <span>
            <strong>Media not uploaded</strong>
            <small>${escapeHtml(path)}</small>
          </span>
        `;
        preview.title = String(error);
      }
    }),
  );
}

function metadataInput(label, name, value, type = "text", placeholder = "") {
  return `
    <label>
      <span>${escapeHtml(label)}</span>
      <input name="${escapeHtml(name)}" type="${escapeHtml(type)}" value="${escapeHtml(value ?? "")}" placeholder="${escapeHtml(placeholder)}" />
    </label>
  `;
}

function metadataTextarea(label, name, value) {
  return `
    <label>
      <span>${escapeHtml(label)}</span>
      <textarea name="${escapeHtml(name)}" rows="3">${escapeHtml(value ?? "")}</textarea>
    </label>
  `;
}

function renderPlayerSlotFields(playerSlots, slotCount) {
  const slotsByNumber = new Map(
    playerSlots.map((slot) => [Number(slot.player_number), slot]),
  );
  const count = Math.max(1, Math.min(16, Number(slotCount) || 1));
  return Array.from({ length: count }, (_, index) => {
    const playerNumber = index + 1;
    const slot = slotsByNumber.get(playerNumber) || {};
    return `
      <fieldset class="player-slot-card">
        <legend>Player ${playerNumber}</legend>
        <input type="hidden" name="slot_${playerNumber}_player_number" value="${playerNumber}" />
        ${metadataInput("Label", `slot_${playerNumber}_label`, slot.label, "text", `P${playerNumber}`)}
        ${metadataInput("Position", `slot_${playerNumber}_position`, slot.position, "text", `P${playerNumber}`)}
        ${metadataInput("Character", `slot_${playerNumber}_character`, slot.character, "text", "Character name")}
        ${metadataInput("Artwork path", `slot_${playerNumber}_artwork_path`, slot.artwork_path, "text", `media/game/p${playerNumber}.png`)}
      </fieldset>
    `;
  }).join("");
}

async function saveGameMetadata(event, game) {
  event.preventDefault();
  const form = event.currentTarget;
  const result = form.querySelector("#metadata-result");
  const metadata = metadataFromForm(form);
  result.innerHTML = `<p class="pill warn">Saving metadata...</p>`;
  try {
    const updated = await putJson(`/api/v1/games/${game.id}/metadata`, { metadata });
    const index = state.games.findIndex((candidate) => candidate.id === updated.id);
    if (index >= 0) {
      state.games[index] = updated;
    }
    form.dataset.dirty = "false";
    renderGames();
    renderGameEditor(updated);
    document.querySelector("#metadata-result").innerHTML = `
      <div class="item">
        <h3>Metadata saved</h3>
        <span class="pill good">${escapeHtml(updated.id)}</span>
        <p class="muted">The catalog view has been refreshed with the latest metadata.</p>
      </div>
    `;
  } catch (error) {
    result.innerHTML = `<p class="pill bad">${escapeHtml(String(error))}</p>`;
  }
}

async function uploadAsset(form) {
  const path = form.querySelector("#asset-upload-path").value.trim();
  const field = form.querySelector("#asset-upload-field").value;
  const fileInput = form.querySelector("#asset-upload-file");
  const result = form.querySelector("#asset-upload-result");
  const file = fileInput.files?.[0];
  if (!path || !file) {
    result.innerHTML = `<p class="pill bad">Choose a destination path and file.</p>`;
    return;
  }
  result.innerHTML = `<p class="pill warn">Uploading asset...</p>`;
  try {
    FourPlayAssetUpload.validateUpload(path, file);
    if (await assetExists(path)) {
      const confirmed = window.confirm(
        `Replace existing asset?\n\n${path}\n\nThis will overwrite the current file at that asset path.`,
      );
      if (!confirmed) {
        result.innerHTML = `<p class="pill warn">Upload cancelled; existing asset was not replaced.</p>`;
        return;
      }
    }
    await putRaw(`/api/v1/assets/${encodeAssetPath(path)}`, file);
    form.elements[field].value = path;
    form.dataset.dirty = "true";
    result.innerHTML = `
      <div class="item">
        <h3>Asset uploaded</h3>
        <span class="pill good">${escapeHtml(path)}</span>
        <p class="muted">The path was applied to ${escapeHtml(field)}. Save metadata to keep the reference.</p>
      </div>
    `;
  } catch (error) {
    result.innerHTML = `<p class="pill bad">${escapeHtml(String(error))}</p>`;
  }
}

async function assetExists(path) {
  const response = await fetch(assetUrl(path), { headers: authHeaders() });
  if (response.ok) {
    return true;
  }
  if (response.status === 404) {
    return false;
  }
  const text = await response.text();
  throw new Error(`${response.status} ${response.statusText}: ${text}`);
}

function encodeAssetPath(path) {
  return path
    .split("/")
    .map((segment) => encodeURIComponent(segment))
    .join("/");
}

function metadataFromForm(form) {
  const data = new FormData(form);
  const metadata = {};
  for (const field of [
    "sort_title",
    "description",
    "genre",
    "manufacturer",
    "artwork_path",
    "marquee_path",
    "screenshot_path",
    "logo_path",
    "control_notes",
  ]) {
    const value = String(data.get(field) || "").trim();
    if (value) {
      metadata[field] = value;
    }
  }
  for (const field of ["release_year", "player_count", "stream_width", "stream_height", "attract_priority"]) {
    const value = String(data.get(field) || "").trim();
    if (value) {
      metadata[field] = Number(value);
    }
  }
  metadata.player_slots = playerSlotsFromForm(data, metadata.player_count);
  return metadata;
}

function bindStreamProfileEditor(form, game) {
  const preset = form.querySelector("#stream-profile-preset");
  const width = form.elements.stream_width;
  const height = form.elements.stream_height;
  const native = game.availability?.[0]?.profile || {};
  const currentWidth = Number(width.value);
  const currentHeight = Number(height.value);
  const dimensionsFor = (targetWidth) => {
    const sourceWidth = Number(native.width) || targetWidth;
    const sourceHeight = Number(native.height) || Math.round(targetWidth * 0.75);
    const scaledWidth = Math.min(targetWidth, sourceWidth);
    return [scaledWidth, Math.max(64, Math.round((scaledWidth * sourceHeight / sourceWidth) / 2) * 2)];
  };
  const quality = dimensionsFor(320);
  const balanced = dimensionsFor(288);
  const performance = dimensionsFor(256);
  if (!currentWidth && !currentHeight) preset.value = "automatic";
  else if (currentWidth === quality[0] && currentHeight === quality[1]) preset.value = "quality";
  else if (currentWidth === balanced[0] && currentHeight === balanced[1]) preset.value = "balanced";
  else if (currentWidth === performance[0] && currentHeight === performance[1]) preset.value = "performance";
  else preset.value = "custom";
  preset.addEventListener("change", () => {
    if (preset.value === "automatic") {
      width.value = "";
      height.value = "";
    } else if (["quality", "balanced", "performance"].includes(preset.value)) {
      const dimensions = { quality, balanced, performance }[preset.value];
      width.value = dimensions[0];
      height.value = dimensions[1];
    }
    form.dataset.dirty = "true";
  });
  for (const input of [width, height]) {
    input.addEventListener("input", () => { preset.value = "custom"; });
  }
}

function playerSlotsFromForm(data, playerCount) {
  const count = Math.max(1, Math.min(16, Number(playerCount) || 16));
  const slots = [];
  for (let playerNumber = 1; playerNumber <= count; playerNumber += 1) {
    const slot = { player_number: playerNumber };
    for (const field of ["label", "position", "character", "artwork_path"]) {
      const value = String(data.get(`slot_${playerNumber}_${field}`) || "").trim();
      if (value) {
        slot[field] = value;
      }
    }
    if (slot.label || slot.position || slot.character || slot.artwork_path) {
      slots.push(slot);
    }
  }
  return slots;
}

function renderProduction(session) {
  state.selectedSession = session;
  const fullSession = state.sessions.find((candidate) => candidate.id === session.id);
  const mediaPort = fullSession?.connection_grant?.media_udp_port || "unknown";
  const inputPort = fullSession?.connection_grant?.input_udp_port || "unknown";
  const container = document.querySelector("#production");
  container.innerHTML = `
    <div class="item">
      <h3>${escapeHtml(session.display_name || session.game_id)}</h3>
      <p>
        Session <code>${escapeHtml(session.id)}</code> is running on
        <code>${escapeHtml(session.runtime_host_id || "")}</code>.
      </p>
      <p class="muted">
        Create a production spectator grant to reserve a separate media port for OBS
        or another receiver. This does not reserve a player slot.
      </p>
      <span class="pill">player media ${escapeHtml(String(mediaPort))}</span>
      <span class="pill">input ${escapeHtml(String(inputPort))}</span>
      <label class="field producer-destination-field"><span>Production receiver IP</span><input id="producer-destination" type="text" placeholder="OBS / producer IP" value="${escapeHtml(state.producerDestination)}" /></label>
      <button id="create-spectator-grant" type="button">Create production spectator feed</button>
      <button id="copy-session-summary" type="button">Copy session summary</button>
      <button id="stop-session" class="danger" type="button">Stop session</button>
      <div id="spectator-grant-result"></div>
      <div id="session-action-result"></div>
      <div class="producer-notes">
        <label>
          <span>Producer notes</span>
          <textarea id="producer-notes" rows="6" placeholder="Match notes, winner, stream callouts, technical observations...">${escapeHtml(producerNotesForSession(session.id))}</textarea>
        </label>
        <div class="form-actions">
          <button id="save-producer-notes" type="button">Save notes</button>
          <button id="clear-producer-notes" type="button">Clear notes</button>
        </div>
        <div id="producer-notes-result"></div>
      </div>
    </div>
  `;
  document
    .querySelector("#create-spectator-grant")
    .addEventListener("click", () => createProductionSpectatorGrant(session));
  document
    .querySelector("#copy-session-summary")
    .addEventListener("click", () => copySessionSummary(session));
  document
    .querySelector("#stop-session")
    .addEventListener("click", () => stopSession(session));
  document
    .querySelector("#save-producer-notes")
    .addEventListener("click", () => saveProducerNotes(session.id));
  document
    .querySelector("#clear-producer-notes")
    .addEventListener("click", () => clearProducerNotes(session.id));
  loadSessionNotes(session.id);
}

async function copySessionSummary(session) {
  const result = document.querySelector("#session-action-result");
  const fullSession = state.sessions.find((candidate) => candidate.id === session.id);
  const notes = document.querySelector("#producer-notes")?.value || producerNotesForSession(session.id);
  const grants = state.productionGrants.filter((grant) => grant.session_id === session.id);
  const summary = {
    exported_at: new Date().toISOString(),
    session_id: session.id,
    game_id: session.game_id,
    display_name: session.display_name || session.game_id,
    runtime_host_id: session.runtime_host_id,
    state: session.state,
    player_slots: session.player_slots || [],
    player_media_udp_port: fullSession?.connection_grant?.media_udp_port || null,
    input_udp_port: fullSession?.connection_grant?.input_udp_port || null,
    active_spectator_count: session.active_spectator_count || 0,
    production_grants: grants.map((grant) => ({
      id: grant.id,
      media_udp_port: grant.media_udp_port,
      destination_address: grant.destination_address,
      expires_unix_ms: grant.expires_unix_ms,
      receiver_url: `udp://0.0.0.0:${grant.media_udp_port}?fifo_size=1000000&overrun_nonfatal=1`,
    })),
    notes,
  };
  await navigator.clipboard.writeText(JSON.stringify(summary, null, 2));
  result.insertAdjacentHTML("afterbegin", `
    <p class="pill good">Session summary copied</p>
  `);
}

function producerNotesForSession(sessionId) {
  return localStorage.getItem(producerNotesKey(sessionId)) || "";
}

function producerNotesKey(sessionId) {
  return `fourplay.producerNotes.${sessionId}`;
}

function saveProducerNotes(sessionId) {
  const notes = document.querySelector("#producer-notes").value.trim();
  localStorage.setItem(producerNotesKey(sessionId), notes);
  saveSessionNotes(sessionId, notes);
}

function clearProducerNotes(sessionId) {
  localStorage.removeItem(producerNotesKey(sessionId));
  document.querySelector("#producer-notes").value = "";
  saveSessionNotes(sessionId, "");
}

async function loadSessionNotes(sessionId) {
  const result = document.querySelector("#producer-notes-result");
  try {
    const response = await fetchJson(`/api/v1/sessions/${sessionId}/notes`);
    const textarea = document.querySelector("#producer-notes");
    if (textarea && typeof response.notes === "string") {
      textarea.value = response.notes;
      localStorage.setItem(producerNotesKey(sessionId), response.notes);
    }
    result.innerHTML = `<p class="pill good">Server notes loaded</p>`;
  } catch (error) {
    result.innerHTML = `<p class="pill warn">Using browser-local notes; ${escapeHtml(String(error))}</p>`;
  }
}

async function saveSessionNotes(sessionId, notes) {
  const result = document.querySelector("#producer-notes-result");
  result.innerHTML = `<p class="pill warn">Saving notes...</p>`;
  try {
    await putJson(`/api/v1/sessions/${sessionId}/notes`, { notes });
    result.innerHTML = `<p class="pill good">Notes saved to server</p>`;
  } catch (error) {
    localStorage.setItem(producerNotesKey(sessionId), notes);
    result.innerHTML = `<p class="pill warn">Saved locally only; ${escapeHtml(String(error))}</p>`;
  }
}

async function createProductionSpectatorGrant(session) {
  const destination = document.querySelector("#producer-destination")?.value.trim() || "";
  state.producerDestination = destination;
  localStorage.setItem("fourplay.producerDestination", destination);
  const result = document.querySelector("#spectator-grant-result");
  if (!destination) {
    result.innerHTML = `<p class="pill bad">Producer IP is required.</p>`;
    return;
  }
  try {
    const grant = await postJson(`/api/v1/sessions/${session.id}/spectators`, {
      seat_id: "admin-producer",
      destination_address: destination,
    });
    rememberProductionGrant(grant);
    renderProductionGrantResult(result, grant);
    await refresh();
  } catch (error) {
    result.innerHTML = `<p class="pill bad">${escapeHtml(String(error))}</p>`;
  }
}

function rememberProductionGrant(grant) {
  state.productionGrants = [
    grant,
    ...state.productionGrants.filter((candidate) => candidate.id !== grant.id),
  ].slice(0, 10);
}

function renderProductionGrantResult(result, grant) {
  const udpUrl = `udp://0.0.0.0:${grant.media_udp_port}?fifo_size=1000000&overrun_nonfatal=1`;
  const ffplay = `ffplay -f mpegts -fflags nobuffer -flags low_delay -framedrop -probesize 32768 -analyzeduration 0 "${udpUrl}"`;
  const captureUrl = productionCaptureUrl(grant);
  result.innerHTML = `
    <div class="item">
      <h3>Production spectator grant created</h3>
      <span class="pill good">grant ${escapeHtml(grant.id)}</span>
      <span class="pill">runtime ${escapeHtml(grant.runtime_host_id)}</span>
      <span class="pill">media ${escapeHtml(String(grant.media_udp_port))}</span>
      <p>Receiver URL:</p>
      <pre class="command">${escapeHtml(udpUrl)}</pre>
      <p>OBS Media Source:</p>
      <ol class="muted">
        <li>Add a <strong>Media Source</strong>.</li>
        <li>Uncheck <strong>Local File</strong>.</li>
        <li>Paste the receiver URL into <strong>Input</strong>.</li>
        <li>Enable <strong>Restart playback when source becomes active</strong>.</li>
      </ol>
      <p>ffplay command:</p>
      <pre class="command">${escapeHtml(ffplay)}</pre>
      <p>
        <a class="button-link" href="${escapeHtml(captureUrl)}" target="_blank" rel="noreferrer">
          Open clean production capture helper
        </a>
      </p>
      <button id="release-spectator-grant" type="button">Release production spectator feed</button>
    </div>
  `;
  result
    .querySelector("#release-spectator-grant")
    .addEventListener("click", () => releaseProductionSpectatorGrant(grant));
}

function productionCaptureUrl(grant) {
  const selected = state.selectedSession;
  const params = new URLSearchParams({
    session: grant.session_id,
    grant: grant.id,
    port: String(grant.media_udp_port),
    game: selected?.display_name || selected?.game_id || "Production Feed",
  });
  return `/admin/capture?${params.toString()}`;
}

async function releaseProductionSpectatorGrant(grant) {
  const result = document.querySelector("#spectator-grant-result");
  try {
    await deleteJson(`/api/v1/sessions/${grant.session_id}/spectators/${grant.id}`, {
      seat_id: grant.seat_id || "admin-producer",
    });
    state.productionGrants = state.productionGrants.filter(
      (candidate) => candidate.id !== grant.id,
    );
    result.innerHTML = `
      <div class="item">
        <h3>Production spectator feed released</h3>
        <span class="pill good">grant ${escapeHtml(grant.id)}</span>
        <span class="pill">media ${escapeHtml(String(grant.media_udp_port))}</span>
        <p class="muted">The OBS/producer media port has been returned to the runtime host pool.</p>
      </div>
    `;
    await refresh();
  } catch (error) {
    result.innerHTML = `<p class="pill bad">${escapeHtml(String(error))}</p>`;
  }
}

async function stopSession(session) {
  const result =
    document.querySelector("#session-action-result") || document.querySelector("#diagnostics");
  const label = session.display_name || session.game_id || session.id;
  const confirmed = window.confirm(
    `Stop ${label}?\n\nThis will end gameplay for every connected player and spectator in this session.`,
  );
  if (!confirmed) {
    return;
  }
  result.insertAdjacentHTML("afterbegin", `<p class="pill warn">Stopping ${escapeHtml(label)}...</p>`);
  try {
    const updated = await postJson(`/api/v1/sessions/${session.id}/stop`);
    result.insertAdjacentHTML("afterbegin", `
      <div class="item">
        <h3>Session stop requested</h3>
        <span class="pill warn">${escapeHtml(updated.state || "stopping")}</span>
        <span class="pill">${escapeHtml(updated.id || session.id)}</span>
        <p class="muted">The runtime host will shut down the emulator and release session resources.</p>
      </div>
    `);
    await refresh();
  } catch (error) {
    result.insertAdjacentHTML("afterbegin", `<p class="pill bad">${escapeHtml(String(error))}</p>`);
  }
}

async function postJson(path, body) {
  return sendJson("POST", path, body);
}

async function putJson(path, body) {
  return sendJson("PUT", path, body);
}

async function putRaw(path, body) {
  const response = await fetch(path, {
    method: "PUT",
    headers: authHeaders(),
    body,
  });
  if (!response.ok) {
    const text = await response.text();
    throw new Error(`${response.status} ${response.statusText}: ${text}`);
  }
}

async function deleteJson(path, body) {
  return sendJson("DELETE", path, body);
}

async function sendJson(method, path, body) {
  const response = await fetch(path, {
    method,
    headers: {
      ...authHeaders(),
      "Content-Type": "application/json",
    },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (!response.ok) {
    const text = await response.text();
    throw new Error(`${response.status} ${response.statusText}: ${text}`);
  }
  return response.json();
}

function renderSnapshot(snapshot) {
  document.querySelector("#snapshot").textContent = JSON.stringify(snapshot, null, 2);
}

function replaceChildren(container, children) {
  container.classList.remove("muted");
  container.replaceChildren(...children);
  if (children.length === 0) {
    const empty = document.querySelector("#empty-template").content.cloneNode(true);
    container.classList.add("muted");
    container.replaceChildren(empty);
  }
}

function item() {
  const element = document.createElement("div");
  element.className = "item";
  return element;
}

function setText(selector, value) {
  document.querySelector(selector).textContent = value;
}

function escapeHtml(value) {
  return String(value)
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#039;");
}

refresh();
