(() => {
  const isMac = /mac/i.test(navigator.platform || navigator.userAgent);
  const EMERGENCY_CAPS = isMac ? ["⌃", "⇧", "⌥", "E"] : ["Ctrl", "Shift", "Alt", "E"];

  const ICONS = {
    droplet: '<path d="M12 2.69l5.66 5.66a8 8 0 1 1-11.31 0z"/>',
    eye: '<path d="M2 12s3-7 10-7 10 7 10 7-3 7-10 7-10-7-10-7Z"/><circle cx="12" cy="12" r="2.8"/>',
    pause: '<rect x="6" y="4" width="4" height="16" rx="1"/><rect x="14" y="4" width="4" height="16" rx="1"/>',
    play: '<polygon points="6 4 20 12 6 20 6 4"/>',
    lock: '<rect width="18" height="11" x="3" y="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/>',
    unlock: '<rect width="18" height="11" x="3" y="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 9.9-1"/>',
    checkSvg:
      '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="20 6 9 17 4 12"/></svg>',
    closeSvg:
      '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>',
    skipSvg:
      '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="5 4 15 12 5 20 5 4"/><line x1="19" y1="5" x2="19" y2="19"/></svg>',
    holdSvg:
      '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><circle cx="12" cy="12" r="3" fill="currentColor"/></svg>',
  };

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

  function clamp(val, min, max, fallback) {
    const n = parseInt(val, 10);
    if (Number.isNaN(n)) return fallback;
    return Math.min(max, Math.max(min, n));
  }

  /** Asymmetric 4s inhale / 6s exhale HRV parasympathetic resonance curve (0..1). */
  function computeBreath(sec, period = 10.0, inhaleFraction = 0.4) {
    const u = (sec % period) / period;
    if (u < inhaleFraction) {
      return 0.5 - 0.5 * Math.cos((u / inhaleFraction) * Math.PI);
    }
    return 0.5 + 0.5 * Math.cos(((u - inhaleFraction) / (1 - inhaleFraction)) * Math.PI);
  }

  function renderKeycaps(keys) {
    return `<span class="kbd-group">${keys
      .map((k) => `<kbd class="kbd-cap">${k}</kbd>`)
      .join("")}</span>`;
  }

  /**
   * Resolve and apply authoritative light/dark theme tokens + optional desktop tint.
   * Returns the effective theme ("light" | "dark").
   */
  function applyEffectiveTheme({
    theme,
    resolvedTheme,
    ambientRgb,
    ambientLuminance,
    adaptiveEnabled,
    preferNightDark = false,
  }) {
    const mode = theme || "auto";
    document.documentElement.setAttribute("data-theme", mode);

    let effective = resolvedTheme;
    if (mode === "dark" || mode === "light") {
      effective = mode;
    } else if (
      typeof ambientLuminance === "number" &&
      (resolvedTheme === "dark" || resolvedTheme === "light")
    ) {
      effective = resolvedTheme;
    } else if (preferNightDark && window.RestPulseZen?.getCircadianPhase?.() === "night") {
      effective = "dark";
    } else if (!effective) {
      effective = window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
    }

    document.documentElement.setAttribute("data-effective-theme", effective);
    if (ambientRgb !== undefined || adaptiveEnabled !== undefined) {
      window.RestPulseTint?.applySurfaceTint?.(effective, ambientRgb, adaptiveEnabled);
    }
    return effective;
  }

  window.RestPulseShared = {
    isMac,
    EMERGENCY_CAPS,
    ICONS,
    pad,
    formatMMSS,
    formatResumeTime,
    clamp,
    computeBreath,
    renderKeycaps,
    applyEffectiveTheme,
  };
})();
