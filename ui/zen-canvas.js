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

  const reducedMotionQuery = window.matchMedia("(prefers-reduced-motion: reduce)");
  const darkSchemeQuery = window.matchMedia("(prefers-color-scheme: dark)");

  let width = 0;
  let height = 0;
  let dpr = 1;
  let rafId = null;
  let lastTs = 0;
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

  const dialCenter = { x: 0, y: 0, radius: 130 };
  const pointerTarget = { x: 0, y: 0 };
  const pointerSmooth = { x: 0, y: 0 };
  const pulses = [];

  // Offscreen procedural washi paper grain (ultra-low cost)
  const grainCanvas = document.createElement("canvas");
  grainCanvas.width = 128;
  grainCanvas.height = 128;
  const grainCtx = grainCanvas.getContext("2d");
  let grainLight = null;
  let grainDark = null;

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
    grainLight = ctx.createPattern(grainCanvas, "repeat");

    for (let i = 0; i < img.data.length; i += 4) {
      img.data[i + 3] = 7;
    }
    grainCtx.putImageData(img, 0, 0);
    grainDark = ctx.createPattern(grainCanvas, "repeat");
  }

  function getCircadianPhase() {
    if (circadianOverride) return circadianOverride;
    const now = new Date();
    const hour = now.getHours() + now.getMinutes() / 60;
    if (hour >= 5.0 && hour < 9.0) return "dawn";
    if (hour >= 9.0 && hour < 16.5) return "day";
    if (hour >= 16.5 && hour < 20.5) return "dusk";
    return "night";
  }

  function isDarkActive(circadian) {
    const mode = themeMode || document.documentElement.getAttribute("data-theme") || "auto";
    if (mode === "dark") return true;
    if (mode === "light") return false;
    // Auto mode: prefer dark when OS prefers dark OR during late night (20:30–05:00)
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
    document.documentElement.setAttribute("data-circadian", circadian);
    return dark ? DARK_PALETTES[circadian] : LIGHT_PALETTES[circadian];
  }

  // Asymmetric 4s inhale / 6s exhale HRV resonance wave (0..1) via shared helper
  function computeBreath(sec) {
    return window.RestPulseShared.computeBreath(sec, BREATH_PERIOD, INHALE_FRACTION);
  }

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
    const count = Math.min(28, Math.max(14, Math.floor((width * height) / 42000)));
    for (let i = 0; i < count; i++) {
      motes.push({
        x: rand(0.06, 0.94),
        y: rand(0.08, 0.92),
        r: rand(1.1, 2.5),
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
    width = window.innerWidth;
    height = window.innerHeight;
    // Soft atmospheric canvas needs no 2x 4K oversampling; keep fill-rate light on large displays.
    const rawDpr = window.devicePixelRatio || 1;
    dpr = width * height > 2_000_000 ? 1 : Math.min(rawDpr, 1.5);
    canvas.width = Math.max(1, Math.floor(width * dpr));
    canvas.height = Math.max(1, Math.floor(height * dpr));
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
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
    const circadian = getCircadianPhase();
    const dark = isDarkActive(circadian);
    document.documentElement.setAttribute("data-effective-theme", dark ? "dark" : "light");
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
    if (pulses.length > 8) pulses.shift();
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
      ctx.clearRect(0, 0, width, height);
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

    // 1. Eye-soothing warm washi / deep forest-slate wash
    const base = ctx.createLinearGradient(0, 0, width, height);
    base.addColorStop(0, pal.bgTop);
    base.addColorStop(0.55, pal.bgMid);
    base.addColorStop(1, pal.bgBot);
    ctx.fillStyle = base;
    ctx.fillRect(0, 0, width, height);

    // 2. Soft diagonal shafts synced to 4s inhale / 6s exhale HRV resonance
    const beamShift = pointerSmooth.x * 34;
    const beamSpecs = [
      { u: 0.14, w: 0.13, speed: 0.17, phase: 0.4, mul: 0.82 },
      { u: 0.36, w: 0.16, speed: 0.13, phase: 1.9, mul: 1.0 },
      { u: 0.56, w: 0.14, speed: 0.19, phase: 3.3, mul: 0.92 },
      { u: 0.78, w: 0.15, speed: 0.15, phase: 4.8, mul: 0.78 },
    ];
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
      const g = ctx.createLinearGradient(0, 0, bw, 0);
      const a = pal.beamPeak * b.mul * (0.82 + breath * 0.18);
      g.addColorStop(0, `rgba(${pal.beamRgb}, 0)`);
      g.addColorStop(0.5, `rgba(${pal.beamRgb}, ${a.toFixed(4)})`);
      g.addColorStop(1, `rgba(${pal.beamRgb}, 0)`);
      ctx.fillStyle = g;
      ctx.fillRect(0, 0, bw, height * 1.85);
      ctx.restore();
    }

    // 3. Soft dappled canopy penumbra shadows around balanced perimeter
    const wind = Math.sin(elapsed * 0.42) * 0.75 + Math.sin(elapsed * 0.96 + 0.9) * 0.25;
    const pShiftX = pointerSmooth.x * -30;
    const pShiftY = pointerSmooth.y * -18;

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
      const rx = Math.max(85, s.rx * Math.max(width, height * 1.25));
      const ry = Math.max(42, s.ry * Math.max(width, height * 1.25));

      const distNorm = Math.hypot(
        (x - dialCenter.x) / (width * 0.34),
        (y - dialCenter.y) / (height * 0.40)
      );
      const centerGuard = Math.min(1, Math.max(0.14, (distNorm - 0.32) * 1.25));
      const alphaCore = pal.shadowMul * s.depth * centerGuard;

      ctx.save();
      ctx.translate(x, y);
      ctx.rotate(s.angle + Math.sin(elapsed * 0.32 + s.phase) * 0.06);
      ctx.scale(1, ry / rx);

      const sg = ctx.createRadialGradient(0, 0, rx * 0.08, 0, 0, rx);
      sg.addColorStop(0, `rgba(${pal.shadowCore}, ${alphaCore.toFixed(4)})`);
      sg.addColorStop(0.58, `rgba(${pal.shadowEdge}, ${(alphaCore * 0.42).toFixed(4)})`);
      sg.addColorStop(1, `rgba(${pal.shadowEdge}, 0)`);

      ctx.fillStyle = sg;
      ctx.beginPath();
      ctx.arc(0, 0, rx, 0, TAU);
      ctx.fill();
      ctx.restore();
    }

    // 4. Calm sunlit / moonlit clearing breathing gently with 4s/6s curve
    const clearR = Math.min(width, height) * (0.41 + breath * 0.075);
    const cg = ctx.createRadialGradient(
      dialCenter.x,
      dialCenter.y,
      dialCenter.radius * 0.15,
      dialCenter.x,
      dialCenter.y,
      clearR
    );
    cg.addColorStop(0, pal.clearingInner);
    cg.addColorStop(0.58, pal.clearingMid);
    cg.addColorStop(1, pal.clearingOuter);
    ctx.fillStyle = cg;
    ctx.beginPath();
    ctx.arc(dialCenter.x, dialCenter.y, clearR, 0, TAU);
    ctx.fill();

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

      ctx.strokeStyle = `rgba(${pal.pulseRgb}, ${a.toFixed(4)})`;
      ctx.lineWidth = 1.1 * (1 - u * 0.4);
      ctx.beginPath();
      ctx.arc(p.x, p.y, r, 0, TAU);
      ctx.stroke();
    }

    // 6. Quiet sunlit dust motes drifting slowly upward
    for (let i = 0; i < motes.length; i++) {
      const m = motes[i];
      m.x = (m.x + m.vx * dt + 1) % 1;
      m.y = (m.y + m.vy * dt + 1) % 1;

      const mx = m.x * width + Math.sin(elapsed * 0.44 + m.phase) * 9;
      const my = m.y * height;
      const shimmer = 0.24 + 0.76 * Math.pow(0.5 + 0.5 * Math.sin(elapsed * m.freq + m.phase), 2);
      const a = pal.moteMaxAlpha * shimmer;

      const mg = ctx.createRadialGradient(mx, my, 0, mx, my, m.r * 2.4);
      mg.addColorStop(0, `rgba(${pal.moteRgb}, ${a.toFixed(4)})`);
      mg.addColorStop(0.5, `rgba(${pal.moteRgb}, ${(a * 0.35).toFixed(4)})`);
      mg.addColorStop(1, `rgba(${pal.moteRgb}, 0)`);

      ctx.fillStyle = mg;
      ctx.beginPath();
      ctx.arc(mx, my, m.r * 2.4, 0, TAU);
      ctx.fill();
    }

    // 7. Subtle tactile washi paper grain
    const pattern = pal.dark ? grainDark : grainLight;
    if (pattern) {
      ctx.fillStyle = pattern;
      ctx.fillRect(0, 0, width, height);
    }

    // 8. Stage-1 center Ripple Bloom feathered alpha mask (only active for 1.05s entrance)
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
    if (!lastTs) lastTs = ts;
    const dt = Math.min(0.05, Math.max(0.001, (ts - lastTs) / 1000));
    lastTs = ts;

    renderFrame(dt);

    if (!document.hidden && !reducedMotionQuery.matches) {
      rafId = requestAnimationFrame(loop);
    } else {
      rafId = null;
    }
  }

  function start() {
    if (rafId !== null) return;
    lastTs = 0;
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

  // React to dynamic OS DPI / scale-factor changes even when logical viewport size stays constant.
  let dprMediaQuery = null;
  function watchDprChange() {
    if (dprMediaQuery && dprMediaQuery.removeEventListener) {
      dprMediaQuery.removeEventListener("change", onDprChange);
    }
    dprMediaQuery = window.matchMedia(`(resolution: ${window.devicePixelRatio || 1}dppx)`);
    if (dprMediaQuery.addEventListener) {
      dprMediaQuery.addEventListener("change", onDprChange, { once: true });
    }
  }
  function onDprChange() {
    resize();
    watchDprChange();
  }
  watchDprChange();

  document.addEventListener("visibilitychange", () => {
    if (document.hidden) stop();
    else start();
  });

  const themeObserver = new MutationObserver(() => {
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
