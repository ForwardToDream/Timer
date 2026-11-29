(() => {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;

  const phaseDotEl = document.getElementById("phaseDot");
  const phaseLabelEl = document.getElementById("phaseLabel");
  const cyclesLabelEl = document.getElementById("cyclesLabel");
  const heroCountdownEl = document.getElementById("heroCountdown");
  const heroProgressEl = document.getElementById("heroProgress");

  const pauseBtn = document.getElementById("pauseBtn");
  const pauseIconEl = document.getElementById("pauseIcon");
  const breakNowBtn = document.getElementById("breakNowBtn");
  const resetBtn = document.getElementById("resetBtn");

  const workMinutesInput = document.getElementById("workMinutesInput");
  const breakMinutesInput = document.getElementById("breakMinutesInput");
  const snoozeMinutesInput = document.getElementById("snoozeMinutesInput");
  const workChipsEl = document.getElementById("workChips");
  const breakChipsEl = document.getElementById("breakChips");

  const strictModeSwitch = document.getElementById("strictModeSwitch");
  const strictKbdHint = document.getElementById("strictKbdHint");
  const preNotifySwitch = document.getElementById("preNotifySwitch");
  const preNotifySegments = document.getElementById("preNotifySegments");
  const customMsgInput = document.getElementById("customMsgInput");

  const themeSegments = document.getElementById("themeSegments");
  const autostartSwitch = document.getElementById("autostartSwitch");
  const saveToastEl = document.getElementById("saveToast");
  const previewBtn = document.getElementById("previewBtn");

  const PAUSE_SVG =
    '<rect x="6" y="4" width="4" height="16" rx="1" /><rect x="14" y="4" width="4" height="16" rx="1" />';
  const PLAY_SVG = '<polygon points="6 4 20 12 6 20 6 4" />';

  let currentConfig = null;
  let saveTimer = null;
  let toastTimer = null;

  function pad(n) {
    return String(n).padStart(2, "0");
  }

  function formatMMSS(secs) {
    const s = Math.max(0, Math.floor(secs));
    return `${pad(Math.floor(s / 60))}:${pad(s % 60)}`;
  }

  function clamp(val, min, max, fallback) {
    const n = parseInt(val, 10);
    if (Number.isNaN(n)) return fallback;
    return Math.min(max, Math.max(min, n));
  }

  function applyTheme(theme) {
    document.documentElement.setAttribute("data-theme", theme || "auto");
  }

  function showSavedToast() {
    saveToastEl.classList.add("visible");
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      saveToastEl.classList.remove("visible");
    }, 1200);
  }

  function renderSnapshot(snap) {
    applyTheme(snap.theme);
    heroCountdownEl.textContent = formatMMSS(snap.remaining_secs);
    cyclesLabelEl.textContent = `${snap.cycles_completed}`;

    const pct =
      snap.total_secs > 0
        ? Math.min(100, Math.max(0, (snap.remaining_secs / snap.total_secs) * 100))
        : 0;
    heroProgressEl.style.width = `${pct}%`;

    phaseDotEl.classList.remove("breaking", "paused");
    heroProgressEl.classList.remove("breaking", "paused");

    if (snap.paused) {
      phaseLabelEl.textContent = "暂停";
      phaseDotEl.classList.add("paused");
      heroProgressEl.classList.add("paused");
      pauseIconEl.innerHTML = PLAY_SVG;
      pauseBtn.title = "继续";
      pauseBtn.setAttribute("aria-label", "继续");
    } else if (snap.phase === "breaking") {
      phaseLabelEl.textContent = "休息";
      phaseDotEl.classList.add("breaking");
      heroProgressEl.classList.add("breaking");
      pauseIconEl.innerHTML = PAUSE_SVG;
      pauseBtn.title = "暂停";
      pauseBtn.setAttribute("aria-label", "暂停");
    } else {
      phaseLabelEl.textContent = "工作";
      pauseIconEl.innerHTML = PAUSE_SVG;
      pauseBtn.title = "暂停";
      pauseBtn.setAttribute("aria-label", "暂停");
    }

    const strictLocked = snap.phase === "breaking" && snap.strict_mode && !snap.paused;
    pauseBtn.disabled = strictLocked;
    resetBtn.disabled = strictLocked;
  }

  function syncChipGroup(container, value) {
    container.querySelectorAll(".chip").forEach((btn) => {
      btn.classList.toggle("active", Number(btn.dataset.value) === value);
    });
  }

  function syncSegments(container, attr, value) {
    container.querySelectorAll(".seg-btn").forEach((btn) => {
      btn.classList.toggle("active", btn.dataset[attr] === String(value));
    });
  }

  function renderConfig(cfg) {
    currentConfig = { ...cfg };
    applyTheme(cfg.theme);

    workMinutesInput.value = cfg.work_minutes;
    breakMinutesInput.value = cfg.break_minutes;
    snoozeMinutesInput.value = cfg.snooze_minutes;

    syncChipGroup(workChipsEl, cfg.work_minutes);
    syncChipGroup(breakChipsEl, cfg.break_minutes);

    strictModeSwitch.checked = Boolean(cfg.strict_mode);
    preNotifySwitch.checked = Boolean(cfg.pre_break_notify_enabled);
    preNotifySegments.classList.toggle("hidden", !cfg.pre_break_notify_enabled);
    syncSegments(preNotifySegments, "secs", cfg.pre_break_notify_secs);

    if (document.activeElement !== customMsgInput) {
      customMsgInput.value = cfg.custom_message || "";
    }

    syncSegments(themeSegments, "theme", cfg.theme);
    autostartSwitch.checked = Boolean(cfg.autostart);
  }

  async function persistConfig() {
    if (!currentConfig) return;
    try {
      const saved = await invoke("update_config", { config: currentConfig });
      renderConfig(saved);
      showSavedToast();
    } catch (err) {
      console.error("update_config failed:", err);
    }
  }

  function scheduleSave(immediate = false) {
    if (saveTimer) clearTimeout(saveTimer);
    if (immediate) {
      persistConfig();
    } else {
      saveTimer = setTimeout(persistConfig, 260);
    }
  }

  pauseBtn.addEventListener("click", async () => {
    try {
      const snap = await invoke("toggle_pause");
      renderSnapshot(snap);
    } catch (err) {
      console.error("toggle_pause failed:", err);
    }
  });

  breakNowBtn.addEventListener("click", async () => {
    try {
      const snap = await invoke("start_break_now");
      renderSnapshot(snap);
    } catch (err) {
      console.error("start_break_now failed:", err);
    }
  });

  resetBtn.addEventListener("click", async () => {
    try {
      const snap = await invoke("reset_cycle");
      renderSnapshot(snap);
    } catch (err) {
      console.error("reset_cycle failed:", err);
    }
  });

  const BOUNDS = {
    work_minutes: [1, 180],
    break_minutes: [1, 60],
    snooze_minutes: [1, 30],
  };

  document.querySelectorAll(".stepper-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      if (!currentConfig) return;
      const key = btn.dataset.step;
      const delta = Number(btn.dataset.delta);
      const [min, max] = BOUNDS[key];
      currentConfig[key] = clamp(currentConfig[key] + delta, min, max, currentConfig[key]);
      renderConfig(currentConfig);
      scheduleSave(true);
    });
  });

  function bindNumberInput(inputEl, key) {
    inputEl.addEventListener("input", () => {
      if (!currentConfig) return;
      const [min, max] = BOUNDS[key];
      const raw = inputEl.value.trim();
      if (!raw) return;
      currentConfig[key] = clamp(raw, min, max, currentConfig[key]);
      if (key === "work_minutes") syncChipGroup(workChipsEl, currentConfig[key]);
      if (key === "break_minutes") syncChipGroup(breakChipsEl, currentConfig[key]);
      scheduleSave(false);
    });
    inputEl.addEventListener("blur", () => {
      if (!currentConfig) return;
      const [min, max] = BOUNDS[key];
      currentConfig[key] = clamp(inputEl.value, min, max, currentConfig[key]);
      renderConfig(currentConfig);
      scheduleSave(true);
    });
  }

  bindNumberInput(workMinutesInput, "work_minutes");
  bindNumberInput(breakMinutesInput, "break_minutes");
  bindNumberInput(snoozeMinutesInput, "snooze_minutes");

  workChipsEl.querySelectorAll(".chip").forEach((btn) => {
    btn.addEventListener("click", () => {
      if (!currentConfig) return;
      currentConfig.work_minutes = Number(btn.dataset.value);
      renderConfig(currentConfig);
      scheduleSave(true);
    });
  });

  breakChipsEl.querySelectorAll(".chip").forEach((btn) => {
    btn.addEventListener("click", () => {
      if (!currentConfig) return;
      currentConfig.break_minutes = Number(btn.dataset.value);
      renderConfig(currentConfig);
      scheduleSave(true);
    });
  });

  strictModeSwitch.addEventListener("change", () => {
    if (!currentConfig) return;
    currentConfig.strict_mode = strictModeSwitch.checked;
    scheduleSave(true);
  });

  preNotifySwitch.addEventListener("change", () => {
    if (!currentConfig) return;
    currentConfig.pre_break_notify_enabled = preNotifySwitch.checked;
    preNotifySegments.classList.toggle("hidden", !currentConfig.pre_break_notify_enabled);
    scheduleSave(true);
  });

  preNotifySegments.querySelectorAll(".seg-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      if (!currentConfig) return;
      currentConfig.pre_break_notify_secs = Number(btn.dataset.secs);
      renderConfig(currentConfig);
      scheduleSave(true);
    });
  });

  customMsgInput.addEventListener("input", () => {
    if (!currentConfig) return;
    currentConfig.custom_message = customMsgInput.value;
    scheduleSave(false);
  });

  themeSegments.querySelectorAll(".seg-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      if (!currentConfig) return;
      currentConfig.theme = btn.dataset.theme;
      renderConfig(currentConfig);
      scheduleSave(true);
    });
  });

  autostartSwitch.addEventListener("change", () => {
    if (!currentConfig) return;
    currentConfig.autostart = autostartSwitch.checked;
    scheduleSave(true);
  });

  previewBtn.addEventListener("click", async () => {
    try {
      await invoke("preview_break");
    } catch (err) {
      console.error("preview_break failed:", err);
    }
  });

  async function init() {
    if (strictKbdHint) {
      const isMac = /mac/i.test(navigator.platform || navigator.userAgent);
      const keys = isMac ? ["⌃", "⇧", "⌥", "E"] : ["Ctrl", "Shift", "Alt", "E"];
      strictKbdHint.innerHTML = keys.map((k) => `<kbd class="kbd-cap">${k}</kbd>`).join("");
    }

    await listen("timer:tick", (event) => {
      if (event && event.payload) {
        renderSnapshot(event.payload);
      }
    });

    try {
      const [cfg, snap] = await Promise.all([invoke("get_config"), invoke("get_state")]);
      renderConfig(cfg);
      renderSnapshot(snap);
    } catch (err) {
      console.error("failed to load settings:", err);
    }
  }

  init();
})();
