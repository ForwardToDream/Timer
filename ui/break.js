(() => {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;
  const I18n = window.RestPulseI18n;
  const {
    EMERGENCY_CAPS,
    ICONS,
    formatMMSS,
    formatResumeTime,
    renderKeycaps,
    applyEffectiveTheme,
  } = window.RestPulseShared;

  const RING_RADIUS = 118;
  const RING_CIRCUMFERENCE = 2 * Math.PI * RING_RADIUS;
  const HOLD_RADIUS = 22;
  const HOLD_CIRCUMFERENCE = 2 * Math.PI * HOLD_RADIUS;
  const HOLD_DURATION_MS = 1500;

  const breakScreen = document.querySelector(".break-screen");
  const breakTop = document.querySelector(".break-top-pill");
  const breakCenter = document.querySelector(".break-center");
  const breakBottom = document.querySelector(".break-bottom");
  const floatingActions = document.getElementById("floatingActions");
  const regionRoll = Math.random();
  const xRoll = Math.random();
  const yRoll = Math.random();

  const ringWrapper = document.querySelector(".ring-wrapper");
  const deepDimVeil = document.getElementById("deepDimVeil");
  const luminanceRampVeil = document.getElementById("luminanceRampVeil");
  const ringEl = document.getElementById("ringProgress");
  const ringHeadEl = document.getElementById("ringHead");
  const ringHeadGlowEl = document.getElementById("ringHeadGlow");
  const countdownEl = document.getElementById("breakCountdown");
  const sublabelEl = document.getElementById("breakSublabel");
  const headlineEl = document.getElementById("breakHeadline");
  const badgeIconEl = document.getElementById("badgeIcon");
  const badgeTextEl = document.getElementById("badgeText");

  const normalActionsEl = document.getElementById("normalActions");
  const previewActionsEl = document.getElementById("previewActions");
  const cooldownPillEl = document.getElementById("cooldownPill");
  const cooldownTextEl = document.getElementById("cooldownText");
  const strictUnlockBtn = document.getElementById("strictUnlockBtn");
  const holdRingEl = document.getElementById("holdRingProgress");
  const shortcutHintEl = document.getElementById("shortcutHint");

  const pauseBreakBtn = document.getElementById("pauseBreakBtn");
  const snoozeShortBtn = document.getElementById("snoozeShortBtn");
  const snoozeLongBtn = document.getElementById("snoozeLongBtn");
  const skipBtn = document.getElementById("skipBtn");
  const closePreviewBtn = document.getElementById("closePreviewBtn");
  const mindfulItems = Array.from(document.querySelectorAll("#mindfulStrip .mindful-item"));

  ringEl.style.strokeDasharray = `${RING_CIRCUMFERENCE}`;
  ringEl.style.strokeDashoffset = "0";
  holdRingEl.style.strokeDasharray = `${HOLD_CIRCUMFERENCE}`;
  holdRingEl.style.strokeDashoffset = `${HOLD_CIRCUMFERENCE}`;

  let activeMindful = 0;
  let previewBreakMinutes = 10;
  let latestSnapshot = null;
  let activeLocale = "";
  let lastThemeKey = "";
  let lastBadgeIcon = "";
  let lastShortcutKey = "";
  let lastRingRatio = -1;
  let strictUnlocked = false;
  let snoozeMinutes = 5;
  let alternateSnoozeMinutes = 10;
  let hoveringDial = false;
  let dimAwakeTimer = null;
  let readySignaled = false;
  let rampApplied = false;

  let holdRaf = null;
  let holdStartTs = 0;

  function applyTheme(theme, resolvedTheme, ambientLuminance) {
    const effective = applyEffectiveTheme({
      theme,
      resolvedTheme,
      ambientLuminance,
      preferNightDark: true,
    });
    window.RestPulseZen?.setContext?.({ theme: theme || "auto", resolvedTheme: effective });
    return effective;
  }

  function applyInitialLuminanceRamp(ambientLuminance, effectiveTheme) {
    if (rampApplied || !luminanceRampVeil) return;
    rampApplied = true;
    if (
      typeof ambientLuminance !== "number" ||
      window.matchMedia("(prefers-reduced-motion: reduce)").matches
    ) {
      return;
    }
    const targetLum = effectiveTheme === "dark" ? 0.12 : 0.86;
    const delta = ambientLuminance - targetLum;
    if (Math.abs(delta) < 0.22) return;

    const strength = Math.min(0.56, Math.abs(delta) * 0.72);
    luminanceRampVeil.style.background = delta > 0 ? "#f2ece0" : "#0b0f0d";
    luminanceRampVeil.style.transition = "none";
    luminanceRampVeil.style.opacity = strength.toFixed(3);
    // Force layout flush so the transition glides smoothly from frame 0 -> 4.2s
    void luminanceRampVeil.offsetWidth;
    requestAnimationFrame(() => {
      luminanceRampVeil.style.transition = "opacity 4.2s cubic-bezier(0.22, 1, 0.36, 1)";
      luminanceRampVeil.style.opacity = "0";
    });
  }

  function formatDisplayTime(displaySecs, snap) {
    const calmEligible =
      !snap.is_preview &&
      snap.phase === "breaking" &&
      displaySecs >= 60;
    if (calmEligible && !hoveringDial) {
      return `~${Math.max(1, Math.ceil(displaySecs / 60))}m`;
    }
    return formatMMSS(displaySecs);
  }

  function updateCountdownText() {
    if (!latestSnapshot) return;
    const snap = latestSnapshot;
    const isPreviewWorking = snap.is_preview && snap.phase === "working";
    const displaySecs = isPreviewWorking ? previewBreakMinutes * 60 : snap.remaining_secs;
    countdownEl.textContent = formatDisplayTime(displaySecs, snap);
  }

  function rotateMindful() {
    if (mindfulItems.length === 0) return;
    mindfulItems[activeMindful].classList.remove("active");
    activeMindful = (activeMindful + 1) % mindfulItems.length;
    mindfulItems[activeMindful].classList.add("active");
    window.RestPulseZen?.triggerPulse?.();
  }

  function positionFloatingActions() {
    breakScreen.classList.remove("actions-in-flow");
    if (floatingActions.classList.contains("hidden")) return;

    const width = breakScreen.clientWidth;
    const height = breakScreen.clientHeight;
    const edge = Math.min(96, Math.max(28, Math.min(width, height) * 0.08));
    const gap = 16;
    const barWidth = floatingActions.offsetWidth;
    const barHeight = floatingActions.offsetHeight;
    const minX = edge;
    const maxX = width - edge - barWidth;
    const minY = Math.max(edge, breakTop.offsetTop + breakTop.offsetHeight + gap);
    const maxY = Math.min(height - edge, breakBottom.offsetTop - gap) - barHeight;

    const leftOfCenter = breakCenter.offsetLeft - gap - barWidth;
    const rightOfCenter = breakCenter.offsetLeft + breakCenter.offsetWidth + gap;
    const aboveCenter = breakCenter.offsetTop - gap - barHeight;
    const belowCenter = breakCenter.offsetTop + breakCenter.offsetHeight + gap;
    const regions = [
      [minX, minY, leftOfCenter, maxY],
      [rightOfCenter, minY, maxX, maxY],
      [leftOfCenter, minY, rightOfCenter, aboveCenter],
      [leftOfCenter, belowCenter, rightOfCenter, maxY],
    ]
      .map(([left, top, right, bottom]) => ({
        left: Math.max(minX, left),
        top: Math.max(minY, top),
        right: Math.min(maxX, right),
        bottom: Math.min(maxY, bottom),
      }))
      .filter(({ left, top, right, bottom }) => right > left && bottom > top);

    if (regions.length === 0) {
      const offset = (xRoll - 0.5) * Math.max(0, maxX - minX);
      floatingActions.style.setProperty("--actions-x", `${offset}px`);
      breakScreen.classList.add("actions-in-flow");
      return;
    }

    const { left, top, right, bottom } = regions[Math.floor(regionRoll * regions.length)];
    floatingActions.style.setProperty("--actions-x", `${left + xRoll * (right - left)}px`);
    floatingActions.style.setProperty("--actions-y", `${top + yRoll * (bottom - top)}px`);
  }

  function renderShortcutHint(snap, inCooldown) {
    const locked = snap.strict_mode && !strictUnlocked;
    const mode = inCooldown ? "none" : snap.is_preview ? "preview" : locked ? "locked" : "none";
    shortcutHintEl.classList.toggle("hidden", mode === "none");
    if (mode === "none" || mode === lastShortcutKey) return;
    lastShortcutKey = mode;
    if (mode === "preview") {
      shortcutHintEl.innerHTML = `${renderKeycaps(["Esc"])} ${ICONS.closeSvg}`;
    } else if (mode === "locked") {
      shortcutHintEl.innerHTML = `${ICONS.holdSvg}<span class="tabular">1.5s</span><span>·</span>${renderKeycaps(EMERGENCY_CAPS)} ${ICONS.skipSvg}`;
    }
  }

  function setBadgeIcon(svg) {
    if (svg === lastBadgeIcon) return;
    lastBadgeIcon = svg;
    badgeIconEl.innerHTML = svg;
  }

  function renderSnapshot(snap) {
    latestSnapshot = snap;
    const themeKey = `${snap.theme || "auto"}|${snap.resolved_theme || ""}|${snap.ambient_luminance ?? ""}`;
    let effectiveTheme = document.documentElement.getAttribute("data-effective-theme") || "light";
    if (themeKey !== lastThemeKey) {
      lastThemeKey = themeKey;
      effectiveTheme = applyTheme(snap.theme, snap.resolved_theme, snap.ambient_luminance);
    }
    if (breakScreen.classList.contains("entered")) {
      applyInitialLuminanceRamp(snap.ambient_luminance, effectiveTheme);
    }
    window.RestPulseZen?.setBreathGuide?.(Boolean(snap.breath_guide_enabled));
    const resolvedLoc = I18n.resolve(snap.locale);
    if (resolvedLoc !== activeLocale) {
      activeLocale = I18n.applyDOM(snap.locale);
    }
    const t = (k) => I18n.t(activeLocale, k);

    if (!snap.strict_mode || snap.phase !== "breaking" || snap.is_preview) {
      strictUnlocked = false;
    }

    const isPreviewWorking = snap.is_preview && snap.phase === "working";
    const displaySecs = isPreviewWorking ? previewBreakMinutes * 60 : snap.remaining_secs;
    const totalSecs = isPreviewWorking ? previewBreakMinutes * 60 : Math.max(1, snap.total_secs);
    const ratio = isPreviewWorking ? 0.78 : Math.min(1, Math.max(0, displaySecs / totalSecs));
    const cooldownSecs = Math.max(0, Number(snap.cooldown_remaining_secs) || 0);
    const inCooldown = snap.phase === "breaking" && cooldownSecs > 0;

    countdownEl.textContent = formatDisplayTime(displaySecs, snap);
    if (Math.abs(ratio - lastRingRatio) > 0.0002) {
      lastRingRatio = ratio;
      ringEl.style.strokeDashoffset = `${RING_CIRCUMFERENCE * (1 - ratio)}`;
      if (ringHeadEl && ringHeadGlowEl) {
        const visible = ratio > 0.004;
        ringHeadEl.style.opacity = visible ? "1" : "0";
        ringHeadGlowEl.style.opacity = visible ? "0.85" : "0";
        if (visible) {
          const angle = ratio * Math.PI * 2;
          const hx = (130 + RING_RADIUS * Math.cos(angle)).toFixed(2);
          const hy = (130 + RING_RADIUS * Math.sin(angle)).toFixed(2);
          ringHeadEl.setAttribute("cx", hx);
          ringHeadEl.setAttribute("cy", hy);
          ringHeadGlowEl.setAttribute("cx", hx);
          ringHeadGlowEl.setAttribute("cy", hy);
        }
      }
    }

    // 30s deep-stillness auto-dimming to relax tired eyes & invite closing them
    const elapsedBreak =
      typeof snap.break_elapsed_secs === "number"
        ? snap.break_elapsed_secs
        : Math.max(0, totalSecs - displaySecs);
    const shouldDeepDim = !snap.is_preview && snap.phase === "breaking" && elapsedBreak >= 30;
    if (deepDimVeil) {
      deepDimVeil.classList.toggle("active", shouldDeepDim);
    }

    const customMsg = (snap.custom_message || "").trim();
    const nextHeadline = customMsg || t("headline");
    if (headlineEl.textContent !== nextHeadline) {
      headlineEl.textContent = nextHeadline;
    }

    if (snap.is_preview) {
      setBadgeIcon(ICONS.eye);
      badgeTextEl.textContent = t("preview");
      sublabelEl.textContent = `${previewBreakMinutes}m`;
      cooldownPillEl.classList.add("hidden");
      normalActionsEl.classList.add("hidden");
      floatingActions.classList.add("hidden");
      strictUnlockBtn.classList.add("hidden");
      previewActionsEl.classList.remove("hidden");
      renderShortcutHint(snap, false);
      return;
    }

    previewActionsEl.classList.add("hidden");
    sublabelEl.textContent = `→ ${formatResumeTime(snap.remaining_secs)}`;

    snoozeMinutes = Math.max(1, Number(snap.snooze_minutes) || 5);
    alternateSnoozeMinutes = snoozeMinutes === 10 ? 15 : 10;
    snoozeShortBtn.textContent = `+${snoozeMinutes}m`;
    snoozeLongBtn.textContent = `+${alternateSnoozeMinutes}m`;
    snoozeShortBtn.setAttribute("aria-label", `${t("snooze")} +${snoozeMinutes}m`);
    snoozeLongBtn.setAttribute("aria-label", `${t("snooze")} +${alternateSnoozeMinutes}m`);

    if (inCooldown) {
      setBadgeIcon(snap.strict_mode ? ICONS.lock : ICONS.droplet);
      badgeTextEl.textContent = snap.strict_mode ? t("strict") : t("rest");
      cooldownTextEl.textContent = `${cooldownSecs}s`;
      cooldownPillEl.classList.remove("hidden");
      normalActionsEl.classList.add("hidden");
      floatingActions.classList.add("hidden");
      strictUnlockBtn.classList.add("hidden");
      renderShortcutHint(snap, true);
      return;
    }

    cooldownPillEl.classList.add("hidden");
    const locked = snap.strict_mode && !strictUnlocked;
    setBadgeIcon(locked ? ICONS.lock : snap.strict_mode ? ICONS.unlock : ICONS.droplet);
    badgeTextEl.textContent = locked ? t("strict") : snap.strict_mode ? t("unlocked") : t("rest");
    normalActionsEl.classList.toggle("hidden", locked);
    strictUnlockBtn.classList.toggle("hidden", !locked);
    renderShortcutHint(snap, false);

    const wasHidden = floatingActions.classList.contains("hidden");
    floatingActions.classList.toggle("hidden", locked);
    if (wasHidden && !locked) positionFloatingActions();
  }

  function isForcedAction() {
    return Boolean(latestSnapshot && latestSnapshot.strict_mode && strictUnlocked);
  }

  function cancelHoldUnlock() {
    if (holdRaf !== null) {
      cancelAnimationFrame(holdRaf);
      holdRaf = null;
    }
    strictUnlockBtn.classList.remove("holding");
    holdRingEl.style.strokeDashoffset = `${HOLD_CIRCUMFERENCE}`;
  }

  function startHoldUnlock() {
    if (!latestSnapshot || !latestSnapshot.strict_mode || strictUnlocked || holdRaf !== null) {
      return;
    }
    holdStartTs = performance.now();
    strictUnlockBtn.classList.add("holding");

    const step = (now) => {
      const progress = Math.min(1, (now - holdStartTs) / HOLD_DURATION_MS);
      holdRingEl.style.strokeDashoffset = `${HOLD_CIRCUMFERENCE * (1 - progress)}`;
      if (progress >= 1) {
        holdRaf = null;
        strictUnlockBtn.classList.remove("holding");
        holdRingEl.style.strokeDashoffset = `${HOLD_CIRCUMFERENCE}`;
        strictUnlocked = true;
        window.RestPulseZen?.triggerPulse?.();
        if (latestSnapshot) renderSnapshot(latestSnapshot);
        return;
      }
      holdRaf = requestAnimationFrame(step);
    };

    holdRaf = requestAnimationFrame(step);
  }

  strictUnlockBtn.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    startHoldUnlock();
  });
  strictUnlockBtn.addEventListener("pointerup", cancelHoldUnlock);
  strictUnlockBtn.addEventListener("pointerleave", cancelHoldUnlock);
  strictUnlockBtn.addEventListener("pointercancel", cancelHoldUnlock);
  window.addEventListener("blur", cancelHoldUnlock);

  strictUnlockBtn.addEventListener("keydown", (e) => {
    if (e.key === " " || e.key === "Enter") {
      e.preventDefault();
      if (!e.repeat) startHoldUnlock();
    }
  });
  strictUnlockBtn.addEventListener("keyup", (e) => {
    if (e.key === " " || e.key === "Enter") {
      cancelHoldUnlock();
    }
  });

  pauseBreakBtn.addEventListener("click", async () => {
    try {
      await invoke("pause_break", { force: isForcedAction() });
    } catch (err) {
      console.error("pause_break failed:", err);
    }
  });

  snoozeShortBtn.addEventListener("click", async () => {
    try {
      await invoke("snooze_break", { minutes: snoozeMinutes, force: isForcedAction() });
    } catch (err) {
      console.error("snooze_break failed:", err);
    }
  });

  snoozeLongBtn.addEventListener("click", async () => {
    try {
      await invoke("snooze_break", { minutes: alternateSnoozeMinutes, force: isForcedAction() });
    } catch (err) {
      console.error("snooze_break failed:", err);
    }
  });

  skipBtn.addEventListener("click", async () => {
    try {
      await invoke("skip_phase", { force: isForcedAction() });
    } catch (err) {
      console.error("skip_phase failed:", err);
    }
  });

  closePreviewBtn.addEventListener("click", async () => {
    try {
      await invoke("close_preview");
    } catch (err) {
      console.error("close_preview failed:", err);
    }
  });

  window.addEventListener("keydown", async (e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      if (latestSnapshot?.is_preview && !e.repeat) {
        try {
          await invoke("close_preview");
        } catch (err) {
          console.error("close_preview failed:", err);
        }
      }
      return;
    }

    const isEmergencyKey = e.code === "KeyE" || e.key.toLowerCase() === "e";
    if (!e.ctrlKey || !e.shiftKey || !e.altKey || e.metaKey || !isEmergencyKey) return;
    e.preventDefault();
    if (e.repeat || e.isComposing || latestSnapshot?.phase !== "breaking" || latestSnapshot.is_preview) return;

    try {
      await invoke("skip_phase", { force: true });
    } catch (err) {
      console.error("emergency skip failed:", err);
    }
  });

  if (ringWrapper) {
    ringWrapper.addEventListener("pointerenter", () => {
      hoveringDial = true;
      updateCountdownText();
    });
    ringWrapper.addEventListener("pointerleave", () => {
      hoveringDial = false;
      updateCountdownText();
    });
  }

  window.addEventListener(
    "pointermove",
    () => {
      if (!deepDimVeil || !deepDimVeil.classList.contains("active")) return;
      deepDimVeil.classList.add("awake");
      if (dimAwakeTimer) clearTimeout(dimAwakeTimer);
      dimAwakeTimer = setTimeout(() => {
        deepDimVeil.classList.remove("awake");
      }, 5000);
    },
    { passive: true }
  );

  async function init() {
    setInterval(rotateMindful, 8000);
    const resizeObserver = new ResizeObserver(positionFloatingActions);
    for (const element of [breakScreen, breakTop, breakCenter, breakBottom, floatingActions]) {
      resizeObserver.observe(element);
    }

    await listen("timer:tick", async (event) => {
      if (event && event.payload) {
        if (I18n.resolve(event.payload.locale) !== activeLocale) {
          await I18n.load(event.payload.locale);
        }
        renderSnapshot(event.payload);
      }
    });

    try {
      const [snap, cfg] = await Promise.all([invoke("get_state"), invoke("get_config")]);
      if (cfg && typeof cfg.break_minutes === "number") {
        previewBreakMinutes = cfg.break_minutes;
      }
      await I18n.load(snap.locale || cfg?.locale || "auto");
      renderSnapshot(snap);
    } catch (err) {
      console.error("failed to hydrate break overlay:", err);
    } finally {
      if (!readySignaled) {
        readySignaled = true;
        requestAnimationFrame(() => {
          invoke("break_window_ready")
            .catch(() => {})
            .finally(() => {
              requestAnimationFrame(() => {
                const finishEntrance = () => {
                  breakScreen.classList.add("entered");
                  positionFloatingActions();
                  if (latestSnapshot) {
                    const eff = applyTheme(
                      latestSnapshot.theme,
                      latestSnapshot.resolved_theme,
                      latestSnapshot.ambient_luminance
                    );
                    applyInitialLuminanceRamp(latestSnapshot.ambient_luminance, eff);
                  }
                  invoke("break_enter_fullscreen").catch(() => {});
                };
                if (window.RestPulseZen?.startEntrance) {
                  window.RestPulseZen.startEntrance(finishEntrance);
                } else {
                  finishEntrance();
                }
              });
            });
        });
      }
    }
  }

  init();
})();
