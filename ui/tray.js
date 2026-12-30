(() => {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;
  const I18n = window.RestPulseI18n;
  const Render = window.RestPulseRender;
  const { ICONS, formatMMSS, applyEffectiveTheme } = window.RestPulseShared;

  const trayDot = document.getElementById("trayDot");
  const trayPhaseLabel = document.getElementById("trayPhaseLabel");
  const trayTime = document.getElementById("trayTime");
  const trayProgress = document.getElementById("trayProgress");
  const trayPauseBtn = document.getElementById("trayPauseBtn");
  const trayPauseIcon = document.getElementById("trayPauseIcon");
  const trayPauseLabel = document.getElementById("trayPauseLabel");
  const trayBreakBtn = document.getElementById("trayBreakBtn");
  const traySkipBtn = document.getElementById("traySkipBtn");
  const trayResetBtn = document.getElementById("trayResetBtn");
  const trayNoteBtn = document.getElementById("trayNoteBtn");
  const trayNoteDot = document.getElementById("trayNoteDot");
  const traySettingsBtn = document.getElementById("traySettingsBtn");
  const trayUpdateDot = document.getElementById("trayUpdateDot");
  const trayQuitBtn = document.getElementById("trayQuitBtn");

  const dirty = Render.createDirtyCache();
  let activeLocale = "";

  function renderSnapshot(snap) {
    if (!snap) return;
    const themeKey = `${snap.theme}|${snap.resolved_theme}|${snap.ambient_luminance}|${snap.adaptive_luminance}|${(snap.ambient_rgb || []).join(",")}`;
    if (dirty.changed("theme", themeKey)) {
      applyEffectiveTheme({
        theme: snap.theme,
        resolvedTheme: snap.resolved_theme,
        ambientRgb: snap.ambient_rgb,
        ambientLuminance: snap.ambient_luminance,
        adaptiveEnabled: snap.adaptive_luminance,
      });
    }

    const resolvedLoc = I18n.resolve(snap.locale);
    if (dirty.changed("locale", resolvedLoc)) {
      activeLocale = I18n.applyDOM(snap.locale);
    }
    const t = (k) => I18n.t(activeLocale, k);

    const mmss = formatMMSS(snap.remaining_secs);
    if (dirty.changed("time", mmss)) {
      trayTime.textContent = mmss;
    }
    const pct =
      snap.total_secs > 0
        ? Math.min(100, Math.max(0, ((snap.total_secs - snap.remaining_secs) / snap.total_secs) * 100))
        : 0;
    const pctStr = `${pct.toFixed(1)}%`;
    if (dirty.changed("pct", pctStr)) {
      trayProgress.style.width = pctStr;
    }

    const stateKey = `${snap.paused ? "p" : snap.phase}|${activeLocale}`;
    if (dirty.changed("state", stateKey)) {
      trayPhaseLabel.removeAttribute("role");
      trayDot.classList.remove("breaking", "paused");
      trayProgress.classList.remove("breaking", "paused");

      if (snap.paused) {
        trayPhaseLabel.textContent = t("paused");
        trayDot.classList.add("paused");
        trayProgress.classList.add("paused");
        trayPauseIcon.innerHTML = ICONS.play;
        trayPauseLabel.textContent = t("resume");
      } else if (snap.phase === "breaking") {
        trayPhaseLabel.textContent = t("rest");
        trayDot.classList.add("breaking");
        trayProgress.classList.add("breaking");
        trayPauseIcon.innerHTML = ICONS.pause;
        trayPauseLabel.textContent = t("pause");
      } else {
        trayPhaseLabel.textContent = t("work");
        trayPauseIcon.innerHTML = ICONS.pause;
        trayPauseLabel.textContent = t("pause");
      }
    }

    const actionLocked =
      snap.phase === "breaking" &&
      !snap.paused &&
      (snap.strict_mode || (snap.cooldown_remaining_secs || 0) > 0);
    if (dirty.changed("locked", actionLocked)) {
      trayPauseBtn.disabled = actionLocked;
      traySkipBtn.disabled = actionLocked;
      trayResetBtn.disabled = actionLocked;
    }

    const noteDisabled = snap.phase === "breaking" && !snap.paused;
    if (dirty.changed("noteDisabled", noteDisabled)) {
      trayNoteBtn.disabled = noteDisabled;
    }
    const hasNote = Boolean(snap.has_note);
    if (dirty.changed("hasNote", hasNote)) {
      trayNoteBtn.classList.toggle("has-note", hasNote);
      trayNoteDot.classList.toggle("hidden", !hasNote);
    }
    const noteOpen = Boolean(snap.note_open);
    if (dirty.changed("noteOpen", noteOpen)) {
      trayNoteBtn.classList.toggle("active", noteOpen);
      trayNoteBtn.setAttribute("aria-pressed", noteOpen ? "true" : "false");
    }

    const updateVer = snap.update_available || "";
    if (dirty.changed("updateVer", `${updateVer}|${activeLocale}`)) {
      trayUpdateDot.classList.toggle("hidden", !updateVer);
      if (updateVer) {
        traySettingsBtn.dataset.tip = `${t("updateNow")} v${updateVer}`;
      } else {
        delete traySettingsBtn.dataset.tip;
      }
    }
  }

  let actionPending = false;
  async function runAndClose(cmd, args) {
    if (actionPending) return;
    actionPending = true;
    try {
      await invoke(cmd, args);
      await invoke("close_tray_menu");
    } catch (err) {
      console.error(`tray action ${cmd} failed:`, err);
      trayPhaseLabel.textContent = "!";
      trayPhaseLabel.setAttribute("role", "alert");
      dirty.reset("state");
    } finally {
      actionPending = false;
    }
  }

  trayPauseBtn.addEventListener("click", () => runAndClose("toggle_pause"));
  trayBreakBtn.addEventListener("click", () => runAndClose("start_break_now"));
  traySkipBtn.addEventListener("click", () => runAndClose("skip_phase", { force: false }));
  trayResetBtn.addEventListener("click", () => runAndClose("reset_cycle"));
  trayNoteBtn.addEventListener("click", () => runAndClose("toggle_note", { holdBreak: false }));
  traySettingsBtn.addEventListener("click", () => runAndClose("open_settings"));
  trayQuitBtn.addEventListener("click", () => invoke("quit_app").catch(() => {}));

  window.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      invoke("close_tray_menu").catch(() => {});
    }
  });

  async function init() {
    await listen("timer:tick", async (event) => {
      if (event && event.payload) {
        if (I18n.resolve(event.payload.locale) !== activeLocale) {
          await I18n.load(event.payload.locale);
        }
        renderSnapshot(event.payload);
      }
    });

    try {
      const snap = await invoke("get_state");
      await I18n.load(snap.locale || "auto");
      renderSnapshot(snap);
    } catch (err) {
      console.error("failed to hydrate tray menu:", err);
    }
  }

  init();
})();
