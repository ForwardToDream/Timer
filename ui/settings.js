(() => {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;
  const I18n = window.RestPulseI18n;
  const { formatMMSS, clamp, EMERGENCY_CAPS, ICONS, applyEffectiveTheme } = window.RestPulseShared;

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
  const chimeSwitch = document.getElementById("chimeSwitch");
  const testChimeBtn = document.getElementById("testChimeBtn");
  const microBreakSwitch = document.getElementById("microBreakSwitch");
  const breathGuideSwitch = document.getElementById("breathGuideSwitch");
  const customMsgInput = document.getElementById("customMsgInput");

  const closeWindowBtn = document.getElementById("closeWindowBtn");
  const themeSegments = document.getElementById("themeSegments");
  const adaptiveLightSwitch = document.getElementById("adaptiveLightSwitch");
  const localePicker = document.getElementById("localePicker");
  const localeTrigger = document.getElementById("localeTrigger");
  const localeLabel = document.getElementById("localeLabel");
  const localeMenu = document.getElementById("localeMenu");
  const autostartSwitch = document.getElementById("autostartSwitch");
  const updateBtn = document.getElementById("updateBtn");
  const updateIcon = document.getElementById("updateIcon");
  const updateLabel = document.getElementById("updateLabel");
  const updateProgressFill = document.getElementById("updateProgressFill");
  const saveToastEl = document.getElementById("saveToast");
  const previewBtn = document.getElementById("previewBtn");

  const UPDATE_ICONS = {
    refresh: '<path d="M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/>',
    arrowUp: '<path d="M12 19V5"/><polyline points="5 12 12 5 19 12"/>',
    download: '<path d="M12 3v12"/><polyline points="7 10 12 15 17 10"/><path d="M5 20h14"/>',
    check: '<polyline points="20 6 9 17 4 12"/>',
    alert: '<circle cx="12" cy="12" r="9"/><line x1="12" y1="8" x2="12" y2="12"/><line x1="12" y1="16" x2="12.01" y2="16"/>',
  };

  let currentConfig = null;
  let latestSnapshot = null;
  let latestUpdate = null;
  let activeLocale = "en";
  let saveTimer = null;
  let toastTimer = null;

  function applyTheme(theme, resolvedTheme, ambientRgb, adaptiveEnabled) {
    applyEffectiveTheme({ theme, resolvedTheme, ambientRgb, adaptiveEnabled });
  }

  function getLocaleDisplayLabel(code) {
    if (!code || code === "auto") return I18n.t(activeLocale, "auto");
    const entry = I18n.LANGUAGES.find((l) => l.code === code);
    return entry ? entry.label : code;
  }

  function syncLocalePicker(selectedCode) {
    const code = selectedCode || "auto";
    localeLabel.textContent = getLocaleDisplayLabel(code);
    localeMenu.querySelectorAll(".locale-option").forEach((btn) => {
      const val = btn.dataset.value;
      const isSelected = val === code;
      btn.classList.toggle("active", isSelected);
      btn.setAttribute("aria-selected", isSelected ? "true" : "false");
      if (val === "auto") {
        const span = btn.querySelector("span");
        if (span) span.textContent = I18n.t(activeLocale, "auto");
      }
    });
  }

  function setLocaleMenuOpen(open) {
    localeMenu.classList.toggle("open", open);
    localeTrigger.classList.toggle("open", open);
    localeTrigger.setAttribute("aria-expanded", open ? "true" : "false");
  }

  async function applyLocale(configuredLocale) {
    activeLocale = await I18n.load(configuredLocale);
    I18n.applyDOM(activeLocale);
    syncLocalePicker(configuredLocale || "auto");
    if (latestSnapshot) renderSnapshot(latestSnapshot);
    if (latestUpdate) renderUpdate(latestUpdate);
  }

  function renderUpdate(upd) {
    if (!upd || !updateBtn) return;
    latestUpdate = upd;
    const t = (k) => I18n.t(activeLocale, k);
    const cur = upd.current_version || "";
    const curLabel = cur ? `v${cur}` : "";
    const stage = upd.stage || "idle";

    updateBtn.classList.remove("available", "busy", "up-to-date", "error");
    updateIcon.classList.remove("spin");
    updateBtn.disabled = false;
    updateProgressFill.style.width = "0%";

    if (stage === "checking") {
      updateBtn.classList.add("busy");
      updateBtn.disabled = true;
      updateIcon.innerHTML = UPDATE_ICONS.refresh;
      updateIcon.classList.add("spin");
      updateLabel.textContent = curLabel;
      updateBtn.dataset.tip = t("checkingUpdates");
      updateBtn.setAttribute("aria-label", t("checkingUpdates"));
    } else if (stage === "available" && upd.latest_version) {
      updateBtn.classList.add("available");
      updateIcon.innerHTML = UPDATE_ICONS.arrowUp;
      updateLabel.textContent = `v${upd.latest_version}`;
      const tip = `${t("updateNow")} v${upd.latest_version}`;
      updateBtn.dataset.tip = tip;
      updateBtn.setAttribute("aria-label", tip);
    } else if (stage === "downloading") {
      updateBtn.classList.add("busy", "available");
      updateBtn.disabled = true;
      updateIcon.innerHTML = UPDATE_ICONS.download;
      const pct =
        upd.total_bytes > 0
          ? Math.min(100, Math.round((upd.downloaded_bytes / upd.total_bytes) * 100))
          : 0;
      updateProgressFill.style.width = `${pct}%`;
      updateLabel.textContent = pct > 0 ? `${pct}%` : t("downloading");
      updateBtn.dataset.tip = t("downloading");
      updateBtn.setAttribute("aria-label", t("downloading"));
    } else if (stage === "installing") {
      updateBtn.classList.add("busy", "available");
      updateBtn.disabled = true;
      updateIcon.innerHTML = UPDATE_ICONS.refresh;
      updateIcon.classList.add("spin");
      updateLabel.textContent = t("installing");
      updateBtn.dataset.tip = t("installing");
      updateBtn.setAttribute("aria-label", t("installing"));
    } else if (stage === "up_to_date") {
      updateBtn.classList.add("up-to-date");
      updateIcon.innerHTML = UPDATE_ICONS.check;
      updateLabel.textContent = curLabel;
      updateBtn.dataset.tip = t("upToDate");
      updateBtn.setAttribute("aria-label", t("upToDate"));
    } else if (stage === "error") {
      updateBtn.classList.add("error");
      updateIcon.innerHTML = UPDATE_ICONS.alert;
      updateLabel.textContent = curLabel;
      const tip = upd.error ? `${t("updateFailed")}: ${upd.error}` : t("updateFailed");
      updateBtn.dataset.tip = tip;
      updateBtn.setAttribute("aria-label", tip);
    } else {
      updateIcon.innerHTML = UPDATE_ICONS.refresh;
      updateLabel.textContent = curLabel;
      updateBtn.dataset.tip = t("checkUpdates");
      updateBtn.setAttribute("aria-label", t("checkUpdates"));
    }
  }

  function showSavedToast() {
    saveToastEl.classList.add("visible");
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      saveToastEl.classList.remove("visible");
    }, 1200);
  }

  function renderSnapshot(snap) {
    latestSnapshot = snap;
    applyTheme(
      snap.theme,
      snap.resolved_theme,
      snap.ambient_rgb,
      currentConfig ? currentConfig.adaptive_luminance : snap.adaptive_luminance
    );
    if (!currentConfig) {
      activeLocale = I18n.applyDOM(snap.locale);
    }

    heroCountdownEl.textContent = formatMMSS(snap.remaining_secs);
    cyclesLabelEl.textContent = `${snap.cycles_completed}`;

    const pct =
      snap.total_secs > 0
        ? Math.min(100, Math.max(0, (snap.remaining_secs / snap.total_secs) * 100))
        : 0;
    heroProgressEl.style.width = `${pct}%`;

    phaseDotEl.classList.remove("breaking", "paused");
    heroProgressEl.classList.remove("breaking", "paused");

    const t = (k) => I18n.t(activeLocale, k);

    if (snap.paused) {
      phaseLabelEl.textContent = t("paused");
      phaseDotEl.classList.add("paused");
      heroProgressEl.classList.add("paused");
      pauseIconEl.innerHTML = ICONS.play;
      pauseBtn.dataset.tip = t("resume");
      pauseBtn.setAttribute("aria-label", t("resume"));
    } else if (snap.phase === "breaking") {
      phaseLabelEl.textContent = t("rest");
      phaseDotEl.classList.add("breaking");
      heroProgressEl.classList.add("breaking");
      pauseIconEl.innerHTML = ICONS.pause;
      pauseBtn.dataset.tip = t("pause");
      pauseBtn.setAttribute("aria-label", t("pause"));
    } else {
      phaseLabelEl.textContent = t("work");
      pauseIconEl.innerHTML = ICONS.pause;
      pauseBtn.dataset.tip = t("pause");
      pauseBtn.setAttribute("aria-label", t("pause"));
    }

    const actionLocked =
      snap.phase === "breaking" &&
      !snap.paused &&
      (snap.strict_mode || (snap.cooldown_remaining_secs || 0) > 0);
    pauseBtn.disabled = actionLocked;
    resetBtn.disabled = actionLocked;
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

  async function renderConfig(cfg) {
    currentConfig = { ...cfg };
    applyTheme(cfg.theme, latestSnapshot?.resolved_theme, latestSnapshot?.ambient_rgb, cfg.adaptive_luminance);
    await applyLocale(cfg.locale || "auto");
    syncLocalePicker(cfg.locale || "auto");

    workMinutesInput.value = cfg.work_minutes;
    breakMinutesInput.value = cfg.break_minutes;
    snoozeMinutesInput.value = cfg.snooze_minutes;

    syncChipGroup(workChipsEl, cfg.work_minutes);
    syncChipGroup(breakChipsEl, cfg.break_minutes);

    strictModeSwitch.checked = Boolean(cfg.strict_mode);
    preNotifySwitch.checked = Boolean(cfg.pre_break_notify_enabled);
    preNotifySegments.classList.toggle("hidden", !cfg.pre_break_notify_enabled);
    syncSegments(preNotifySegments, "secs", cfg.pre_break_notify_secs);
    if (chimeSwitch) {
      chimeSwitch.checked = cfg.chime_enabled !== false;
    }
    if (microBreakSwitch) {
      microBreakSwitch.checked = cfg.micro_break_enabled !== false;
    }
    if (breathGuideSwitch) {
      breathGuideSwitch.checked = Boolean(cfg.breath_guide_enabled);
    }

    if (document.activeElement !== customMsgInput) {
      customMsgInput.value = cfg.custom_message || "";
    }

    syncSegments(themeSegments, "theme", cfg.theme);
    if (adaptiveLightSwitch) {
      adaptiveLightSwitch.checked = cfg.adaptive_luminance !== false;
    }
    autostartSwitch.checked = Boolean(cfg.autostart);

    if (latestSnapshot) {
      renderSnapshot(latestSnapshot);
    }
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

  if (chimeSwitch) {
    chimeSwitch.addEventListener("change", () => {
      if (!currentConfig) return;
      currentConfig.chime_enabled = chimeSwitch.checked;
      scheduleSave(true);
    });
  }

  if (testChimeBtn) {
    testChimeBtn.addEventListener("click", () => {
      invoke("play_chime").catch(() => {});
      testChimeBtn.classList.add("playing");
      setTimeout(() => testChimeBtn.classList.remove("playing"), 900);
    });
  }

  if (microBreakSwitch) {
    microBreakSwitch.addEventListener("change", () => {
      if (!currentConfig) return;
      currentConfig.micro_break_enabled = microBreakSwitch.checked;
      scheduleSave(true);
    });
  }

  if (breathGuideSwitch) {
    breathGuideSwitch.addEventListener("change", () => {
      if (!currentConfig) return;
      currentConfig.breath_guide_enabled = breathGuideSwitch.checked;
      scheduleSave(true);
    });
  }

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

  if (closeWindowBtn) {
    closeWindowBtn.addEventListener("click", async () => {
      try {
        await invoke("close_settings");
      } catch (err) {
        console.error("close_settings failed:", err);
      }
    });
  }

  localeTrigger.addEventListener("click", (e) => {
    e.stopPropagation();
    setLocaleMenuOpen(!localeMenu.classList.contains("open"));
  });

  document.addEventListener("click", (e) => {
    if (!localePicker.contains(e.target)) {
      setLocaleMenuOpen(false);
    }
  });

  window.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && localeMenu.classList.contains("open")) {
      e.preventDefault();
      setLocaleMenuOpen(false);
      localeTrigger.focus();
    }
  });

  if (adaptiveLightSwitch) {
    adaptiveLightSwitch.addEventListener("change", () => {
      if (!currentConfig) return;
      currentConfig.adaptive_luminance = adaptiveLightSwitch.checked;
      scheduleSave(true);
    });
  }

  autostartSwitch.addEventListener("change", () => {
    if (!currentConfig) return;
    currentConfig.autostart = autostartSwitch.checked;
    scheduleSave(true);
  });

  if (updateBtn) {
    updateBtn.addEventListener("click", async () => {
      if (updateBtn.disabled) return;
      try {
        if (latestUpdate?.stage === "available") {
          if (latestUpdate.can_auto_install) {
            await invoke("install_update");
          } else {
            await invoke("open_release_page");
          }
        } else {
          const next = await invoke("check_for_updates");
          renderUpdate(next);
        }
      } catch (err) {
        console.error("update action failed:", err);
      }
    });
  }

  previewBtn.addEventListener("click", async () => {
    try {
      await invoke("preview_break");
    } catch (err) {
      console.error("preview_break failed:", err);
    }
  });

  async function init() {
    for (const lang of I18n.LANGUAGES) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "locale-option";
      btn.setAttribute("role", "option");
      btn.setAttribute("aria-selected", "false");
      btn.dataset.value = lang.code;
      btn.innerHTML = `<span>${lang.label}</span>${ICONS.checkSvg}`;
      btn.addEventListener("click", () => {
        if (!currentConfig) return;
        currentConfig.locale = lang.code;
        setLocaleMenuOpen(false);
        renderConfig(currentConfig);
        scheduleSave(true);
      });
      localeMenu.appendChild(btn);
    }

    if (strictKbdHint) {
      strictKbdHint.innerHTML = EMERGENCY_CAPS.map((k) => `<kbd class="kbd-cap">${k}</kbd>`).join("");
    }

    await listen("timer:tick", (event) => {
      if (event && event.payload) {
        renderSnapshot(event.payload);
      }
    });

    await listen("update:status", (event) => {
      if (event && event.payload) {
        renderUpdate(event.payload);
      }
    });

    try {
      const [cfg, snap, upd] = await Promise.all([
        invoke("get_config"),
        invoke("get_state"),
        invoke("get_update_status"),
      ]);
      await I18n.load(cfg.locale || snap.locale || "auto");
      await renderConfig(cfg);
      renderSnapshot(snap);
      renderUpdate(upd);
    } catch (err) {
      console.error("failed to load settings:", err);
    }
  }

  init();
})();
