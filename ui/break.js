(() => {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;

  const RING_RADIUS = 112;
  const RING_CIRCUMFERENCE = 2 * Math.PI * RING_RADIUS;
  const HOLD_RADIUS = 22;
  const HOLD_CIRCUMFERENCE = 2 * Math.PI * HOLD_RADIUS;
  const HOLD_DURATION_MS = 1500;

  const isMac = /mac/i.test(navigator.platform || navigator.userAgent);
  const EMERGENCY_CAPS = isMac ? ["⌃", "⇧", "⌥", "E"] : ["Ctrl", "Shift", "Alt", "E"];

  const breakScreen = document.querySelector(".break-screen");
  const breakTop = document.querySelector(".break-top-pill");
  const breakCenter = document.querySelector(".break-center");
  const breakBottom = document.querySelector(".break-bottom");
  const floatingActions = document.getElementById("floatingActions");
  const regionRoll = Math.random();
  const xRoll = Math.random();
  const yRoll = Math.random();

  const ringEl = document.getElementById("ringProgress");
  const countdownEl = document.getElementById("breakCountdown");
  const sublabelEl = document.getElementById("breakSublabel");
  const headlineEl = document.getElementById("breakHeadline");
  const badgeIconEl = document.getElementById("badgeIcon");
  const badgeTextEl = document.getElementById("badgeText");

  const normalActionsEl = document.getElementById("normalActions");
  const previewActionsEl = document.getElementById("previewActions");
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

  const ICONS = {
    droplet: '<path d="M12 2.69l5.66 5.66a8 8 0 1 1-11.31 0z"/>',
    lock: '<rect width="18" height="11" x="3" y="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/>',
    unlock: '<rect width="18" height="11" x="3" y="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 9.9-1"/>',
    eye: '<path d="M2 12s3-7 10-7 10 7 10 7-3 7-10 7-10-7-10-7Z"/><circle cx="12" cy="12" r="3"/>',
    close: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>',
    skip: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="5 4 15 12 5 20 5 4"/><line x1="19" y1="5" x2="19" y2="19"/></svg>',
    hold: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><circle cx="12" cy="12" r="3" fill="currentColor"/></svg>',
  };

  let activeMindful = 0;
  let previewBreakMinutes = 10;
  let latestSnapshot = null;
  let strictUnlocked = false;
  let snoozeMinutes = 5;
  let alternateSnoozeMinutes = 10;

  let holdRaf = null;
  let holdStartTs = 0;

  function pad(n) {
    return String(n).padStart(2, "0");
  }

  function formatMMSS(secs) {
    const s = Math.max(0, Math.floor(secs));
    return `${pad(Math.floor(s / 60))}:${pad(s % 60)}`;
  }

  function formatResumeTime(remainingSecs) {
    const target = new Date(Date.now() + remainingSecs * 1000);
    return `${pad(target.getHours())}:${pad(target.getMinutes())}`;
  }

  function applyTheme(theme) {
    document.documentElement.setAttribute("data-theme", theme || "auto");
  }

  function rotateMindful() {
    if (mindfulItems.length === 0) return;
    mindfulItems[activeMindful].classList.remove("active");
    activeMindful = (activeMindful + 1) % mindfulItems.length;
    mindfulItems[activeMindful].classList.add("active");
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

    // These rectangles contain the positions where the bar's top-left corner can go.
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

  function renderKeycaps(keys) {
    return `<span class="kbd-group">${keys
      .map((k) => `<kbd class="kbd-cap">${k}</kbd>`)
      .join("")}</span>`;
  }

  function renderShortcutHint(snap) {
    const locked = snap.strict_mode && !strictUnlocked;
    shortcutHintEl.classList.toggle("hidden", !snap.is_preview && !locked);
    if (snap.is_preview) {
      shortcutHintEl.innerHTML = `${renderKeycaps(["Esc"])} ${ICONS.close}`;
    } else if (locked) {
      shortcutHintEl.innerHTML = `${ICONS.hold}<span class="tabular">1.5s</span><span>·</span>${renderKeycaps(EMERGENCY_CAPS)} ${ICONS.skip}`;
    }
  }

  function renderSnapshot(snap) {
    latestSnapshot = snap;
    applyTheme(snap.theme);

    if (!snap.strict_mode || snap.phase !== "breaking" || snap.is_preview) {
      strictUnlocked = false;
    }

    const isPreviewWorking = snap.is_preview && snap.phase === "working";
    const displaySecs = isPreviewWorking ? previewBreakMinutes * 60 : snap.remaining_secs;
    const totalSecs = isPreviewWorking ? previewBreakMinutes * 60 : Math.max(1, snap.total_secs);
    const ratio = isPreviewWorking ? 0.78 : Math.min(1, Math.max(0, displaySecs / totalSecs));

    countdownEl.textContent = formatMMSS(displaySecs);
    ringEl.style.strokeDashoffset = `${RING_CIRCUMFERENCE * (1 - ratio)}`;

    const customMsg = (snap.custom_message || "").trim();
    headlineEl.textContent = customMsg || "休息 · 饮水";

    if (snap.is_preview) {
      badgeIconEl.innerHTML = ICONS.eye;
      badgeTextEl.textContent = "预览";
      sublabelEl.textContent = `${previewBreakMinutes}m`;
      normalActionsEl.classList.add("hidden");
      floatingActions.classList.add("hidden");
      strictUnlockBtn.classList.add("hidden");
      previewActionsEl.classList.remove("hidden");
      renderShortcutHint(snap);
      return;
    }

    previewActionsEl.classList.add("hidden");
    sublabelEl.textContent = `→ ${formatResumeTime(snap.remaining_secs)}`;

    snoozeMinutes = Math.max(1, Number(snap.snooze_minutes) || 5);
    alternateSnoozeMinutes = snoozeMinutes === 10 ? 15 : 10;
    snoozeShortBtn.textContent = `+${snoozeMinutes}m`;
    snoozeLongBtn.textContent = `+${alternateSnoozeMinutes}m`;
    snoozeShortBtn.setAttribute("aria-label", `延后 ${snoozeMinutes} 分钟`);
    snoozeLongBtn.setAttribute("aria-label", `延后 ${alternateSnoozeMinutes} 分钟`);

    const locked = snap.strict_mode && !strictUnlocked;
    badgeIconEl.innerHTML = locked ? ICONS.lock : snap.strict_mode ? ICONS.unlock : ICONS.droplet;
    badgeTextEl.textContent = locked ? "严格" : snap.strict_mode ? "已解锁" : "休息";
    normalActionsEl.classList.toggle("hidden", locked);
    strictUnlockBtn.classList.toggle("hidden", !locked);
    renderShortcutHint(snap);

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

  async function init() {
    setInterval(rotateMindful, 8000);
    const resizeObserver = new ResizeObserver(positionFloatingActions);
    for (const element of [breakScreen, breakTop, breakCenter, breakBottom, floatingActions]) {
      resizeObserver.observe(element);
    }

    await listen("timer:tick", (event) => {
      if (event && event.payload) {
        renderSnapshot(event.payload);
      }
    });

    try {
      const [snap, cfg] = await Promise.all([invoke("get_state"), invoke("get_config")]);
      if (cfg && typeof cfg.break_minutes === "number") {
        previewBreakMinutes = cfg.break_minutes;
      }
      renderSnapshot(snap);
    } catch (err) {
      console.error("failed to hydrate break overlay:", err);
    }
  }

  init();
})();
