/* Admin: Client V5 attract-mode overrides. A blank field keeps the server setting. */
(function (root) {
  // Mirrors the server's ranges; the server still validates every save.
  const IDLE = { min: 5, max: 3600 };
  const SLIDE = { min: 3, max: 300 };
  const TRANSITION_MS = { min: 100, max: 3000, unit: "milliseconds" };
  const TRANSITIONS = ["rise", "fade", "cut"];
  const EASINGS = ["ease", "ease-in", "ease-out", "ease-in-out", "linear"];
  const ORDERS = ["library", "alphabetical", "shuffle"];
  const PRIORITY = { min: 1, max: 999, unit: "" };
  const SEAT_NAME = /^[a-z0-9]([a-z0-9-]{0,30}[a-z0-9])?$/;

  function seconds(text, label, { min, max, unit = "seconds" }, allowOff) {
    const suffix = unit ? ` ${unit}` : "";
    const value = String(text ?? "").trim();
    if (!value) return null;
    const number = /^\d+$/.test(value) ? Number(value) : NaN;
    if ((allowOff && number === 0) || (number >= min && number <= max)) return number;
    throw Error(allowOff
      ? `${label} must be 0 (off) or ${min} to ${max}${suffix}.`
      : `${label} must be ${min} to ${max}${suffix}.`);
  }

  // Seats are edited as [{ name, games: [{ id, priority }] }], priority as typed.
  function seatsFromSettings(value) {
    if (!value || typeof value !== "object" || Array.isArray(value)) return [];
    return Object.entries(value).map(([name, games]) => ({
      name,
      games: Object.entries(games && typeof games === "object" ? games : {})
        .sort(([idA, a], [idB, b]) => a - b || idA.localeCompare(idB))
        .map(([id, priority]) => ({ id, priority: String(priority) })),
    }));
  }

  function seatName(text) {
    const name = String(text ?? "").trim().toLowerCase();
    if (!SEAT_NAME.test(name)) {
      throw Error("Seat names are 1 to 32 lowercase letters, digits or hyphens, not starting or ending with a hyphen.");
    }
    return name;
  }

  function addSeat(seats, text) {
    const name = seatName(text);
    if (seats.some((seat) => seat.name === name)) throw Error(`There is already a seat named ${name}.`);
    return [...seats, { name, games: [] }];
  }

  // A new game goes after the seat's others: one more than its highest priority.
  function addSeatGame(seats, seatIndex, gameId) {
    return seats.map((seat, index) => {
      if (index !== seatIndex || !gameId || seat.games.some((entry) => entry.id === gameId)) return seat;
      const highest = Math.max(0, ...seat.games.map((entry) => Number(entry.priority) || 0));
      return { ...seat, games: [...seat.games, { id: gameId, priority: String(Math.min(PRIORITY.max, highest + 1)) }] };
    });
  }

  function seatPayload(seats, name = (id) => id) {
    if (!seats.length) return null;
    return Object.fromEntries(seats.map((seat) => {
      if (!seat.games.length) throw Error(`Give seat ${seat.name} at least one game, or remove it.`);
      return [seat.name, Object.fromEntries(seat.games.map((entry) => {
        const priority = seconds(entry.priority, `Priority for ${name(entry.id)} at ${seat.name}`, PRIORITY, false);
        if (priority === null) throw Error(`Give ${name(entry.id)} a priority at ${seat.name}, or remove it.`);
        return [entry.id, priority];
      }))];
    }));
  }

  function payload({ idle, slide, transition = "", transitionMs = "", easing = "", order = "", chooseGames, gameIds, seats = [], name }) {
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
      seat_priorities: seatPayload(seats, name),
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
    const seatList = form.querySelector("#attract-seat-list");
    const seatNameInput = form.querySelector("#attract-seat-name");
    const addSeatButton = form.querySelector("#attract-add-seat");
    let chosen = [];
    let seats = [];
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
      renderSeats();
    }
    function renderSeats() {
      seatList.replaceChildren(...seats.map((seat, seatIndex) => {
        const section = document.createElement("section");
        section.className = "attract-seat";
        const heading = document.createElement("h4");
        const title = document.createElement("span");
        title.textContent = `?seat=${seat.name}`;
        heading.append(title, actionButton("remove-seat", "Remove seat", `Remove seat ${seat.name}`, seatIndex));
        const list = document.createElement("ol");
        list.className = "attract-games";
        list.append(...seat.games.map((entry, gameIndex) => {
          const item = document.createElement("li");
          const label = document.createElement("label");
          const text = document.createElement("span");
          text.textContent = name(entry.id);
          const input = document.createElement("input");
          Object.assign(input, { type: "number", min: "1", max: "999", step: "1", value: entry.priority });
          input.dataset.seat = String(seatIndex);
          input.dataset.game = String(gameIndex);
          input.setAttribute("aria-label", `Priority for ${name(entry.id)} at ${seat.name}`);
          label.append(text, input);
          const remove = actionButton("remove-seat-game", "Remove", `Remove ${name(entry.id)} from ${seat.name}`, gameIndex);
          remove.dataset.seat = String(seatIndex);
          item.append(label, remove);
          return item;
        }));
        const adder = document.createElement("div");
        adder.className = "attract-add";
        const pick = document.createElement("select");
        pick.dataset.seatChoice = String(seatIndex);
        pick.setAttribute("aria-label", `Game to add to seat ${seat.name}`);
        const available = games().filter((game) => !seat.games.some((entry) => entry.id === game.id));
        pick.append(...available.map((game) => new Option(game.display_name || game.id, game.id)));
        const addGame = actionButton("add-seat-game", "Add game", `Add a game to seat ${seat.name}`, seatIndex);
        addGame.className = "secondary";
        addGame.disabled = !available.length;
        adder.append(pick, addGame);
        section.append(heading, list, adder);
        return section;
      }));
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
      seats = seatsFromSettings(settings.seat_priorities);
      dirty = false;
      render();
    }
    function changed() {
      dirty = true;
      status("");
    }

    form.addEventListener("input", (event) => {
      // Picking from an add list changes nothing until Add is pressed.
      if (event.target !== choice && event.target?.dataset?.seatChoice === undefined) changed();
    });
    function addNamedSeat() {
      try {
        seats = addSeat(seats, seatNameInput.value);
      } catch (error) {
        status(error.message, "bad");
        return;
      }
      seatNameInput.value = "";
      changed();
      renderSeats();
    }
    addSeatButton.addEventListener("click", addNamedSeat);
    seatNameInput.addEventListener("keydown", (event) => {
      // Enter adds the seat instead of saving the whole form.
      if (event.key !== "Enter") return;
      event.preventDefault();
      addNamedSeat();
    });
    seatList.addEventListener("input", (event) => {
      const { seat, game } = event.target.dataset || {};
      if (seat === undefined || game === undefined) return;
      seats[Number(seat)].games[Number(game)].priority = event.target.value;
    });
    seatList.addEventListener("click", (event) => {
      const button = event.target.closest("button[data-action]");
      if (!button) return;
      const index = Number(button.dataset.index);
      const { action } = button.dataset;
      if (action === "remove-seat") seats = seats.filter((_, position) => position !== index);
      else if (action === "remove-seat-game") {
        const seatIndex = Number(button.dataset.seat);
        seats = seats.map((seat, position) => position !== seatIndex ? seat
          : { ...seat, games: seat.games.filter((_, gamePosition) => gamePosition !== index) });
      } else if (action === "add-seat-game") {
        const pick = seatList.querySelector(`select[data-seat-choice="${index}"]`);
        seats = addSeatGame(seats, index, pick?.value);
      } else return;
      changed();
      renderSeats();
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
          chooseGames: choose.checked, gameIds: chosen, seats, name,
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

  const api = { payload, move, bind, seatsFromSettings, seatName, addSeat, addSeatGame, seatPayload };
  root.FourPlayAttract = api;
  if (typeof module !== "undefined" && module.exports) module.exports = api;
})(typeof window !== "undefined" ? window : globalThis);
