/* Complete controller states over an unreliable WebRTC channel. */
(() => {
  const buttons = new Map([
    ["KeyJ", 1], ["KeyK", 2], ["KeyL", 4], ["KeyM", 8],
    ["Comma", 16], ["Period", 32], ["Digit1", 64], ["Digit2", 128],
  ]);
  const directions = new Set(["KeyW", "KeyA", "KeyS", "KeyD"]);

  // What the game receives from a standard-mapped gamepad.
  const PAD_BUTTONS = [0, 1, 2, 3, 4, 5, 8, 9];
  function readPad(pad) {
    const down = (index) => Boolean(pad?.buttons?.[index]?.pressed);
    const axis = (value) => value < -0.35 ? -1 : value > 0.35 ? 1 : 0;
    let mask = 0;
    PAD_BUTTONS.forEach((index, bit) => { if (down(index)) mask |= 1 << bit; });
    return {
      buttons: mask,
      axis_x: Number(down(15)) - Number(down(14)) || axis(pad?.axes?.[0] || 0),
      axis_y: Number(down(13)) - Number(down(12)) || axis(pad?.axes?.[1] || 0),
    };
  }

  // Browsers add the mapping and USB IDs to a gamepad's name; players need neither.
  function padName(pad) {
    const id = String(pad?.id || "").replace(/\s*\([^()]*(standard gamepad|vendor:)[^()]*\)/ig, "")
      .replace(/^[0-9a-f]{1,4}-[0-9a-f]{1,4}-/i, "").trim();
    if (/^xinput$/i.test(id)) return "Xbox controller";
    return id.slice(0, 48) || `Controller ${(pad?.index || 0) + 1}`;
  }

  // Which connected gamepad this player uses. The first one pressed is chosen and kept,
  // so another controller in the room cannot take over a game. When the chosen one goes
  // away its input ends at once, and the next one pressed is chosen.
  class PadChoice {
    constructor(environment = globalThis, onChange = () => {}) {
      this.env = environment;
      this.onChange = onChange;
      this.chosen = null;
      this.missing = null;
      this.busy = new Set();
    }

    connected() {
      try { return Array.from(this.env.navigator.getGamepads?.() || []).filter((pad) => pad && pad.connected !== false); }
      catch { return []; } // Gamepad access can be denied; other input still works.
    }

    list() { return this.connected().filter((pad) => pad.mapping === "standard"); }

    static active(pad) {
      return Boolean(pad.buttons?.some((button) => button?.pressed))
        || [0, 1].some((index) => Math.abs(pad.axes?.[index] || 0) > 0.5);
    }

    // Gamepads that went from idle to pressed since the last call.
    fresh() {
      const active = this.list().filter(PadChoice.active);
      const started = active.filter((pad) => !this.busy.has(pad.index));
      this.busy = new Set(active.map((pad) => pad.index));
      return started;
    }

    use(pad) {
      if (this.chosen && this.chosen.index === pad.index && this.chosen.id === pad.id) return;
      this.chosen = { index: pad.index, id: pad.id };
      this.missing = null;
      this.onChange(pad);
    }

    current() {
      const pads = this.list();
      if (this.chosen) {
        const pad = pads.find((item) => item.index === this.chosen.index && item.id === this.chosen.id);
        if (pad) return pad;
        this.missing = this.chosen;
        this.chosen = null;
        this.onChange(null);
      }
      const pad = pads.find(PadChoice.active);
      if (pad) this.use(pad);
      return pad || null;
    }

    // A gamepad went away. Returns whether it was the chosen one.
    drop(pad) {
      const was = [this.chosen, this.missing].some((item) => item && item.index === pad.index && item.id === pad.id);
      this.busy.delete(pad.index);
      if (!was) return false;
      const noticed = !this.chosen;
      this.chosen = this.missing = null;
      if (!noticed) this.onChange(null);
      return true;
    }
  }

  class BrowserInput {
    static bindEscape(surface, leave, release, environment = globalThis) {
      const doc = environment.document;
      const keydown = (event) => {
        if (event.code !== "Escape" || event.repeat || doc.hidden || !doc.hasFocus()
            || !surface.contains(doc.activeElement)) return;
        release();
        // Browsers reserve Escape for leaving fullscreen. A second press in
        // windowed mode leaves the game; do not depend on cancelling native Esc.
        if (doc.fullscreenElement) return;
        event.preventDefault();
        leave();
      };
      const fullscreen = () => { if (!doc.fullscreenElement) release(); };
      doc.addEventListener("keydown", keydown, true);
      doc.addEventListener("fullscreenchange", fullscreen);
      return () => {
        doc.removeEventListener("keydown", keydown, true);
        doc.removeEventListener("fullscreenchange", fullscreen);
      };
    }

    constructor(channel, surface, environment = globalThis, pads = new PadChoice(environment)) {
      this.channel = channel;
      this.surface = surface;
      this.env = environment;
      this.pads = pads;
      this.keys = new Set();
      this.touchKeys = new Map();
      this.touch = null;
      this.sequence = 0;
      this.timer = null;
      this.onKeyDown = (event) => this.key(event, true);
      this.onKeyUp = (event) => this.key(event, false);
      this.onBlur = () => this.release();
      this.onFocusOut = (event) => { if (!this.surface.contains(event.relatedTarget)) this.release(); };
      this.onVisibility = () => { if (this.env.document.hidden) this.release(); };
    }

    focused() {
      const doc = this.env.document;
      const active = doc.activeElement;
      return !doc.hidden && doc.hasFocus() && this.surface.contains(active)
        && !active?.matches?.("input, textarea, select, [contenteditable=true]");
    }

    start() {
      if (this.timer !== null) return;
      const doc = this.env.document;
      doc.addEventListener("keydown", this.onKeyDown, true);
      doc.addEventListener("keyup", this.onKeyUp, true);
      doc.addEventListener("visibilitychange", this.onVisibility);
      this.env.addEventListener("blur", this.onBlur);
      this.env.addEventListener("pagehide", this.onBlur);
      this.env.addEventListener("orientationchange", this.onBlur);
      this.surface.addEventListener("focusout", this.onFocusOut);
      this.timer = this.env.setInterval(() => this.send(), 20);
      this.touch?.start();
      this.send();
    }

    bindTouch(panel, count) {
      this.touch?.stop();
      this.touch = panel ? new TouchControls(this, panel, count) : null;
      if (this.timer !== null) this.touch?.start();
    }

    setTouch(pointerId, codes) {
      if (this.timer === null) return;
      const safe = codes.filter((code) => buttons.has(code) || directions.has(code));
      if (safe.length) this.touchKeys.set(pointerId, safe);
      else this.touchKeys.delete(pointerId);
      this.send();
    }

    key(event, pressed) {
      if (!buttons.has(event.code) && !directions.has(event.code)) return;
      if (pressed && (!this.focused() || event.ctrlKey || event.altKey || event.metaKey)) return;
      if (!pressed && !this.keys.has(event.code)) return;
      event.preventDefault();
      if (pressed) this.keys.add(event.code);
      else this.keys.delete(event.code);
      this.send();
    }

    snapshot() {
      if (!this.focused()) {
        this.keys.clear();
        this.touchKeys.clear();
        this.touch?.reset();
        return { buttons: 0, axis_x: 0, axis_y: 0 };
      }
      const keys = new Set([...this.keys, ...Array.from(this.touchKeys.values()).flat()]);
      let mask = 0;
      for (const code of keys) mask |= buttons.get(code) || 0;
      let x = Number(keys.has("KeyD")) - Number(keys.has("KeyA"));
      let y = Number(keys.has("KeyS")) - Number(keys.has("KeyW"));
      // Read afresh on every send, so a disconnected gamepad cannot leave input held.
      const pad = this.pads.current();
      if (pad) {
        const state = readPad(pad);
        mask |= state.buttons;
        x ||= state.axis_x;
        y ||= state.axis_y;
      }
      return { buttons: mask, axis_x: x, axis_y: y };
    }

    send(neutral = false) {
      if (this.channel.readyState !== "open" || this.channel.bufferedAmount > 4096) return;
      this.sequence = (this.sequence + 1) >>> 0;
      const state = neutral ? { buttons: 0, axis_x: 0, axis_y: 0 } : this.snapshot();
      try { this.channel.send(JSON.stringify({ sequence: this.sequence, ...state })); }
      catch { /* Channel closure is also handled by the runtime input timeout. */ }
    }

    release() {
      this.keys.clear();
      this.touchKeys.clear();
      this.touch?.reset();
      this.send(true);
    }

    stop() {
      this.release();
      if (this.timer !== null) this.env.clearInterval(this.timer);
      this.timer = null;
      this.touch?.stop();
      const doc = this.env.document;
      doc.removeEventListener("keydown", this.onKeyDown, true);
      doc.removeEventListener("keyup", this.onKeyUp, true);
      doc.removeEventListener("visibilitychange", this.onVisibility);
      this.env.removeEventListener("blur", this.onBlur);
      this.env.removeEventListener("pagehide", this.onBlur);
      this.env.removeEventListener("orientationchange", this.onBlur);
      this.surface.removeEventListener("focusout", this.onFocusOut);
    }
  }

  // Capability detection also covers tablets and touch-enabled laptops. No UA
  // sniffing or secure-context-only gamepad API is needed for touch input.
  class TouchControls {
    static supported(env) {
      return Boolean(env.navigator.maxTouchPoints > 0 || env.matchMedia?.("(any-pointer: coarse)").matches);
    }

    // Touch is the main input (a phone or tablet): show the controls at once. A
    // computer that only can take touch (a touch-screen laptop, or a desktop that
    // reports touch points) keeps them hidden until a finger touches the game.
    static primary(env) {
      const query = env.matchMedia?.("(pointer: coarse)");
      return query ? query.matches : env.navigator.maxTouchPoints > 0;
    }

    static buttonCount(value) {
      if (value === null || value === undefined || value === "") return null;
      const count = Number(value);
      return Number.isInteger(count) && count >= 0 && count <= 6 ? count : null;
    }

    static markup(count, floating = false) {
      const button = (label, codes, group, title = label) => `<button type="button" data-touch-keys="${codes}" data-touch-group="${group}" aria-label="${title}" aria-pressed="false">${label}</button>`;
      const cells = [
        ["↖", "KeyW KeyA", "Up left"], ["↑", "KeyW", "Up"], ["↗", "KeyW KeyD", "Up right"],
        ["←", "KeyA", "Left"], ["●", "", "Neutral"], ["→", "KeyD", "Right"],
        ["↙", "KeyS KeyA", "Down left"], ["↓", "KeyS", "Down"], ["↘", "KeyS KeyD", "Down right"],
      ];
      const actions = ["KeyJ", "KeyK", "KeyL", "KeyM", "Comma", "Period"];
      const direction = floating
        ? '<div class="touch-stick-zone" data-touch-stick role="group" aria-label="Floating directional control"><div class="touch-stick-ring"><span class="touch-stick-knob"></span></div></div>'
        : `<div class="touch-dpad" role="group" aria-label="Directional pad">${cells.map(([label, codes, title]) => button(label, codes, "direction", title)).join("")}</div>`;
      return `${direction}
        <div class="touch-right"><div class="touch-system">${button("Coin", "Digit1", "system")}${button("Start", "Digit2", "system")}</div>
        <div class="touch-attacks" role="group" aria-label="Action buttons">${actions.slice(0, count ?? 0).map((code, index) => button(String(index + 1), code, "attack", `Action ${index + 1}`)).join("")}</div>
        ${count === null ? '<small>Action-button count unavailable. Refresh and rejoin.</small>' : ""}</div>`;
    }

    constructor(input, panel, count) {
      this.input = input;
      this.panel = panel;
      this.count = TouchControls.buttonCount(count);
      this.floating = panel.dataset?.touchLayout === "floating";
      this.active = new Map();
      this.running = false;
      this.handlers = {
        pointerdown: (event) => this.down(event),
        pointermove: (event) => this.move(event),
        pointerup: (event) => this.up(event),
        pointercancel: (event) => this.up(event),
        lostpointercapture: (event) => this.up(event),
        contextmenu: (event) => event.preventDefault(),
      };
      this.guard = (event) => {
        if (this.running && event.cancelable !== false) event.preventDefault();
      };
      this.guardEvents = ["dblclick", "selectstart", "dragstart", "contextmenu", "touchmove", "gesturestart", "gesturechange"];
      this.waiting = false;
      this.firstTouch = (event) => {
        if (event.pointerType !== "touch") return;
        this.stopWaiting();
        this.show();
      };
    }

    start() {
      if (this.running || this.waiting || !TouchControls.supported(this.input.env)) return;
      if (TouchControls.primary(this.input.env)) { this.show(); return; }
      this.waiting = true;
      this.input.surface.addEventListener("pointerdown", this.firstTouch);
    }

    stopWaiting() {
      if (!this.waiting) return;
      this.waiting = false;
      this.input.surface.removeEventListener("pointerdown", this.firstTouch);
    }

    show() {
      if (this.running) return;
      this.running = true;
      this.panel.innerHTML = TouchControls.markup(this.count, this.floating);
      this.panel.hidden = false;
      this.input.surface.classList?.add("touch-gameplay-active");
      for (const name of this.guardEvents) {
        this.input.surface.addEventListener(name, this.guard, name === "touchmove" ? { passive: false } : undefined);
      }
      for (const [name, handler] of Object.entries(this.handlers)) this.panel.addEventListener(name, handler);
    }

    target(element) {
      const button = element?.closest?.("[data-touch-keys]");
      return button && this.panel.contains(button) ? button : null;
    }

    down(event) {
      const button = this.target(event.target);
      const stick = this.floating && event.target?.closest?.("[data-touch-stick]");
      if (!this.running || (!button && !stick) || (event.pointerType === "mouse" && event.button !== 0)) return;
      event.preventDefault();
      this.panel.focus({ preventScroll: true });
      try { this.panel.setPointerCapture(event.pointerId); } catch { return; }
      if (stick) {
        const rect = stick.getBoundingClientRect();
        const origin = { x: event.clientX, y: event.clientY };
        const ring = stick.querySelector(".touch-stick-ring");
        ring.style.left = `${origin.x - rect.left}px`; ring.style.top = `${origin.y - rect.top}px`;
        stick.classList.add("is-active");
        this.active.set(event.pointerId, { button: null, group: "direction", stick, ring, origin });
        this.input.setTouch(event.pointerId, []);
      } else {
        this.active.set(event.pointerId, { button, group: button.dataset.touchGroup });
        this.input.setTouch(event.pointerId, button.dataset.touchKeys.split(" "));
      }
      this.paint();
    }

    move(event) {
      const held = this.active.get(event.pointerId);
      if (!held) return;
      event.preventDefault();
      if (held.stick) {
        const dx = event.clientX - held.origin.x, dy = event.clientY - held.origin.y;
        const distance = Math.hypot(dx, dy), deadzone = 14, radius = 36;
        const scale = distance > radius ? radius / distance : 1;
        held.ring.querySelector(".touch-stick-knob").style.transform = `translate(${dx * scale}px, ${dy * scale}px)`;
        const codes = [];
        if (distance >= deadzone) {
          const threshold = .38;
          if (dx / distance < -threshold) codes.push("KeyA");
          if (dx / distance > threshold) codes.push("KeyD");
          if (dy / distance < -threshold) codes.push("KeyW");
          if (dy / distance > threshold) codes.push("KeyS");
        }
        this.input.setTouch(event.pointerId, codes);
        return;
      }
      const hit = this.target(this.input.env.document.elementFromPoint(event.clientX, event.clientY));
      // A thumb can slide through diagonals or action buttons without lifting,
      // but cannot accidentally become Coin/Start or cross to the other hand.
      held.button = hit?.dataset.touchGroup === held.group ? hit : null;
      this.input.setTouch(event.pointerId, held.button?.dataset.touchKeys.split(" ") || []);
      this.paint();
    }

    up(event) {
      const held = this.active.get(event.pointerId);
      if (!held || !this.active.delete(event.pointerId)) return;
      this.input.setTouch(event.pointerId, []);
      if (held.stick) {
        held.stick.classList.remove("is-active");
        held.ring.querySelector(".touch-stick-knob").style.transform = "translate(0, 0)";
      }
      try { this.panel.releasePointerCapture(event.pointerId); } catch { /* Already cancelled. */ }
      this.paint();
    }

    paint() {
      const held = new Set(Array.from(this.active.values(), (value) => value.button));
      this.panel.querySelectorAll("[data-touch-keys]").forEach((button) => button.setAttribute("aria-pressed", String(held.has(button))));
    }

    reset() {
      const pointers = [...this.active.keys()];
      for (const held of this.active.values()) {
        if (held.stick) {
          held.stick.classList.remove("is-active");
          held.ring.querySelector(".touch-stick-knob").style.transform = "translate(0, 0)";
        }
      }
      this.active.clear();
      for (const id of pointers) { try { this.panel.releasePointerCapture(id); } catch { /* No capture. */ } }
      this.paint();
    }

    stop() {
      this.stopWaiting();
      this.reset();
      this.running = false;
      this.panel.hidden = true;
      this.input.surface.classList?.remove("touch-gameplay-active");
      for (const name of this.guardEvents) this.input.surface.removeEventListener(name, this.guard);
      for (const [name, handler] of Object.entries(this.handlers)) this.panel.removeEventListener(name, handler);
    }
  }

  BrowserInput.TouchControls = TouchControls;
  BrowserInput.PadChoice = PadChoice;
  BrowserInput.readPad = readPad;
  BrowserInput.padName = padName;

  if (typeof module !== "undefined" && module.exports) module.exports = BrowserInput;
  else globalThis.FourPlayBrowserInput = BrowserInput;
})();
