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
  const CLOCK = /^([01]\d|2[0-3]):[0-5]\d$/;
  const DATE = /^(\d{4})-(\d{2})-(\d{2})$/;
  const DAYS = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
  const DAY_LABELS = { mon: "Mon", tue: "Tue", wed: "Wed", thu: "Thu", fri: "Fri", sat: "Sat", sun: "Sun" };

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

  // Seats and time windows each hold games: [{ id, priority }], priority as typed.
  function gamesFromSettings(value) {
    return Object.entries(value && typeof value === "object" && !Array.isArray(value) ? value : {})
      .sort(([idA, a], [idB, b]) => a - b || idA.localeCompare(idB))
      .map(([id, priority]) => ({ id, priority: String(priority) }));
  }

  // Seats are edited as [{ name, games }].
  function seatsFromSettings(value) {
    if (!value || typeof value !== "object" || Array.isArray(value)) return [];
    return Object.entries(value).map(([name, games]) => ({ name, games: gamesFromSettings(games) }));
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

  // A new game goes after the group's others: one more than its highest priority.
  function addGroupGame(groups, groupIndex, gameId) {
    return groups.map((group, index) => {
      if (index !== groupIndex || !gameId || group.games.some((entry) => entry.id === gameId)) return group;
      const highest = Math.max(0, ...group.games.map((entry) => Number(entry.priority) || 0));
      return { ...group, games: [...group.games, { id: gameId, priority: String(Math.min(PRIORITY.max, highest + 1)) }] };
    });
  }

  // `where` names the group in messages, such as "at lobby" or "in window 2".
  function groupPriorities(games, where, name) {
    return Object.fromEntries(games.map((entry) => {
      const priority = seconds(entry.priority, `Priority for ${name(entry.id)} ${where}`, PRIORITY, false);
      if (priority === null) throw Error(`Give ${name(entry.id)} a priority ${where}, or remove it.`);
      return [entry.id, priority];
    }));
  }

  function seatPayload(seats, name = (id) => id) {
    if (!seats.length) return null;
    return Object.fromEntries(seats.map((seat) => {
      if (!seat.games.length) throw Error(`Give seat ${seat.name} at least one game, or remove it.`);
      return [seat.name, groupPriorities(seat.games, `at ${seat.name}`, name)];
    }));
  }

  // A real calendar date as YYYY-MM-DD, as the server takes it.
  function calendarDate(text) {
    const match = DATE.exec(text);
    if (!match) return false;
    const [year, month, day] = match.slice(1).map(Number);
    const date = new Date(Date.UTC(2000, month - 1, day));
    date.setUTCFullYear(year);
    return year >= 1 && date.getUTCMonth() === month - 1 && date.getUTCDate() === day;
  }

  // A day of the year as MM-DD; 02-29 counts, as it comes in leap years.
  const monthDay = (text) => /^\d{2}-\d{2}$/.test(text) && calendarDate(`2000-${text}`);

  // Time windows are edited as [{ start, end, days, from, until, yearly, games }],
  // times as "HH:MM" and dates as "YYYY-MM-DD", or "MM-DD" when yearly, or "".
  function windowsFromSettings(value) {
    if (!Array.isArray(value)) return [];
    return value.filter((window) => window && typeof window === "object").map((window) => ({
      start: typeof window.start === "string" ? window.start : "",
      end: typeof window.end === "string" ? window.end : "",
      days: DAYS.filter((day) => Array.isArray(window.days) && window.days.includes(day)),
      from: typeof window.from === "string" ? window.from : "",
      until: typeof window.until === "string" ? window.until : "",
      yearly: window.yearly === true,
      games: gamesFromSettings(window.priorities),
    }));
  }

  function addWindow(windows) {
    return [...windows, { start: "", end: "", days: [], from: "", until: "", yearly: false, games: [] }];
  }

  function windowPayload(windows, name = (id) => id) {
    if (!windows.length) return null;
    return windows.map((window, index) => {
      const number = index + 1;
      const [start, end] = [window.start, window.end].map((time) => String(time ?? "").trim().slice(0, 5));
      if (!CLOCK.test(start) || !CLOCK.test(end)) throw Error(`Give window ${number} a start and an end time.`);
      if (start === end) throw Error(`Window ${number} can't start and end at the same time.`);
      const [from, until] = [window.from, window.until].map((date) => String(date ?? "").trim());
      if (window.yearly) {
        if (!from || !until) throw Error(`Give yearly window ${number} a first and a last date.`);
        if (!monthDay(from) || !monthDay(until)) {
          throw Error(`Yearly window ${number} dates must be real days, as MM-DD.`);
        }
      } else {
        if ([from, until].some((date) => date && !calendarDate(date))) {
          throw Error(`Window ${number} dates must be real dates, as YYYY-MM-DD.`);
        }
        if (from && until && from > until) throw Error(`Window ${number}'s last date is before its first.`);
      }
      if (!window.games.length) throw Error(`Give window ${number} at least one game, or remove it.`);
      return {
        start, end,
        days: DAYS.filter((day) => window.days.includes(day)),
        // Dates left blank are left out: that side stays open.
        ...(from && { from }),
        ...(until && { until }),
        ...(window.yearly && { yearly: true }),
        priorities: groupPriorities(window.games, `in window ${number}`, name),
      };
    });
  }

  function payload({ idle, slide, transition = "", transitionMs = "", easing = "", order = "", chooseGames, gameIds, seats = [], windows = [], name }) {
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
      time_priorities: windowPayload(windows, name),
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
    const windowList = form.querySelector("#attract-window-list");
    const addWindowButton = form.querySelector("#attract-add-window");
    let chosen = [];
    let seats = [];
    let windows = [];
    // Seats and windows share one editor; `kind` says which list a control edits.
    const groups = { seat: () => seats, window: () => windows };
    const setGroups = (kind, value) => { if (kind === "seat") seats = value; else windows = value; };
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
      renderGroups();
    }
    function groupButton(action, text, label, kind, group, index = 0) {
      const button = actionButton(action, text, label, index);
      button.dataset.kind = kind;
      button.dataset.group = String(group);
      return button;
    }
    function groupInput(kind, group, attributes, label) {
      const input = document.createElement("input");
      Object.assign(input, attributes);
      input.dataset.kind = kind;
      input.dataset.group = String(group);
      input.setAttribute("aria-label", label);
      return input;
    }
    // A group's games with their priorities, and a list to add another.
    function groupGames(entry, kind, group, where) {
      const list = document.createElement("ol");
      list.className = "attract-games";
      list.append(...entry.games.map((game, index) => {
        const item = document.createElement("li");
        const label = document.createElement("label");
        const text = document.createElement("span");
        text.textContent = name(game.id);
        const input = groupInput(kind, group, { type: "number", min: "1", max: "999", step: "1", value: game.priority },
          `Priority for ${name(game.id)} ${where}`);
        input.dataset.game = String(index);
        label.append(text, input);
        item.append(label, groupButton("remove-group-game", "Remove", `Remove ${name(game.id)} ${where}`, kind, group, index));
        return item;
      }));
      const adder = document.createElement("div");
      adder.className = "attract-add";
      const pick = document.createElement("select");
      pick.dataset.groupChoice = String(group);
      pick.dataset.kind = kind;
      pick.setAttribute("aria-label", `Game to add ${where}`);
      const available = games().filter((game) => !entry.games.some((chosenGame) => chosenGame.id === game.id));
      pick.append(...available.map((game) => new Option(game.display_name || game.id, game.id)));
      const addGame = groupButton("add-group-game", "Add game", `Add a game ${where}`, kind, group);
      addGame.className = "secondary";
      addGame.disabled = !available.length;
      adder.append(pick, addGame);
      return [list, adder];
    }
    function renderGroups() {
      seatList.replaceChildren(...seats.map((seat, group) => {
        const section = document.createElement("section");
        section.className = "attract-seat";
        const heading = document.createElement("h4");
        const title = document.createElement("span");
        title.textContent = `?seat=${seat.name}`;
        heading.append(title, groupButton("remove-group", "Remove seat", `Remove seat ${seat.name}`, "seat", group));
        section.append(heading, ...groupGames(seat, "seat", group, `at ${seat.name}`));
        return section;
      }));
      windowList.replaceChildren(...windows.map((window, group) => {
        const number = group + 1;
        const section = document.createElement("section");
        section.className = "attract-seat attract-window";
        const heading = document.createElement("h4");
        const title = document.createElement("span");
        title.textContent = `Window ${number}`;
        heading.append(title,
          groupButton("move-group-up", "↑", `Move window ${number} earlier`, "window", group),
          groupButton("move-group-down", "↓", `Move window ${number} later`, "window", group),
          groupButton("remove-group", "Remove window", `Remove window ${number}`, "window", group));
        const times = document.createElement("div");
        times.className = "attract-window-times";
        for (const field of ["start", "end"]) {
          const label = document.createElement("label");
          const text = document.createElement("span");
          text.textContent = field === "start" ? "From" : "Until";
          const input = groupInput("window", group, { type: "time", value: window[field] },
            `Window ${number} ${field === "start" ? "start" : "end"} time`);
          input.dataset.field = field;
          label.append(text, input);
          times.append(label);
        }
        const dates = document.createElement("div");
        dates.className = "attract-window-times";
        for (const field of ["from", "until"]) {
          const label = document.createElement("label");
          const text = document.createElement("span");
          text.textContent = field === "from" ? "First date" : "Last date";
          // Yearly dates have no year, which a date picker can't leave out.
          const input = groupInput("window", group, window.yearly
            ? { type: "text", value: window[field], placeholder: "MM-DD", maxLength: 5, inputMode: "numeric" }
            : { type: "date", value: window[field] },
          `Window ${number} ${field === "from" ? "first" : "last"} date${window.yearly ? ", as MM-DD" : "; blank leaves it open"}`);
          input.dataset.field = field;
          label.append(text, input);
          dates.append(label);
        }
        const yearlyLabel = document.createElement("label");
        const yearly = groupInput("window", group, { type: "checkbox", checked: window.yearly }, `Window ${number} repeats every year`);
        yearly.dataset.field = "yearly";
        const yearlyText = document.createElement("span");
        yearlyText.textContent = "Every year";
        yearlyLabel.append(yearly, yearlyText);
        dates.append(yearlyLabel);
        const days = document.createElement("div");
        days.className = "attract-window-days";
        days.setAttribute("role", "group");
        days.setAttribute("aria-label", `Window ${number} days; none means every day`);
        for (const day of DAYS) {
          const label = document.createElement("label");
          const box = groupInput("window", group, { type: "checkbox", checked: window.days.includes(day) },
            `Window ${number} on ${DAY_LABELS[day]}`);
          box.dataset.field = "day";
          box.dataset.day = day;
          const text = document.createElement("span");
          text.textContent = DAY_LABELS[day];
          label.append(box, text);
          days.append(label);
        }
        section.append(heading, times, dates, days, ...groupGames(window, "window", group, `in window ${number}`));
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
      windows = windowsFromSettings(settings.time_priorities);
      dirty = false;
      render();
    }
    function changed() {
      dirty = true;
      status("");
    }

    form.addEventListener("input", (event) => {
      // Picking from an add list changes nothing until Add is pressed.
      if (event.target !== choice && event.target?.dataset?.groupChoice === undefined) changed();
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
      renderGroups();
    }
    addSeatButton.addEventListener("click", addNamedSeat);
    seatNameInput.addEventListener("keydown", (event) => {
      // Enter adds the seat instead of saving the whole form.
      if (event.key !== "Enter") return;
      event.preventDefault();
      addNamedSeat();
    });
    // Typing changes state in place, so focus stays put; buttons re-render.
    function editGroup(event) {
      const { kind, group, game, field, day } = event.target.dataset || {};
      const entry = groups[kind]?.()[Number(group)];
      if (!entry) return;
      if (game !== undefined) entry.games[Number(game)].priority = event.target.value;
      else if (["start", "end", "from", "until"].includes(field)) entry[field] = event.target.value;
      else if (field === "day") {
        entry.days = event.target.checked ? [...new Set([...entry.days, day])] : entry.days.filter((value) => value !== day);
      } else if (field === "yearly") {
        // Keep the month and day of a full date; a yearly one has no year to go back to.
        entry.yearly = event.target.checked;
        for (const side of ["from", "until"]) {
          entry[side] = entry.yearly ? (calendarDate(entry[side]) ? entry[side].slice(5) : "") : "";
        }
        changed();
        renderGroups();
        windowList.querySelector?.(`input[data-field="yearly"][data-group="${group}"]`)?.focus();
        return;
      } else return;
      changed();
    }
    function clickGroup(event) {
      const button = event.target.closest("button[data-action]");
      if (!button) return;
      const { action, kind } = button.dataset;
      const group = Number(button.dataset.group);
      const index = Number(button.dataset.index);
      let list = groups[kind]?.();
      if (!list) return;
      if (action === "remove-group") list = list.filter((_, position) => position !== group);
      else if (action === "move-group-up") list = move(list, group, -1);
      else if (action === "move-group-down") list = move(list, group, 1);
      else if (action === "remove-group-game") {
        list = list.map((entry, position) => position !== group ? entry
          : { ...entry, games: entry.games.filter((_, gamePosition) => gamePosition !== index) });
      } else if (action === "add-group-game") {
        list = addGroupGame(list, group, button.parentElement?.querySelector("select")?.value);
      } else return;
      setGroups(kind, list);
      changed();
      renderGroups();
    }
    for (const container of [seatList, windowList]) {
      container.addEventListener("input", editGroup);
      container.addEventListener("change", editGroup);
      container.addEventListener("click", clickGroup);
    }
    addWindowButton.addEventListener("click", () => {
      windows = addWindow(windows);
      changed();
      renderGroups();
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
          chooseGames: choose.checked, gameIds: chosen, seats, windows, name,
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

  const api = {
    payload, move, bind, seatsFromSettings, seatName, addSeat, addGroupGame, seatPayload,
    windowsFromSettings, addWindow, windowPayload,
  };
  root.FourPlayAttract = api;
  if (typeof module !== "undefined" && module.exports) module.exports = api;
})(typeof window !== "undefined" ? window : globalThis);
