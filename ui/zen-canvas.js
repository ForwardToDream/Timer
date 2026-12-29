(() => {
  const canvas = document.getElementById("zenCanvas");
  if (!canvas) return;
  const ctx = canvas.getContext("2d");
  if (!ctx) return;

  const TAU = Math.PI * 2;
  // 4s inhale + 6s exhale = 10s (0.1 Hz HRV parasympathetic resonance rhythm)
  const BREATH_PERIOD = 10.0;
  const INHALE_FRACTION = 0.4;
  const ENTRANCE_DUR = 1.05;

  // Soft atmospheric light/shadow needs no native 1080p/4K rasterization:
  // capping the backing buffer to 640x360 and letting the compositor bilinearly
  // upscale cuts fill-rate by 9x-16x while making dappled light even smoother.
  const MAX_BUF_W = 640;
  const MAX_BUF_H = 360;
  const STEADY_FRAME_MS = 1000 / 24;
  const PULSE_FRAME_MS = 1000 / 36;

  const reducedMotionQuery = window.matchMedia("(prefers-reduced-motion: reduce)");
  const darkSchemeQuery = window.matchMedia("(prefers-color-scheme: dark)");

  let width = 0;
  let height = 0;
  let bufW = 1;
  let bufH = 1;
  let rafId = null;
  let lastRenderTs = 0;
  let elapsed = 2.0;
  let entranceState = "waiting"; // "waiting" | "running" | "done"
  let entranceStartTs = 0;
  let entranceCallback = null;

  const breathGuideHalo = document.getElementById("breathGuideHalo");
  const breathGuideTrack = document.getElementById("breathGuideTrack");
  const breathGuideGlow = document.getElementById("breathGuideGlow");
  const breathGuideOrb = document.getElementById("breathGuideOrb");
  let breathGuideEnabled = false;

  let themeMode = "auto";
  let osResolvedTheme = null; // "light" | "dark" from Rust theme.rs
  let circadianOverride = null; // optional override for deterministic tests
  let cachedCircadian = "day";
  let lastCircadianCheckMs = 0;
  let lastDomCircadian = "";

  const dialCenter = { x: 0, y: 0, radius: 130 };
  const pointerTarget = { x: 0, y: 0 };
  const pointerSmooth = { x: 0, y: 0 };
  const pulses = [];

  // Offscreen procedural washi paper grain (baked once into static baseLayer)
  const grainCanvas = document.createElement("canvas");
  grainCanvas.width = 128;
  grainCanvas.height = 128;
  const grainCtx = grainCanvas.getContext("2d");
  let grainLight = null;
  let grainDark = null;

  // Pre-baked static layers & reusable gradient sprites (0 gradient allocations/frame)
  const baseLayer = document.createElement("canvas");
  const baseCtx = baseLayer.getContext("2d", { alpha: false });
  const beamSprite = document.createElement("canvas");
  beamSprite.width = 64;
  beamSprite.height = 1;
  const beamCtx = beamSprite.getContext("2d");
  const shadowSprite = document.createElement("canvas");
  shadowSprite.width = 64;
  shadowSprite.height = 64;
  const shadowCtx = shadowSprite.getContext("2d");
  const clearingSprite = document.createElement("canvas");
  clearingSprite.width = 96;
  clearingSprite.height = 96;
  const clearingCtx = clearingSprite.getContext("2d");
  const moteSprite = document.createElement("canvas");
  moteSprite.width = 16;
  moteSprite.height = 16;
  const moteCtx = moteSprite.getContext("2d");
  let bakedKey = "";

  function buildGrain() {
    if (!grainCtx) return;
    const img = grainCtx.createImageData(128, 128);
    for (let i = 0; i < img.data.length; i += 4) {
      const v = Math.floor(Math.random() * 255);
      img.data[i] = v;
      img.data[i + 1] = v;
      img.data[i + 2] = v;
      img.data[i + 3] = 9;
    }
    grainCtx.putImageData(img, 0, 0);
    grainLight = baseCtx ? baseCtx.createPattern(grainCanvas, "repeat") : null;

    for (let i = 0; i < img.data.length; i += 4) {
      img.data[i + 3] = 7;
    }
    grainCtx.putImageData(img, 0, 0);
    grainDark = baseCtx ? baseCtx.createPattern(grainCanvas, "repeat") : null;
  }

  function getCircadianPhase(force = false) {
    if (circadianOverride) return circadianOverride;
    const nowMs = performance.now();
    if (!force && lastCircadianCheckMs > 0 && nowMs - lastCircadianCheckMs < 30_000) {
      return cachedCircadian;
    }
    lastCircadianCheckMs = nowMs;
    const now = new Date();
    const hour = now.getHours() + now.getMinutes() / 60;
    if (hour >= 5.0 && hour < 9.0) cachedCircadian = "dawn";
    else if (hour >= 9.0 && hour < 16.5) cachedCircadian = "day";
    else if (hour >= 16.5 && hour < 20.5) cachedCircadian = "dusk";
    else cachedCircadian = "night";
    return cachedCircadian;
  }

  function isDarkActive(circadian) {
    const mode = themeMode || document.documentElement.getAttribute("data-theme") || "auto";
    if (mode === "dark") return true;
    if (mode === "light") return false;
    // Auto mode: prefer dark when OS prefers dark OR during late night (20:30-05:00)
    if (circadian === "night") return true;
    if (osResolvedTheme === "dark") return true;
    if (osResolvedTheme === "light") return false;
    return darkSchemeQuery.matches;
  }

  // Circadian-aware eye-friendly Komorebi palettes (4 time-of-day moods x Light/Dark)
  const LIGHT_PALETTES = {
    dawn: {
      dark: false,
      bgTop: "#eef3ee",
      bgMid: "#e8efe9",
      bgBot: "#e0e9e3",
      beamRgb: "242, 253, 246",
      beamPeak: 0.44,
      shadowCore: "62, 96, 84",
      shadowEdge: "102, 132, 120",
      shadowMul: 0.115,
      clearingInner: "rgba(248, 254, 250, 0.72)",
      clearingMid: "rgba(226, 242, 234, 0.24)",
      clearingOuter: "rgba(226, 242, 234, 0)",
      moteRgb: "112, 168, 144",
      moteMaxAlpha: 0.34,
      pulseRgb: "48, 110, 88",
      pulseAlpha: 0.18,
    },
    day: {
      dark: false,
      bgTop: "#f6f2e8",
      bgMid: "#f1ece0",
      bgBot: "#e9e3d5",
      beamRgb: "255, 250, 232",
      beamPeak: 0.42,
      shadowCore: "74, 102, 86",
      shadowEdge: "112, 136, 120",
      shadowMul: 0.125,
      clearingInner: "rgba(255, 252, 240, 0.74)",
      clearingMid: "rgba(252, 246, 224, 0.26)",
      clearingOuter: "rgba(252, 246, 224, 0)",
      moteRgb: "194, 162, 98",
      moteMaxAlpha: 0.36,
      pulseRgb: "52, 112, 84",
      pulseAlpha: 0.18,
    },
    dusk: {
      dark: false,
      bgTop: "#f3eadc",
      bgMid: "#ede1cf",
      bgBot: "#e3d5c0",
      beamRgb: "255, 236, 200",
      beamPeak: 0.44,
      shadowCore: "104, 86, 68",
      shadowEdge: "136, 116, 94",
      shadowMul: 0.12,
      clearingInner: "rgba(255, 245, 226, 0.72)",
      clearingMid: "rgba(246, 225, 190, 0.24)",
      clearingOuter: "rgba(246, 225, 190, 0)",
      moteRgb: "196, 140, 78",
      moteMaxAlpha: 0.35,
      pulseRgb: "118, 94, 62",
      pulseAlpha: 0.18,
    },
    night: {
      dark: false,
      bgTop: "#ece6da",
      bgMid: "#e5dfd2",
      bgBot: "#dcd5c6",
      beamRgb: "248, 240, 220",
      beamPeak: 0.32,
      shadowCore: "82, 92, 82",
      shadowEdge: "114, 122, 112",
      shadowMul: 0.12,
      clearingInner: "rgba(250, 245, 232, 0.62)",
      clearingMid: "rgba(238, 232, 214, 0.20)",
      clearingOuter: "rgba(238, 232, 214, 0)",
      moteRgb: "176, 154, 108",
      moteMaxAlpha: 0.30,
      pulseRgb: "64, 102, 82",
      pulseAlpha: 0.16,
    },
  };

  const DARK_PALETTES = {
    dawn: {
      dark: true,
      bgTop: "#101a18",
      bgMid: "#0c1412",
      bgBot: "#080e0d",
      beamRgb: "148, 222, 200",
      beamPeak: 0.065,
      shadowCore: "3, 8, 7",
      shadowEdge: "7, 14, 13",
      shadowMul: 0.34,
      clearingInner: "rgba(132, 214, 186, 0.12)",
      clearingMid: "rgba(82, 158, 136, 0.045)",
      clearingOuter: "rgba(82, 158, 136, 0)",
      moteRgb: "204, 242, 230",
      moteMaxAlpha: 0.32,
      pulseRgb: "136, 216, 190",
      pulseAlpha: 0.20,
    },
    day: {
      dark: true,
      bgTop: "#111814",
      bgMid: "#0d1310",
      bgBot: "#090d0b",
      beamRgb: "148, 214, 178",
      beamPeak: 0.068,
      shadowCore: "4, 8, 6",
      shadowEdge: "7, 13, 10",
      shadowMul: 0.34,
      clearingInner: "rgba(132, 212, 168, 0.125)",
      clearingMid: "rgba(86, 158, 122, 0.048)",
      clearingOuter: "rgba(86, 158, 122, 0)",
      moteRgb: "208, 242, 222",
      moteMaxAlpha: 0.34,
      pulseRgb: "142, 218, 176",
      pulseAlpha: 0.22,
    },
    dusk: {
      dark: true,
      bgTop: "#161410",
      bgMid: "#11100d",
      bgBot: "#0b0a08",
      beamRgb: "214, 186, 142",
      beamPeak: 0.062,
      shadowCore: "6, 5, 4",
      shadowEdge: "12, 10, 8",
      shadowMul: 0.36,
      clearingInner: "rgba(210, 182, 138, 0.11)",
      clearingMid: "rgba(150, 126, 92, 0.042)",
      clearingOuter: "rgba(150, 126, 92, 0)",
      moteRgb: "234, 210, 168",
      moteMaxAlpha: 0.32,
      pulseRgb: "184, 196, 156",
      pulseAlpha: 0.20,
    },
    night: {
      dark: true,
      bgTop: "#0c120f",
      bgMid: "#090e0b",
      bgBot: "#060907",
      beamRgb: "146, 200, 168",
      beamPeak: 0.052,
      shadowCore: "2, 5, 4",
      shadowEdge: "5, 9, 7",
      shadowMul: 0.36,
      clearingInner: "rgba(122, 188, 150, 0.095)",
      clearingMid: "rgba(74, 136, 104, 0.038)",
      clearingOuter: "rgba(74, 136, 104, 0)",
      moteRgb: "208, 226, 198",
      moteMaxAlpha: 0.28,
      pulseRgb: "128, 198, 160",
      pulseAlpha: 0.18,
    },
  };

  function getPalette() {
    const circadian = getCircadianPhase();
    const dark = isDarkActive(circadian);
    if (circadian !== lastDomCircadian) {
      lastDomCircadian = circadian;
      document.documentElement.setAttribute("data-circadian", circadian);
    }
    const pal = dark ? DARK_PALETTES[circadian] : LIGHT_PALETTES[circadian];
    ensureBakedSprites(circadian, pal);
    return pal;
  }

  function ensureBakedSprites(circadian, pal) {
    const key = `${circadian}|${pal.dark ? 1 : 0}|${bufW}x${bufH}`;
    if (key === bakedKey) return;
    bakedKey = key;

    // 1. Pre-bake static base wash + washi paper grain once per resize/palette
    if (baseCtx) {
      baseLayer.width = bufW;
      baseLayer.height = bufH;
      const bg = baseCtx.createLinearGradient(0, 0, bufW, bufH);
      bg.addColorStop(0, pal.bgTop);
      bg.addColorStop(0.55, pal.bgMid);
      bg.addColorStop(1, pal.bgBot);
      baseCtx.fillStyle = bg;
      baseCtx.fillRect(0, 0, bufW, bufH);
      const pattern = pal.dark ? grainDark : grainLight;
      if (pattern) {
        baseCtx.fillStyle = pattern;
        baseCtx.fillRect(0, 0, bufW, bufH);
      }
    }

    // 2. Pre-bake 64x1 light shaft strip (drawn with globalAlpha per shaft)
    if (beamCtx) {
      beamCtx.clearRect(0, 0, 64, 1);
      const g = beamCtx.createLinearGradient(0, 0, 64, 0);
      g.addColorStop(0, `rgba(${pal.beamRgb}, 0)`);
      g.addColorStop(0.5, `rgba(${pal.beamRgb}, 1)`);
      g.addColorStop(1, `rgba(${pal.beamRgb}, 0)`);
      beamCtx.fillStyle = g;
      beamCtx.fillRect(0, 0, 64, 1);
    }

    // 3. Pre-bake 64x64 canopy shadow blob sprite (drawn with globalAlpha per blob)
    if (shadowCtx) {
      shadowCtx.clearRect(0, 0, 64, 64);
      const sg = shadowCtx.createRadialGradient(32, 32, 2.5, 32, 32, 32);
      sg.addColorStop(0, `rgba(${pal.shadowCore}, 1)`);
      sg.addColorStop(0.58, `rgba(${pal.shadowEdge}, 0.42)`);
      sg.addColorStop(1, `rgba(${pal.shadowEdge}, 0)`);
      shadowCtx.fillStyle = sg;
      shadowCtx.fillRect(0, 0, 64, 64);
    }

    // 4. Pre-bake 96x96 calm sunlit/moonlit clearing sprite
    if (clearingCtx) {
      clearingCtx.clearRect(0, 0, 96, 96);
      const cg = clearingCtx.createRadialGradient(48, 48, 5, 48, 48, 48);
      cg.addColorStop(0, pal.clearingInner);
      cg.addColorStop(0.58, pal.clearingMid);
      cg.addColorStop(1, pal.clearingOuter);
      clearingCtx.fillStyle = cg;
      clearingCtx.fillRect(0, 0, 96, 96);
    }

    // 5. Pre-bake 16x16 dust mote glow sprite
    if (moteCtx) {
      moteCtx.clearRect(0, 0, 16, 16);
      const mg = moteCtx.createRadialGradient(8, 8, 0, 8, 8, 8);
      mg.addColorStop(0, `rgba(${pal.moteRgb}, 1)`);
      mg.addColorStop(0.5, `rgba(${pal.moteRgb}, 0.35)`);
      mg.addColorStop(1, `rgba(${pal.moteRgb}, 0)`);
      moteCtx.fillStyle = mg;
      moteCtx.fillRect(0, 0, 16, 16);
    }
  }

  // Asymmetric 4s inhale / 6s exhale HRV resonance wave (0..1) via shared helper
  function computeBreath(sec) {
    return window.RestPulseShared.computeBreath(sec, BREATH_PERIOD, INHALE_FRACTION);
  }

  const beamSpecs = [
    { u: 0.14, w: 0.13, speed: 0.17, phase: 0.4, mul: 0.82 },
    { u: 0.36, w: 0.16, speed: 0.13, phase: 1.9, mul: 1.0 },
    { u: 0.56, w: 0.14, speed: 0.19, phase: 3.3, mul: 0.92 },
    { u: 0.78, w: 0.15, speed: 0.15, phase: 4.8, mul: 0.78 },
  ];

  const canopyBlobs = [
    { bx: 0.08, by: 0.12, rx: 0.22, ry: 0.11, angle: -0.48, phase: 0.3, speed: 0.28, swayX: 22, swayY: 12, depth: 0.92 },
    { bx: 0.22, by: 0.06, rx: 0.18, ry: 0.09, angle: -0.36, phase: 1.7, speed: 0.34, swayX: 18, swayY: 10, depth: 0.78 },
    { bx: 0.04, by: 0.34, rx: 0.19, ry: 0.09, angle: -0.58, phase: 2.9, speed: 0.24, swayX: 16, swayY: 14, depth: 0.84 },
    { bx: 0.18, by: 0.26, rx: 0.15, ry: 0.075, angle: -0.42, phase: 4.1, speed: 0.31, swayX: 20, swayY: 11, depth: 0.62 },
    { bx: 0.88, by: 0.11, rx: 0.23, ry: 0.11, angle: -0.52, phase: 0.9, speed: 0.26, swayX: 24, swayY: 12, depth: 0.90 },
    { bx: 0.75, by: 0.07, rx: 0.16, ry: 0.08, angle: -0.40, phase: 2.3, speed: 0.33, swayX: 18, swayY: 10, depth: 0.72 },
    { bx: 0.94, by: 0.32, rx: 0.19, ry: 0.095, angle: -0.60, phase: 3.6, speed: 0.27, swayX: 20, swayY: 13, depth: 0.80 },
    { bx: 0.82, by: 0.27, rx: 0.14, ry: 0.07, angle: -0.44, phase: 5.0, speed: 0.35, swayX: 16, swayY: 10, depth: 0.58 },
    { bx: 0.10, by: 0.84, rx: 0.24, ry: 0.11, angle: -0.46, phase: 1.2, speed: 0.22, swayX: 18, swayY: 11, depth: 0.86 },
    { bx: 0.26, by: 0.91, rx: 0.18, ry: 0.085, angle: -0.34, phase: 3.1, speed: 0.29, swayX: 16, swayY: 9, depth: 0.68 },
    { bx: 0.06, by: 0.62, rx: 0.16, ry: 0.08, angle: -0.54, phase: 4.7, speed: 0.25, swayX: 15, swayY: 12, depth: 0.64 },
    { bx: 0.89, by: 0.86, rx: 0.24, ry: 0.115, angle: -0.50, phase: 2.0, speed: 0.23, swayX: 20, swayY: 11, depth: 0.88 },
    { bx: 0.73, by: 0.92, rx: 0.17, ry: 0.085, angle: -0.38, phase: 5.4, speed: 0.30, swayX: 16, swayY: 9, depth: 0.66 },
    { bx: 0.93, by: 0.64, rx: 0.16, ry: 0.08, angle: -0.56, phase: 0.6, speed: 0.26, swayX: 15, swayY: 11, depth: 0.62 },
    { bx: 0.35, by: 0.16, rx: 0.14, ry: 0.065, angle: -0.45, phase: 3.9, speed: 0.32, swayX: 18, swayY: 9, depth: 0.44 },
    { bx: 0.65, by: 0.82, rx: 0.15, ry: 0.07, angle: -0.43, phase: 1.5, speed: 0.28, swayX: 17, swayY: 9, depth: 0.46 },
  ];

  const motes = [];

  function rand(min, max) {
    return min + Math.random() * (max - min);
  }

  function seedMotes() {
    motes.length = 0;
    const count = Math.min(22, Math.max(12, Math.floor((width * height) / 55000)));
    for (let i = 0; i < count; i++) {
      motes.push({
        x: rand(0.06, 0.94),
        y: rand(0.08, 0.92),
        r: rand(1.2, 2.5),
        vx: rand(-0.0035, 0.006),
        vy: rand(-0.009, -0.0035),
        phase: rand(0, TAU),
        freq: rand(0.48, 0.95),
      });
    }
  }

  function syncDialCenter() {
    const ring = document.querySelector(".ring-wrapper");
    if (ring) {
      const rect = ring.getBoundingClientRect();
      if (rect.width > 0 && rect.height > 0) {
        dialCenter.x = rect.left + rect.width / 2;
        dialCenter.y = rect.top + rect.height / 2;
        dialCenter.radius = rect.width / 2;
        return;
      }
    }
    dialCenter.x = width * 0.5;
    dialCenter.y = height * 0.44;
    dialCenter.radius = 130;
  }

  function resize() {
    width = Math.max(1, window.innerWidth);
    height = Math.max(1, window.innerHeight);
    const scale = Math.min(1, MAX_BUF_W / width, MAX_BUF_H / height);
    bufW = Math.max(1, Math.round(width * scale));
    bufH = Math.max(1, Math.round(height * scale));
    canvas.width = bufW;
    canvas.height = bufH;
    ctx.setTransform(bufW / width, 0, 0, bufH / height, 0, 0);
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = "low";
    bakedKey = "";
    syncDialCenter();
    if (motes.length === 0) seedMotes();
    // Immediately repaint after canvas buffer reallocation to eliminate 1-frame blank tear.
    renderFrame(0);
  }

  function setBreathGuide(enabled) {
    breathGuideEnabled = Boolean(enabled);
    for (const el of [breathGuideHalo, breathGuideTrack, breathGuideGlow, breathGuideOrb]) {
      if (el) el.classList.toggle("hidden", !breathGuideEnabled);
    }
    if (breathGuideEnabled && reducedMotionQuery.matches) {
      updateBreathGuideVisual(0.5, 0.25);
    }
  }

  function updateBreathGuideVisual(breath, cycleFraction) {
    if (!breathGuideEnabled) return;
    if (breathGuideHalo) {
      const scale = 0.84 + breath * 0.34;
      breathGuideHalo.style.transform = `scale(${scale.toFixed(3)})`;
    }
    if (breathGuideOrb && breathGuideGlow) {
      const angle = cycleFraction * TAU;
      const ox = (130 + 102 * Math.cos(angle)).toFixed(2);
      const oy = (130 + 102 * Math.sin(angle)).toFixed(2);
      breathGuideOrb.setAttribute("cx", ox);
      breathGuideOrb.setAttribute("cy", oy);
      breathGuideGlow.setAttribute("cx", ox);
      breathGuideGlow.setAttribute("cy", oy);
    }
  }

  function setContext(opts) {
    if (!opts) return;
    if (opts.theme) themeMode = opts.theme;
    if (opts.resolvedTheme) osResolvedTheme = opts.resolvedTheme;
    if (opts.circadian !== undefined) circadianOverride = opts.circadian;
    const circadian = getCircadianPhase(true);
    const dark = isDarkActive(circadian);
    document.documentElement.setAttribute("data-effective-theme", dark ? "dark" : "light");
    bakedKey = "";
    if (reducedMotionQuery.matches) renderFrame(0);
  }

  function triggerPulse(x, y) {
    const cx = x != null ? x : dialCenter.x;
    const cy = y != null ? y : dialCenter.y;
    const fromCenter = x == null;
    pulses.push({
      x: cx,
      y: cy,
      age: 0,
      duration: fromCenter ? 4.4 : 3.2,
      startR: fromCenter ? dialCenter.radius * 0.96 : 10,
      endR: fromCenter ? Math.min(width, height) * 0.44 : 135,
    });
    if (pulses.length > 6) pulses.shift();
    if (reducedMotionQuery.matches) renderFrame(0);
  }

  function startEntrance(onComplete) {
    if (entranceState !== "waiting") return;
    if (reducedMotionQuery.matches) {
      entranceState = "done";
      syncDialCenter();
      renderFrame(0);
      if (onComplete) onComplete();
      return;
    }
    entranceState = "running";
    entranceStartTs = performance.now();
    entranceCallback = onComplete || null;
    syncDialCenter();
    renderFrame(0);
    start();
  }

  function renderFrame(dt) {
    if (entranceState === "waiting") {
      ctx.clearRect(0, 0, width, height);
      return;
    }

    elapsed += dt;
    let entranceT = 1.0;
    let completedNow = false;
    if (entranceState === "running") {
      entranceT = Math.min(1.0, Math.max(0.0, (performance.now() - entranceStartTs) / (ENTRANCE_DUR * 1000)));
      if (entranceT >= 1.0) {
        entranceState = "done";
        completedNow = true;
      }
    }

    const ease = 1 - Math.exp(-dt * 3.0);
    pointerSmooth.x += (pointerTarget.x - pointerSmooth.x) * ease;
    pointerSmooth.y += (pointerTarget.y - pointerSmooth.y) * ease;

    const breath = computeBreath(elapsed);
    const cycleFraction = (elapsed % BREATH_PERIOD) / BREATH_PERIOD;
    updateBreathGuideVisual(breath, cycleFraction);
    const pal = getPalette();

    // 1. Pre-baked base washi / forest-slate wash + paper grain (1 blit, 0 gradients)
    ctx.globalAlpha = 1;
    ctx.globalCompositeOperation = "copy";
    ctx.drawImage(baseLayer, 0, 0, width, height);
    ctx.globalCompositeOperation = "source-over";

    // 2. Soft diagonal shafts synced to 4s inhale / 6s exhale HRV resonance
    const beamShift = pointerSmooth.x * 34;
    const beamH = height * 1.85;
    for (let i = 0; i < beamSpecs.length; i++) {
      const b = beamSpecs[i];
      const bx =
        width * b.u +
        Math.sin(elapsed * b.speed + b.phase) * 26 +
        beamShift * (0.45 + i * 0.15);
      const bw = Math.max(95, width * b.w) + breath * 22;

      ctx.save();
      ctx.translate(bx, -height * 0.14);
      ctx.rotate(0.42);
      ctx.globalAlpha = pal.beamPeak * b.mul * (0.82 + breath * 0.18);
      ctx.drawImage(beamSprite, 0, 0, bw, beamH);
      ctx.restore();
    }

    // 3. Soft dappled canopy penumbra shadows via pre-baked 64x64 sprite blits
    const wind = Math.sin(elapsed * 0.42) * 0.75 + Math.sin(elapsed * 0.96 + 0.9) * 0.25;
    const pShiftX = pointerSmooth.x * -30;
    const pShiftY = pointerSmooth.y * -18;
    const refDim = Math.max(width, height * 1.25);
    const invGuardW = 1 / (width * 0.34);
    const invGuardH = 1 / (height * 0.40);

    for (let i = 0; i < canopyBlobs.length; i++) {
      const s = canopyBlobs[i];
      const x =
        s.bx * width +
        Math.sin(elapsed * s.speed + s.phase) * s.swayX +
        wind * 15 * s.depth +
        pShiftX * s.depth;
      const y =
        s.by * height +
        Math.cos(elapsed * s.speed * 0.82 + s.phase) * s.swayY +
        pShiftY * s.depth;
      const rx = Math.max(85, s.rx * refDim);
      const ry = Math.max(42, s.ry * refDim);

      const dx = (x - dialCenter.x) * invGuardW;
      const dy = (y - dialCenter.y) * invGuardH;
      const distNorm = Math.hypot(dx, dy);
      const centerGuard = Math.min(1, Math.max(0.14, (distNorm - 0.32) * 1.25));

      ctx.save();
      ctx.translate(x, y);
      ctx.rotate(s.angle + Math.sin(elapsed * 0.32 + s.phase) * 0.06);
      ctx.globalAlpha = pal.shadowMul * s.depth * centerGuard;
      ctx.drawImage(shadowSprite, -rx, -ry, rx * 2, ry * 2);
      ctx.restore();
    }

    // 4. Calm sunlit / moonlit clearing breathing gently with 4s/6s curve
    ctx.globalAlpha = 1;
    const clearR = Math.min(width, height) * (0.41 + breath * 0.075);
    ctx.drawImage(
      clearingSprite,
      dialCenter.x - clearR,
      dialCenter.y - clearR,
      clearR * 2,
      clearR * 2
    );

    // 5. Whisper-soft interactive light ripples
    for (let i = pulses.length - 1; i >= 0; i--) {
      const p = pulses[i];
      p.age += dt;
      if (p.age >= p.duration) {
        pulses.splice(i, 1);
        continue;
      }
      const u = p.age / p.duration;
      const r = p.startR + (p.endR - p.startR) * (1 - Math.pow(1 - u, 2.5));
      const a = pal.pulseAlpha * Math.min(1, u / 0.15) * Math.pow(1 - u, 1.8);
      if (a <= 0.002) continue;

      ctx.strokeStyle = `rgba(${pal.pulseRgb}, ${a.toFixed(3)})`;
      ctx.lineWidth = 1.2 * (1 - u * 0.4);
      ctx.beginPath();
      ctx.arc(p.x, p.y, r, 0, TAU);
      ctx.stroke();
    }

    // 6. Quiet sunlit dust motes via pre-baked 16x16 glow sprite
    for (let i = 0; i < motes.length; i++) {
      const m = motes[i];
      m.x = (m.x + m.vx * dt + 1) % 1;
      m.y = (m.y + m.vy * dt + 1) % 1;

      const mx = m.x * width + Math.sin(elapsed * 0.44 + m.phase) * 9;
      const my = m.y * height;
      const shimmer = 0.24 + 0.76 * Math.pow(0.5 + 0.5 * Math.sin(elapsed * m.freq + m.phase), 2);
      const mr = m.r * 2.4;

      ctx.globalAlpha = pal.moteMaxAlpha * shimmer;
      ctx.drawImage(moteSprite, mx - mr, my - mr, mr * 2, mr * 2);
    }
    ctx.globalAlpha = 1;

    // 7. Center Ripple Bloom feathered alpha mask (only active for 1.05s entrance)
    if (entranceT < 0.985) {
      const e = 1 - Math.pow(1 - entranceT, 3);
      const cx = width * 0.5;
      const cy = height * 0.5;
      const maxR = Math.hypot(cx, cy);
      const outerR = Math.max(2, e * maxR * 1.38);
      const innerR = Math.max(0, outerR - maxR * 0.34);

      ctx.save();
      ctx.globalCompositeOperation = "destination-in";
      const mg = ctx.createRadialGradient(cx, cy, innerR, cx, cy, outerR);
      mg.addColorStop(0, "rgba(0, 0, 0, 1)");
      mg.addColorStop(0.72, `rgba(0, 0, 0, ${Math.min(1, 0.55 + entranceT * 0.45).toFixed(3)})`);
      mg.addColorStop(1, "rgba(0, 0, 0, 0)");
      ctx.fillStyle = mg;
      ctx.fillRect(0, 0, width, height);
      ctx.restore();

      if (entranceT > 0.02 && entranceT < 0.92) {
        const ringR = e * maxR * 1.22;
        const ra = (1 - entranceT) * (pal.dark ? 0.36 : 0.28);
        ctx.save();
        ctx.strokeStyle = `rgba(${pal.pulseRgb}, ${ra.toFixed(3)})`;
        ctx.lineWidth = 1.6;
        ctx.beginPath();
        ctx.arc(cx, cy, ringR, 0, TAU);
        ctx.stroke();
        ctx.restore();
      }
    }

    if (completedNow) {
      const cb = entranceCallback;
      entranceCallback = null;
      if (cb) cb();
    }
  }

  function loop(ts) {
    if (!lastRenderTs) lastRenderTs = ts;
    const elapsedMs = ts - lastRenderTs;
    const targetMs =
      entranceState === "running"
        ? 0
        : pulses.length > 0
          ? PULSE_FRAME_MS
          : STEADY_FRAME_MS;

    if (elapsedMs >= targetMs || entranceState === "running") {
      const dt = Math.min(0.08, Math.max(0.001, elapsedMs / 1000));
      lastRenderTs = ts;
      renderFrame(dt);
    }

    if (!document.hidden && !reducedMotionQuery.matches) {
      rafId = requestAnimationFrame(loop);
    } else {
      rafId = null;
    }
  }

  function start() {
    if (rafId !== null) return;
    lastRenderTs = 0;
    if (reducedMotionQuery.matches) {
      syncDialCenter();
      renderFrame(0);
      return;
    }
    rafId = requestAnimationFrame(loop);
  }

  function stop() {
    if (rafId !== null) {
      cancelAnimationFrame(rafId);
      rafId = null;
    }
  }

  window.addEventListener(
    "pointermove",
    (e) => {
      if (width <= 0 || height <= 0) return;
      pointerTarget.x = e.clientX / width - 0.5;
      pointerTarget.y = e.clientY / height - 0.5;
    },
    { passive: true }
  );

  window.addEventListener("pointerdown", (e) => {
    if (e.target && e.target.closest && e.target.closest("button, a, input, select")) return;
    triggerPulse(e.clientX, e.clientY);
  });

  window.addEventListener("resize", () => {
    resize();
  });

  document.addEventListener("visibilitychange", () => {
    if (document.hidden) stop();
    else start();
  });

  const themeObserver = new MutationObserver(() => {
    bakedKey = "";
    if (reducedMotionQuery.matches) renderFrame(0);
  });
  themeObserver.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ["data-theme", "data-effective-theme"],
  });

  if (reducedMotionQuery.addEventListener) {
    reducedMotionQuery.addEventListener("change", () => {
      stop();
      start();
    });
  }

  window.RestPulseZen = {
    triggerPulse,
    setContext,
    getCircadianPhase,
    setBreathGuide,
    syncDialCenter,
    renderFrame,
    startEntrance,
  };

  buildGrain();
  resize();
  start();
})();
