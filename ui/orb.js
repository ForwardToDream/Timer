(() => {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;
  const I18n = window.RestPulseI18n;
  const Render = window.RestPulseRender;
  const { applyEffectiveTheme, computeBreath, ICONS } = window.RestPulseShared;

  const RADIUS = 34;
  const CIRCUMFERENCE = 2 * Math.PI * RADIUS;
  const BREATH_PERIOD = 10.0; // 4s inhale / 6s exhale HRV resonance
  const MICRO_TOTAL_SECS = 20;
  const ORB_FPS = 30;

  const orbHalo = document.getElementById("orbHalo");
  const orbArc = document.getElementById("orbArc");
  const orbArcGlow = document.getElementById("orbArcGlow");
  const orbTip = document.getElementById("orbTip");
  const orbTipGlow = document.getElementById("orbTipGlow");
  const orbGlyph = document.getElementById("orbGlyph");
  const orbGlyphIcon = document.getElementById("orbGlyphIcon");
  const orbNoteBtn = document.getElementById("orbNoteBtn");
  const orbNoteDot = document.getElementById("orbNoteDot");

  orbArc.style.strokeDasharray = `${CIRCUMFERENCE}`;
  orbArcGlow.style.strokeDasharray = `${CIRCUMFERENCE}`;

  const dirty = Render.createDirtyCache();
  let activeLocale = "";
  let targetRatio = 1.0;
  let smoothRatio = 1.0;
  let lastSnapTs = performance.now();
  let totalWindowSecs = 60;
  let currentMode = "prebreak";
  let elapsed = 0;

  function renderRatio(ratio) {
    const clamped = Math.min(1, Math.max(0, ratio));
    const offset = CIRCUMFERENCE * (1 - clamped);
    orbArc.style.strokeDashoffset = offset.toFixed(2);
    orbArcGlow.style.strokeDashoffset = offset.toFixed(2);

    const visible = clamped > 0.005;
    orbTip.style.opacity = visible ? "1" : "0";
    orbTipGlow.style.opacity = visible ? "1" : "0";
    if (visible) {
      const angle = clamped * Math.PI * 2;
      const x = (40 + RADIUS * Math.cos(angle)).toFixed(2);
      const y = (40 + RADIUS * Math.sin(angle)).toFixed(2);
      orbTip.setAttribute("cx", x);
      orbTip.setAttribute("cy", y);
      orbTipGlow.setAttribute("cx", x);
      orbTipGlow.setAttribute("cy", y);
    }
  }

  function applySnapshot(snap) {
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

    const microSecs = Math.max(0, Number(snap.micro_break_remaining_secs) || 0);
    const isMicro = snap.phase === "working" && microSecs > 0;
    currentMode = isMicro ? "micro" : "prebreak";
    if (dirty.changed("mode", currentMode)) {
      orbGlyphIcon.innerHTML = isMicro ? ICONS.eye : ICONS.droplet;
      document.documentElement.setAttribute("data-orb-mode", currentMode);
      if (orbNoteBtn) {
        orbNoteBtn.classList.toggle("hidden", isMicro);
      }
    }
    if (I18n && snap.locale && dirty.changed("locale", I18n.resolve(snap.locale))) {
      activeLocale = I18n.applyDOM(snap.locale);
    }

    const hasNote = Boolean(snap.has_note);
    if (orbNoteBtn && dirty.changed("hasNote", hasNote)) {
      orbNoteBtn.classList.toggle("has-note", hasNote);
      if (orbNoteDot) orbNoteDot.classList.toggle("hidden", !hasNote);
    }
    const noteOpen = Boolean(snap.note_open);
    if (orbNoteBtn && dirty.changed("noteOpen", noteOpen)) {
      orbNoteBtn.classList.toggle("active", noteOpen);
      orbNoteBtn.setAttribute("aria-pressed", noteOpen ? "true" : "false");
    }

    if (isMicro) {
      totalWindowSecs = MICRO_TOTAL_SECS;
      targetRatio = Math.min(1, Math.max(0, microSecs / MICRO_TOTAL_SECS));
    } else {
      const lead = Math.max(10, Number(snap.pre_break_notify_secs) || 60);
      totalWindowSecs = lead;
      targetRatio = Math.min(1, Math.max(0, snap.remaining_secs / lead));
    }

    lastSnapTs = performance.now();
    if (Math.abs(smoothRatio - targetRatio) > 0.12 || frameLoop.isReducedMotion()) {
      smoothRatio = targetRatio;
      renderRatio(smoothRatio);
    }
  }

  const frameLoop = Render.createFrameLoop({
    getFps: () => ORB_FPS,
    onFrame: (dt, ts) => {
      elapsed += dt;

      // Smooth continuous liquid glide between 1-second timer ticks
      const sinceSnap = Math.min(1.1, (ts - lastSnapTs) / 1000);
      const predicted = Math.max(0, targetRatio - sinceSnap / Math.max(1, totalWindowSecs));
      smoothRatio += (predicted - smoothRatio) * Math.min(1, dt * 8);
      renderRatio(smoothRatio);

      // 4s inhale / 6s exhale subtle ambient halo & glyph breath
      const breath = computeBreath(elapsed, BREATH_PERIOD);

      orbHalo.style.transform = `scale(${(0.92 + breath * 0.16).toFixed(3)})`;
      orbHalo.style.opacity = (0.52 + breath * 0.46).toFixed(3);
      orbGlyph.style.opacity = (0.64 + breath * 0.30).toFixed(3);
    },
    onStatic: () => renderRatio(smoothRatio),
  });

  if (orbNoteBtn) {
    orbNoteBtn.addEventListener("click", () => {
      invoke("toggle_note", { holdBreak: true }).catch((err) => {
        console.error("toggle_note failed:", err);
      });
    });
  }

  async function init() {
    await listen("timer:tick", async (event) => {
      if (event && event.payload) {
        if (I18n && I18n.resolve(event.payload.locale) !== activeLocale) {
          await I18n.load(event.payload.locale);
        }
        applySnapshot(event.payload);
      }
    });

    try {
      const snap = await invoke("get_state");
      if (I18n) {
        await I18n.load(snap.locale || "auto");
      }
      applySnapshot(snap);
    } catch (err) {
      console.error("failed to hydrate ambient orb:", err);
    }
    frameLoop.start();
  }

  init();
})();
