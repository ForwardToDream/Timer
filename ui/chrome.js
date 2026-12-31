(() => {
  // Disable default browser/WebView chrome behaviors so every surface feels native & bespoke.
  window.addEventListener("contextmenu", (e) => {
    e.preventDefault();
  });

  window.addEventListener(
    "wheel",
    (e) => {
      if (e.ctrlKey || e.metaKey) {
        e.preventDefault();
      }
    },
    { passive: false }
  );

  window.addEventListener("keydown", (e) => {
    const mod = e.ctrlKey || e.metaKey;
    if (
      (mod && ["+", "=", "-", "_", "0", "r", "R", "p", "P"].includes(e.key)) ||
      e.key === "F5"
    ) {
      e.preventDefault();
    }
  });

  window.addEventListener("dragstart", (e) => {
    e.preventDefault();
  });

  function mixChannel(a, b, w) {
    return Math.round(a * (1 - w) + b * w);
  }

  function mixRgb(base, tint, weight) {
    return [
      mixChannel(base[0], tint[0], weight),
      mixChannel(base[1], tint[1], weight),
      mixChannel(base[2], tint[2], weight),
    ];
  }

  function rgbStr(c) {
    return `rgb(${c[0]}, ${c[1]}, ${c[2]})`;
  }

  function rgbaStr(c, a) {
    return `rgba(${c[0]}, ${c[1]}, ${c[2]}, ${a})`;
  }

  function circadianTintRgb() {
    const now = new Date();
    const hour = now.getHours() + now.getMinutes() / 60;
    if (hour >= 5.0 && hour < 9.0) return [196, 224, 212]; // Dawn cool celadon
    if (hour >= 9.0 && hour < 16.5) return [242, 232, 208]; // Day warm paper
    if (hour >= 16.5 && hour < 20.5) return [236, 204, 166]; // Dusk soft amber
    return [142, 186, 164]; // Night quiet pine
  }

  const MANAGED_VARS = [
    "--bg-window",
    "--bg-card",
    "--bg-popover",
    "--text-primary",
    "--accent",
    "--accent-soft",
    "--switch-on",
    "--glass-frosted",
    "--glass-pill-bg",
    "--glass-border",
    "--glass-shadow",
    "--orb-halo",
    "--orb-track",
    "--orb-arc-start",
    "--orb-arc-mid",
    "--orb-arc-end",
    "--orb-tip-fill",
    "--orb-glyph",
  ];

  /**
   * Compute eye-friendly, high-clarity frosted glass surfaces and internal
   * component colors adapted to the local desktop RGB behind the UI.
   */
  function applySurfaceTint(effectiveTheme, ambientRgb, adaptiveEnabled) {
    const root = document.documentElement.style;
    if (adaptiveEnabled === false) {
      for (const prop of MANAGED_VARS) root.removeProperty(prop);
      return;
    }

    const isDark = effectiveTheme === "dark";
    const hasDesktop = Array.isArray(ambientRgb) && ambientRgb.length === 3;
    const tint = hasDesktop ? ambientRgb : circadianTintRgb();
    const warmth = (tint[0] - tint[2]) / 255; // >0 warm, <0 cool

    // 1. Frosted surfaces blended gently toward local desktop color
    const baseWin = isDark ? [16, 18, 16] : [244, 241, 234];
    const baseCard = isDark ? [24, 27, 24] : [251, 250, 246];
    const basePop = isDark ? [30, 34, 30] : [252, 251, 247];

    const winW = hasDesktop ? (isDark ? 0.14 : 0.10) : (isDark ? 0.045 : 0.055);
    const cardW = hasDesktop ? (isDark ? 0.12 : 0.08) : (isDark ? 0.035 : 0.04);
    const glassW = hasDesktop ? (isDark ? 0.24 : 0.18) : 0.08;

    const winCol = mixRgb(baseWin, tint, winW);
    const cardCol = mixRgb(baseCard, tint, cardW);
    const popCol = mixRgb(basePop, tint, cardW);
    const frostCol = mixRgb(isDark ? [22, 26, 24] : [250, 248, 242], tint, glassW);

    root.setProperty("--bg-window", rgbStr(winCol));
    root.setProperty("--bg-card", rgbStr(cardCol));
    root.setProperty("--bg-popover", rgbStr(popCol));
    root.setProperty("--glass-frosted", rgbaStr(frostCol, isDark ? 0.64 : 0.68));
    root.setProperty("--glass-pill-bg", rgbStr(popCol));
    root.setProperty(
      "--glass-border",
      isDark
        ? rgbaStr(mixRgb([224, 236, 228], tint, 0.22), 0.16)
        : rgbaStr(mixRgb([38, 46, 40], tint, 0.18), 0.14)
    );
    root.setProperty(
      "--glass-shadow",
      isDark
        ? "0 5px 14px rgba(0, 0, 0, 0.42), 0 1px 3px rgba(0, 0, 0, 0.24), inset 0 1px 1px rgba(255, 255, 255, 0.12)"
        : "0 4px 12px rgba(28, 30, 24, 0.12), 0 1px 3px rgba(28, 30, 24, 0.06), inset 0 1px 1px rgba(255, 255, 255, 0.82)"
    );

    // 2. Harmonized, high-clarity internal component palette (accent, text, orb light ribbon)
    let palette;
    if (isDark) {
      if (warmth > 0.09) {
        palette = {
          text: "#f0ece2",
          accent: [164, 196, 134],
          arc: ["#7ca66c", "#bed898", "#efd092"],
          tip: "#f6f4e8",
          glyph: "rgba(232, 236, 206, 0.78)",
        };
      } else if (warmth < -0.05) {
        palette = {
          text: "#e8f0ec",
          accent: [112, 198, 160],
          arc: ["#4fa680", "#8ae0b8", "#d6e8c2"],
          tip: "#ecfcf4",
          glyph: "rgba(202, 238, 222, 0.76)",
        };
      } else {
        palette = {
          text: "#eceee8",
          accent: [107, 191, 142],
          arc: ["#4fa678", "#88ddb0", "#e6d29a"],
          tip: "#e8faf0",
          glyph: "rgba(196, 236, 212, 0.76)",
        };
      }
    } else if (warmth > 0.09) {
      palette = {
        text: "#261f18",
        accent: [122, 86, 46],
        arc: ["#74522e", "#b67e44", "#dfb876"],
        tip: "#fff9ef",
        glyph: "rgba(116, 78, 40, 0.78)",
      };
    } else if (warmth < -0.05) {
      palette = {
        text: "#1a2220",
        accent: [38, 102, 92],
        arc: ["#225d54", "#449284", "#88baa8"],
        tip: "#f7fcfb",
        glyph: "rgba(34, 96, 86, 0.76)",
      };
    } else {
      palette = {
        text: "#1d1e1b",
        accent: [45, 106, 79],
        arc: ["#2d6a4f", "#4e9d76", "#c69c56"],
        tip: "#ffffff",
        glyph: "rgba(45, 106, 79, 0.76)",
      };
    }

    root.setProperty("--text-primary", palette.text);
    root.setProperty("--accent", rgbStr(palette.accent));
    root.setProperty("--accent-soft", rgbaStr(palette.accent, isDark ? 0.15 : 0.11));
    root.setProperty("--switch-on", rgbStr(palette.accent));
    root.setProperty(
      "--orb-halo",
      `radial-gradient(circle, ${rgbaStr(palette.accent, isDark ? 0.24 : 0.18)} 0%, transparent 72%)`
    );
    root.setProperty(
      "--orb-track",
      isDark ? rgbaStr(palette.accent, 0.18) : rgbaStr(palette.accent, 0.14)
    );
    root.setProperty("--orb-arc-start", palette.arc[0]);
    root.setProperty("--orb-arc-mid", palette.arc[1]);
    root.setProperty("--orb-arc-end", palette.arc[2]);
    root.setProperty("--orb-tip-fill", palette.tip);
    root.setProperty("--orb-glyph", palette.glyph);
  }

  window.RestPulseTint = { applySurfaceTint };

  // Bespoke adaptive-tint hover tooltip replacing native WebView `title` tooltips.
  let tipEl = null;
  let tipTarget = null;
  let tipTimer = null;

  function ensureTipEl() {
    if (!tipEl && document.body) {
      tipEl = document.createElement("div");
      tipEl.className = "rp-tooltip";
      tipEl.setAttribute("role", "tooltip");
      document.body.appendChild(tipEl);
    }
    return tipEl;
  }

  function hideTip() {
    if (tipTimer) {
      clearTimeout(tipTimer);
      tipTimer = null;
    }
    tipTarget = null;
    if (tipEl) tipEl.classList.remove("visible");
  }

  function showTipFor(target) {
    if (!target || window.innerHeight < 64) return;
    const text = (target.dataset && target.dataset.tip ? target.dataset.tip : "").trim();
    if (!text) return;
    const el = ensureTipEl();
    if (!el) return;

    el.classList.remove("visible");
    el.textContent = text;
    const r = target.getBoundingClientRect();
    const tw = el.offsetWidth || 64;
    const th = el.offsetHeight || 24;
    const pad = 6;
    const gap = 7;

    let x = r.left + r.width / 2 - tw / 2;
    x = Math.max(pad, Math.min(window.innerWidth - tw - pad, x));

    let y = r.top - th - gap;
    if (y < pad) {
      y = Math.min(window.innerHeight - th - pad, r.bottom + gap);
    }

    el.style.left = `${Math.round(x)}px`;
    el.style.top = `${Math.round(y)}px`;
    void el.offsetWidth;
    el.classList.add("visible");
  }

  document.addEventListener("pointerover", (e) => {
    const candidate = e.target && e.target.closest ? e.target.closest("[data-tip]") : null;
    if (candidate === tipTarget) return;
    hideTip();
    if (!candidate) return;
    tipTarget = candidate;
    tipTimer = setTimeout(() => {
      if (tipTarget === candidate && document.contains(candidate)) {
        showTipFor(candidate);
      }
    }, 280);
  });

  document.addEventListener("pointerout", (e) => {
    if (!tipTarget) return;
    const next = e.relatedTarget && e.relatedTarget.closest ? e.relatedTarget.closest("[data-tip]") : null;
    if (next !== tipTarget) hideTip();
  });

  window.addEventListener("pointerdown", hideTip, true);
  window.addEventListener("keydown", hideTip, true);
  window.addEventListener("blur", hideTip);
  window.addEventListener("scroll", hideTip, true);

  window.RestPulseTooltip = { show: showTipFor, hide: hideTip };
})();
