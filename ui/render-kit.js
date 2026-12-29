(() => {
  const reducedMotionQuery = window.matchMedia("(prefers-reduced-motion: reduce)");
  const grainUrlCache = Object.create(null);

  const MAX_DPR = 3;
  const ATMOSPHERE_SCALE = 0.5;
  const ATMOSPHERE_MAX_PIXELS = 1_440_000; // 1600x900 on 16:9 (6.25x sharper than 640x360 on 4K)
  const CRISP_MAX_PIXELS = 3840 * 2160; // Native 4K 1:1 physical pixels

  /**
   * Single source of truth for viewport and HiDPI display metrics.
   * All frontend modules must read display scaling through this helper.
   */
  function getDisplayMetrics(override) {
    const width = Math.max(1, Math.round((override && override.width) || window.innerWidth || 1));
    const height = Math.max(1, Math.round((override && override.height) || window.innerHeight || 1));
    const rawDpr = (override && override.dpr) || window.devicePixelRatio || 1;
    const dpr = Math.min(MAX_DPR, Math.max(1, Number.isFinite(rawDpr) ? rawDpr : 1));
    const physW = Math.max(1, Math.round(width * dpr));
    const physH = Math.max(1, Math.round(height * dpr));
    return { width, height, dpr, physW, physH };
  }

  /**
   * Resolve a DPR-aware canvas backing buffer size from display metrics:
   * - `atmosphere`: scales at 0.5x physical pixels capped by `maxPixels` (1600x900 on 4K,
   *   960x540 on 1080p, 640x360 on 720p) for smooth, zero-blockiness ambient layers.
   * - `crisp`: native 1:1 physical pixels capped by `maxPixels` (up to native 4K).
   */
  function resolveSurfaceSize(options) {
    const opts = options || {};
    const metrics = getDisplayMetrics(opts.metrics);
    const mode = opts.mode === "crisp" ? "crisp" : "atmosphere";

    if (typeof opts.maxW === "number" && typeof opts.maxH === "number") {
      const capScale = Math.min(1, opts.maxW / metrics.physW, opts.maxH / metrics.physH);
      return {
        ...metrics,
        bufW: Math.max(1, Math.round(metrics.physW * capScale)),
        bufH: Math.max(1, Math.round(metrics.physH * capScale)),
      };
    }

    const targetScale =
      mode === "crisp"
        ? 1
        : typeof opts.scale === "number"
          ? opts.scale
          : ATMOSPHERE_SCALE;
    const maxPixels =
      typeof opts.maxPixels === "number"
        ? opts.maxPixels
        : mode === "crisp"
          ? CRISP_MAX_PIXELS
          : ATMOSPHERE_MAX_PIXELS;

    let bufW = Math.max(1, Math.round(metrics.physW * targetScale));
    let bufH = Math.max(1, Math.round(metrics.physH * targetScale));
    const area = bufW * bufH;
    if (area > maxPixels) {
      const shrink = Math.sqrt(maxPixels / area);
      bufW = Math.max(1, Math.round(bufW * shrink));
      bufH = Math.max(1, Math.round(bufH * shrink));
    }
    bufW = Math.min(metrics.physW, bufW);
    bufH = Math.min(metrics.physH, bufH);
    return { ...metrics, bufW, bufH };
  }

  /**
   * Adaptive rAF loop with FPS cap, hidden-tab pause, and prefers-reduced-motion fallback.
   * `getFps()` returns target FPS (> 0) or 0 for uncapped burst phases (e.g. 1s entrance).
   */
  function createFrameLoop({ getFps, onFrame, onStatic }) {
    let rafId = null;
    let lastTs = 0;

    function tick(ts) {
      if (document.hidden || reducedMotionQuery.matches) {
        rafId = null;
        return;
      }
      if (!lastTs) lastTs = ts;
      const elapsedMs = ts - lastTs;
      const fps = typeof getFps === "function" ? getFps() : Number(getFps) || 30;
      const minMs = fps > 0 ? 1000 / fps : 0;

      if (minMs === 0 || elapsedMs >= minMs) {
        const dt = Math.min(0.08, Math.max(0.001, elapsedMs / 1000));
        lastTs = ts;
        onFrame(dt, ts);
      }
      rafId = requestAnimationFrame(tick);
    }

    function start() {
      if (reducedMotionQuery.matches) {
        stop();
        if (onStatic) onStatic();
        return;
      }
      if (rafId !== null || document.hidden) return;
      lastTs = 0;
      rafId = requestAnimationFrame(tick);
    }

    function stop() {
      if (rafId !== null) {
        cancelAnimationFrame(rafId);
        rafId = null;
      }
    }

    document.addEventListener("visibilitychange", () => {
      if (document.hidden) stop();
      else start();
    });

    if (reducedMotionQuery.addEventListener) {
      reducedMotionQuery.addEventListener("change", () => {
        stop();
        start();
      });
    }

    return {
      start,
      stop,
      isReducedMotion: () => reducedMotionQuery.matches,
    };
  }

  /**
   * Size a canvas backing buffer using unified DPR-aware display scaling while
   * mapping logical viewport coordinates cleanly via 2D transform.
   */
  function fitCanvas(canvas, ctx, optionsOrMaxW, legacyMaxH) {
    const opts =
      typeof optionsOrMaxW === "number"
        ? { maxW: optionsOrMaxW, maxH: legacyMaxH }
        : optionsOrMaxW || { mode: "atmosphere" };
    const surface = resolveSurfaceSize(opts);
    canvas.width = surface.bufW;
    canvas.height = surface.bufH;
    ctx.setTransform(surface.bufW / surface.width, 0, 0, surface.bufH / surface.height, 0, 0);
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = opts.smoothing || "high";
    return surface;
  }

  /**
   * Observe both viewport resizes and devicePixelRatio changes (e.g. display scale
   * changes) through a single rAF-coalesced subscription.
   */
  function watchDisplay(onChange) {
    let pendingRaf = null;
    let dprQuery = null;

    function notify() {
      if (pendingRaf !== null) return;
      pendingRaf = requestAnimationFrame(() => {
        pendingRaf = null;
        onChange(getDisplayMetrics());
      });
    }

    function bindDprQuery() {
      if (dprQuery && dprQuery.removeEventListener) {
        dprQuery.removeEventListener("change", onDprChange);
      }
      if (!window.matchMedia) return;
      const dpr = getDisplayMetrics().dpr;
      dprQuery = window.matchMedia(`(resolution: ${dpr}dppx)`);
      if (dprQuery.addEventListener) {
        dprQuery.addEventListener("change", onDprChange);
      }
    }

    function onDprChange() {
      bindDprQuery();
      notify();
    }

    window.addEventListener("resize", notify);
    bindDprQuery();

    return {
      stop() {
        window.removeEventListener("resize", notify);
        if (dprQuery && dprQuery.removeEventListener) {
          dprQuery.removeEventListener("change", onDprChange);
        }
        if (pendingRaf !== null) {
          cancelAnimationFrame(pendingRaf);
          pendingRaf = null;
        }
      },
    };
  }

  /**
   * Apply a 1:1 native physical-pixel procedural grain overlay via cached PNG data URL.
   * Keeps high-frequency paper texture razor-sharp at 4K/HiDPI with zero per-frame cost.
   */
  function applyNativeGrain(element, options) {
    if (!element) return;
    const opts = options || {};
    const tileSize = Math.max(32, Math.round(opts.tileSize || 128));
    const alpha = Math.max(1, Math.min(255, Math.round(opts.alpha || 8)));
    const key = `${tileSize}:${alpha}`;

    let dataUrl = grainUrlCache[key];
    if (!dataUrl) {
      const tile = document.createElement("canvas");
      tile.width = tileSize;
      tile.height = tileSize;
      const tctx = tile.getContext("2d");
      if (tctx) {
        const img = tctx.createImageData(tileSize, tileSize);
        let seed = (tileSize * 2654435761 + alpha * 1013904223) >>> 0;
        for (let i = 0; i < img.data.length; i += 4) {
          seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
          const v = seed >>> 24;
          img.data[i] = v;
          img.data[i + 1] = v;
          img.data[i + 2] = v;
          img.data[i + 3] = alpha;
        }
        tctx.putImageData(img, 0, 0);
        dataUrl = tile.toDataURL("image/png");
        grainUrlCache[key] = dataUrl;
      }
    }

    if (!dataUrl) return;
    const { dpr } = getDisplayMetrics();
    const cssTile = (tileSize / dpr).toFixed(2);
    if (element.dataset.grainKey !== key) {
      element.style.backgroundImage = `url("${dataUrl}")`;
      element.dataset.grainKey = key;
    }
    element.style.backgroundSize = `${cssTile}px ${cssTile}px`;
  }

  /** Pre-bake a reusable offscreen canvas sprite to avoid per-frame gradient allocations. */
  function bakeSprite(w, h, drawFn, ctxOpts) {
    const c = document.createElement("canvas");
    c.width = Math.max(1, Math.round(w));
    c.height = Math.max(1, Math.round(h));
    const sctx = ctxOpts ? c.getContext("2d", ctxOpts) : c.getContext("2d");
    if (sctx && drawFn) drawFn(sctx, c.width, c.height);
    return c;
  }

  /** Lightweight key/value dirty checker to prevent redundant DOM/attribute writes. */
  function createDirtyCache() {
    const map = Object.create(null);
    return {
      changed(key, value) {
        if (map[key] === value) return false;
        map[key] = value;
        return true;
      },
      reset(key) {
        if (key === undefined) {
          for (const k of Object.keys(map)) delete map[k];
        } else {
          delete map[key];
        }
      },
    };
  }

  window.RestPulseRender = {
    getDisplayMetrics,
    resolveSurfaceSize,
    createFrameLoop,
    fitCanvas,
    watchDisplay,
    applyNativeGrain,
    bakeSprite,
    createDirtyCache,
  };
})();
