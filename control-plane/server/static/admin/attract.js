/* Admin: Client V5 attract-mode overrides. A blank field keeps the server setting. */
(function (root) {
  // Mirrors the server's ranges; the server still validates every save.
  const IDLE = { min: 5, max: 3600 };
  const SLIDE = { min: 3, max: 300 };
  const TRANSITION_MS = { min: 100, max: 3000, unit: "milliseconds" };
  const TRANSITIONS = ["rise", "fade", "cut"];
  const EASINGS = ["ease", "ease-in", "ease-out", "ease-in-out", "linear"];
  const ORDERS = ["library", "alphabetical", "shuffle"];

  function seconds(text, label, { min, max, unit = "seconds" }, allowOff) {
    const value = String(text ?? "").trim();
    if (!value) return null;
    const number = /^\d+$/.test(value) ? Number(value) : NaN;
    if ((allowOff && number === 0) || (number >= min && number <= max)) return number;
    throw Error(allowOff
      ? `${label} must be 0 (off) or ${min} to ${max} ${unit}.`
      : `${label} must be ${min} to ${max} ${unit}.`);
  }

  function payload({ idle, slide, transition = "", transitionMs = "", easing = "", order = "", chooseGames, gameIds }) {
    const game_ids = chooseGames ? [...gameIds] : null;
    if (game_ids && !game_ids.length) throw Error("Choose at least one game, or show every game.");
    return {
      idle_seconds: seconds(idle, "Idle time", IDLE, true),
      slide_seconds: seconds(slide, "Slide time", SLIDE, false),
      // Blank, or anything unknown, keeps the server setting.
      transition: TRANSITIONS.includes(transition) ? transition : null,
      transition_ms: seconds(transitionMs, "Transition length", TRANSITION_MS, false),
      easing: EASINGS.includes(easing) ? easing : null,
      order: ORDERS.includes(order) ? order : null,
      game_ids,
    };
  }

  function move(list, index, offset) {
    const next = [...list];
    const target = index + offset;
    if (index < 0 || index >= next.length || target < 0 || target >= next.length) return next;
    [next[index], next[target]] = [next[target], next[index]];
    return next;
  }

  function bind({ panel, request, games }) {
    if (!panel) return { load: async () => {} };
    const form = panel.querySelector("#attract-form");
    const idle = form.querySelector("#attract-idle");
    const slide = form.querySelector("#attract-slide");
    const transition = form.querySelector("#attract-transition");
    const transitionMs = form.querySelector("#attract-transition-ms");
    const easing = form.querySelector("#attract-easing");
    const order = form.querySelector("#attract-order");
    const choose = form.querySelector("#attract-choose-games");
    const picker = form.querySelector("#attract-game-picker");
    const list = form.querySelector("#attract-games");
    const choice = form.querySelector("#attract-game-choice");
    const add = form.querySelector("#attract-add-game");
    const save = form.querySelector('button[type="submit"]');
    const result = form.querySelector("#attract-result");
    let chosen = [];
    let dirty = false;
    const name = (id) => games().find((game) => game.id === id)?.display_name || id;

    function status(text, tone = "") {
      result.className = text ? `pill ${tone}` : "";
      result.textContent = text;
      result.hidden = !text;
    }
    function actionButton(action, text, label, index) {
      const button = document.createElement("button");
      button.type = "button";
      button.className = "quiet";
      button.dataset.action = action;
      button.dataset.index = String(index);
      button.textContent = text;
      button.setAttribute("aria-label", label);
      return button;
    }
    function render() {
      picker.hidden = !choose.checked;
      list.replaceChildren(...chosen.map((id, index) => {
        const item = document.createElement("li");
        const title = document.createElement("span");
        title.textContent = name(id);
        item.append(
          title,
          actionButton("up", "↑", `Move ${name(id)} earlier`, index),
          actionButton("down", "↓", `Move ${name(id)} later`, index),
          actionButton("remove", "Remove", `Remove ${name(id)}`, index),
        );
        return item;
      }));
      const available = games().filter((game) => !chosen.includes(game.id));
      choice.replaceChildren(...available.map((game) => new Option(game.display_name || game.id, game.id)));
      add.disabled = !available.length;
    }
    function show(settings) {
      idle.value = settings.idle_seconds ?? "";
      slide.value = settings.slide_seconds ?? "";
      transition.value = TRANSITIONS.includes(settings.transition) ? settings.transition : "";
      transitionMs.value = settings.transition_ms ?? "";
      easing.value = EASINGS.includes(settings.easing) ? settings.easing : "";
      order.value = ORDERS.includes(settings.order) ? settings.order : "";
      chosen = Array.isArray(settings.game_ids) ? [...settings.game_ids] : [];
      choose.checked = chosen.length > 0;
      dirty = false;
      render();
    }
    function changed() {
      dirty = true;
      status("");
    }

    form.addEventListener("input", (event) => {
      // Picking from the add list changes nothing until Add is pressed.
      if (event.target !== choice) changed();
    });
    choose.addEventListener("change", render);
    add.addEventListener("click", () => {
      if (!choice.value) return;
      chosen.push(choice.value);
      changed();
      render();
      choice.focus();
    });
    list.addEventListener("click", (event) => {
      const button = event.target.closest("button[data-action]");
      if (!button) return;
      const { action } = button.dataset;
      const index = Number(button.dataset.index);
      const target = action === "up" ? index - 1 : index + 1;
      chosen = action === "remove"
        ? chosen.filter((_, position) => position !== index)
        : move(chosen, index, action === "up" ? -1 : 1);
      changed();
      render();
      const focus = action === "remove"
        ? list.querySelector(`button[data-action="remove"][data-index="${Math.min(index, chosen.length - 1)}"]`) || choice
        : list.querySelector(`button[data-action="${action}"][data-index="${Math.max(0, Math.min(target, chosen.length - 1))}"]`);
      focus?.focus();
    });
    form.addEventListener("submit", async (event) => {
      event.preventDefault();
      let body;
      try {
        body = payload({
          idle: idle.value, slide: slide.value, transition: transition.value, transitionMs: transitionMs.value, easing: easing.value, order: order.value,
          chooseGames: choose.checked, gameIds: chosen,
        });
      } catch (error) {
        status(error.message, "bad");
        return;
      }
      save.disabled = true;
      status("Saving…", "warn");
      try {
        show(await request("PUT", "/api/v1/attract", body));
        status("Saved. Open V5 seats pick this up within a minute.", "good");
      } catch (error) {
        status(String(error.message || error), "bad");
      } finally {
        save.disabled = false;
      }
    });

    return {
      async load() {
        // A refresh keeps unsaved edits; it only updates game names and the add list.
        if (dirty) return render();
        try {
          show(await request("GET", "/api/v1/attract"));
        } catch (error) {
          status(`Attract settings unavailable: ${error.message || error}`, "warn");
        }
      },
    };
  }

  const api = { payload, move, bind };
  root.FourPlayAttract = api;
  if (typeof module !== "undefined" && module.exports) module.exports = api;
})(typeof window !== "undefined" ? window : globalThis);
