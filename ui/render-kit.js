(() => {
  const reducedMotionQuery = window.matchMedia("(prefers-reduced-motion: reduce)");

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
   * Size a canvas backing buffer within [maxW, maxH] while mapping logical viewport
   * coordinates via transform so smooth atmospheric layers avoid full-res overdraw.
   */
  function fitCanvas(canvas, ctx, maxW, maxH) {
    const width = Math.max(1, window.innerWidth);
    const height = Math.max(1, window.innerHeight);
    const scale = Math.min(1, maxW / width, maxH / height);
    const bufW = Math.max(1, Math.round(width * scale));
    const bufH = Math.max(1, Math.round(height * scale));
    canvas.width = bufW;
    canvas.height = bufH;
    ctx.setTransform(bufW / width, 0, 0, bufH / height, 0, 0);
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = "low";
    return { width, height, bufW, bufH };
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
    createFrameLoop,
    fitCanvas,
    bakeSprite,
    createDirtyCache,
  };
})();
