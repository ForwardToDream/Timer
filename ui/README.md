# ui

Zero-bundler vanilla HTML/CSS/JS frontend loaded by Tauri WebView (`csp: 'self'`).

## Modules

- **Shared Runtime**:
  - `chrome.js` — WebView chrome guard (disables context menu, zoom, reload, ghost drag), custom adaptive hover tooltips (`RestPulseTooltip`), and `RestPulseTint` desktop/circadian surface harmonizer.
  - `shared.js` — `RestPulseShared` (time formatting, clamping, keycap hints, authoritative theme application).
  - `render-kit.js` — `RestPulseRender` unified display/HiDPI adaptation & rendering primitives (`getDisplayMetrics`, `resolveSurfaceSize`, `fitCanvas`, `watchDisplay`, `applyNativeGrain`, FPS-capped rAF scheduler, offscreen sprite baking, DOM dirty cache).
  - `i18n.js` — `RestPulseI18n` single-source JSON loader (`locales/*.json`, 15 locales).
  - `zen-canvas.js` — `RestPulseZen` DPR-adaptive circadian Komorebi sunlight canvas (via `RestPulseRender.fitCanvas` + native 1:1 physical-pixel washi grain overlay @ 24fps), 4s/6s HRV breath rhythm, optional breath guide.
- **Pages**:
  - `settings.html` + `settings.js` — Frameless 420×768 settings window with custom 2-column locale popover.
  - `break.html` + `break.js` — Fullscreen break overlay (20s cooldown, calm `~Nm` mode, 30s deep-dim, luminance ramp, strict hold-to-unlock).
  - `pill.html` + `pill.js` — Draggable 216×70 floating capsule (paused break resume/end).
  - `orb.html` + `orb.js` — Compact corner pocket-watch orb (120×146 with inline `Note` toggle + non-empty dot in pre-break; 104×104 click-through in 10m micro-break; zero digits/ticks).
  - `note.html` + `note.js` — Unified persistent scratchpad window (320×228, debounced auto-save, dragged-position persistence, pre-break hold fold, post-break non-focus popup, copy/clear, recent-5 recovery history).
  - `tray.html` + `tray.js` — Frameless 240×306 adaptive-tint tray popover (live status, 2×2 quick actions, scratchpad toggle, settings/quit, auto-dismiss on blur/`Esc`).
- **Scoped Styles (`styles/`)**: `tokens.css` (shared tokens, custom tooltip, selection & reset), `settings.css`, `break.css`, `pill.css`, `orb.css`, `note.css`, `tray.css`.
