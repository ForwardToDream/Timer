#!/usr/bin/env python3
"""Headless WebKitGTK 4.1 visual + behavioral DOM test suite for RestPulse.

Renders every frontend view/state using the exact WebKitGTK 4.1 engine that
Tauri v2 uses on Linux, runs DOM & interactive IPC assertions, and writes
temporary PNG snapshots to `tests/artifacts/visual/`.
"""

import functools
import http.server
import json
import os
import shutil
import subprocess
import sys
import threading
import time
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
UI_DIR = ROOT / "ui"
OUT_DIR = ROOT / "tests" / "artifacts" / "visual"

APP_VERSION = tomllib.loads((ROOT / "src-tauri" / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
_V_PARTS = [int(p) for p in APP_VERSION.split(".")]
NEXT_VERSION = f"{_V_PARTS[0]}.{_V_PARTS[1]}.{_V_PARTS[2] + 1}"

# Re-exec inside xvfb-run when no X display is available.
if not os.environ.get("DISPLAY") and not os.environ.get("_RP_XVFB"):
    xvfb = shutil.which("xvfb-run")
    if not xvfb:
        sys.exit("error: DISPLAY is unset and xvfb-run is not installed")
    env = os.environ.copy()
    env["_RP_XVFB"] = "1"
    env.setdefault("WEBKIT_DISABLE_COMPOSITING_MODE", "1")
    cmd = [xvfb, "-a", "-s", "-screen 0 1440x900x24", sys.executable, __file__, *sys.argv[1:]]
    sys.exit(subprocess.call(cmd, env=env))

import gi  # noqa: E402

gi.require_version("Gtk", "3.0")
gi.require_version("WebKit2", "4.1")
from gi.repository import GLib, Gtk, WebKit2  # noqa: E402

BASE_CFG = {
    "work_minutes": 30,
    "break_minutes": 10,
    "snooze_minutes": 5,
    "strict_mode": False,
    "pre_break_notify_enabled": True,
    "pre_break_notify_secs": 60,
    "micro_break_enabled": True,
    "breath_guide_enabled": False,
    "chime_enabled": True,
    "adaptive_luminance": True,
    "theme": "light",
    "locale": "en",
    "autostart": True,
    "custom_message": "",
}

SCENARIOS = [
    {
        "name": "settings-light",
        "file": "settings.html",
        "width": 420,
        "height": 768,
        "config": {**BASE_CFG, "theme": "light", "locale": "en"},
        "state": {
            "phase": "working",
            "remaining_secs": 1524,
            "total_secs": 1800,
            "paused": False,
            "strict_mode": False,
            "cooldown_remaining_secs": 0,
            "snooze_minutes": 5,
            "theme": "light",
            "locale": "en",
            "custom_message": "",
            "is_preview": False,
            "cycles_completed": 3,
        },
        "assert_js": """
(() => {
  const overflow = document.documentElement.scrollHeight - window.innerHeight;
  if (overflow > 0) return 'vertical overflow ' + overflow + 'px';
  if (document.getElementById('heroCountdown').textContent !== '25:24') return 'wrong countdown';
  if (document.getElementById('phaseLabel').textContent !== 'Work') return 'wrong phase label';
  if (document.querySelectorAll('#localeMenu .locale-option').length !== 16) return 'expected 16 custom locale options';
  if (document.querySelector('select')) return 'native <select> should not exist';
  if (!document.getElementById('chimeSwitch').checked) return 'chimeSwitch should default to checked';
  if (!document.getElementById('microBreakSwitch').checked) return 'microBreakSwitch should default to checked';
  if (document.getElementById('breathGuideSwitch').checked) return 'breathGuideSwitch should default to unchecked';
  if (!document.getElementById('adaptiveLightSwitch').checked) return 'adaptiveLightSwitch should default to checked';
  document.getElementById('testChimeBtn').click();
  if (!window.__TAURI_CALLS__.some(c => c.cmd === 'play_chime')) return 'testChimeBtn did not invoke play_chime';
  const updBtn = document.getElementById('updateBtn');
  if (!updBtn || !updBtn.textContent.includes('v""" + APP_VERSION + """')) return 'updateBtn missing version label';
  updBtn.click();
  if (!window.__TAURI_CALLS__.some(c => c.cmd === 'check_for_updates')) return 'updateBtn did not invoke check_for_updates';
  // Interactive check: custom close button & break now button
  document.getElementById('closeWindowBtn').click();
  if (!window.__TAURI_CALLS__.some(c => c.cmd === 'close_settings')) return 'closeWindowBtn did not invoke close_settings';
  document.getElementById('breakNowBtn').click();
  if (!window.__TAURI_CALLS__.some(c => c.cmd === 'start_break_now')) return 'breakNowBtn did not invoke start_break_now';
  // Interactive check: quick chip & toggles persist updated config
  document.querySelector('#workChips .chip[data-value="45"]').click();
  if (!window.__TAURI_CALLS__.some(c => c.cmd === 'update_config' && c.args.config.work_minutes === 45)) return 'work chip 45 did not persist';
  const alertSw = document.getElementById('preNotifySwitch');
  alertSw.checked = false;
  alertSw.dispatchEvent(new Event('change'));
  if (!document.getElementById('preNotifySegments').classList.contains('hidden')) return 'preNotifySegments should hide when alert disabled';
  const bgSw = document.getElementById('breathGuideSwitch');
  bgSw.checked = true;
  bgSw.dispatchEvent(new Event('change'));
  if (!window.__TAURI_CALLS__.some(c => c.cmd === 'update_config' && c.args.config.breath_guide_enabled === true)) return 'breathGuideSwitch did not persist';
  // Interactive check: open custom language menu, verify inside viewport, and close on Escape
  document.getElementById('localeTrigger').click();
  const menu = document.getElementById('localeMenu');
  if (!menu.classList.contains('open')) return 'localeMenu did not open';
  const rect = menu.getBoundingClientRect();
  if (rect.top < 0 || rect.left < 0 || rect.right > window.innerWidth) return 'localeMenu clipped outside window';
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
  if (menu.classList.contains('open')) return 'Escape should close localeMenu';
  return 'OK';
})()
""",
    },
    {
        "name": "settings-dropdown",
        "file": "settings.html",
        "width": 420,
        "height": 768,
        "config": {**BASE_CFG, "theme": "light", "locale": "auto"},
        "state": {
            "phase": "working",
            "remaining_secs": 985,
            "total_secs": 1800,
            "paused": False,
            "strict_mode": False,
            "cooldown_remaining_secs": 0,
            "snooze_minutes": 5,
            "theme": "light",
            "locale": "auto",
            "custom_message": "",
            "is_preview": False,
            "cycles_completed": 1,
        },
        "before_capture_js": "document.getElementById('localeTrigger').click();",
        "assert_js": """
(() => {
  const menu = document.getElementById('localeMenu');
  if (!menu.classList.contains('open')) return 'localeMenu should be open for snapshot';
  const r = menu.getBoundingClientRect();
  if (r.top < 0 || r.left < 0 || r.right > window.innerWidth || r.bottom > window.innerHeight) return 'localeMenu out of bounds';
  return 'OK';
})()
""",
    },
    {
        "name": "settings-dark",
        "file": "settings.html",
        "width": 420,
        "height": 768,
        "config": {**BASE_CFG, "theme": "dark", "locale": "en", "strict_mode": True},
        "state": {
            "phase": "working",
            "remaining_secs": 945,
            "total_secs": 1800,
            "paused": False,
            "strict_mode": True,
            "cooldown_remaining_secs": 0,
            "snooze_minutes": 5,
            "theme": "dark",
            "locale": "en",
            "custom_message": "",
            "is_preview": False,
            "update_available": NEXT_VERSION,
            "cycles_completed": 5,
        },
        "update": {
            "current_version": APP_VERSION,
            "stage": "available",
            "latest_version": NEXT_VERSION,
            "release_url": f"https://github.com/Sightward/Timer/releases/tag/v{NEXT_VERSION}",
            "asset_name": f"RestPulse_{NEXT_VERSION}_amd64.deb",
            "asset_url": f"https://example.invalid/RestPulse_{NEXT_VERSION}_amd64.deb",
            "asset_size": 2900000,
            "asset_sha256": None,
            "downloaded_bytes": 0,
            "total_bytes": 2900000,
            "can_auto_install": True,
            "requires_elevation": True,
            "error": None,
        },
        "assert_js": """
(() => {
  const overflow = document.documentElement.scrollHeight - window.innerHeight;
  if (overflow > 0) return 'vertical overflow ' + overflow + 'px';
  if (document.documentElement.getAttribute('data-theme') !== 'dark') return 'expected dark theme';
  if (!document.getElementById('strictModeSwitch').checked) return 'strict switch should be checked';
  const updBtn = document.getElementById('updateBtn');
  if (!updBtn.classList.contains('available') || !updBtn.textContent.includes('v""" + NEXT_VERSION + """')) return 'expected available next version badge';
  updBtn.click();
  if (!window.__TAURI_CALLS__.some(c => c.cmd === 'install_update')) return 'available updateBtn did not invoke install_update';
  return 'OK';
})()
""",
    },
    {
        "name": "settings-ja",
        "file": "settings.html",
        "width": 420,
        "height": 768,
        "config": {**BASE_CFG, "theme": "light", "locale": "ja"},
        "state": {
            "phase": "working",
            "remaining_secs": 1200,
            "total_secs": 1800,
            "paused": False,
            "strict_mode": False,
            "cooldown_remaining_secs": 0,
            "snooze_minutes": 5,
            "theme": "light",
            "locale": "ja",
            "custom_message": "",
            "is_preview": False,
            "cycles_completed": 2,
        },
        "assert_js": """
(() => {
  const overflow = document.documentElement.scrollHeight - window.innerHeight;
  if (overflow > 0) return 'vertical overflow ' + overflow + 'px';
  if (document.documentElement.lang !== 'ja') return 'expected lang=ja';
  if (document.getElementById('phaseLabel').textContent !== '作業') return 'expected Japanese phase label';
  return 'OK';
})()
""",
    },
    {
        "name": "break-cooldown",
        "file": "break.html",
        "width": 1280,
        "height": 720,
        "config": {**BASE_CFG, "theme": "dark", "locale": "en"},
        "state": {
            "phase": "breaking",
            "remaining_secs": 592,
            "total_secs": 600,
            "paused": False,
            "strict_mode": False,
            "cooldown_remaining_secs": 12,
            "break_elapsed_secs": 8,
            "snooze_minutes": 5,
            "chime_enabled": True,
            "adaptive_luminance": True,
            "theme": "dark",
            "resolved_theme": "dark",
            "ambient_luminance": 0.14,
            "locale": "en",
            "custom_message": "",
            "is_preview": False,
            "cycles_completed": 2,
        },
        "assert_js": """
(() => {
  const isHidden = id => document.getElementById(id).classList.contains('hidden');
  if (isHidden('cooldownPill')) return 'cooldownPill should be visible';
  if (document.getElementById('cooldownText').textContent !== '12s') return 'cooldownText mismatch';
  if (document.getElementById('breakCountdown').textContent !== '~10m') return 'cooldown should also show calm ~10m by default';
  const rw = document.querySelector('.ring-wrapper');
  rw.dispatchEvent(new Event('pointerenter'));
  if (document.getElementById('breakCountdown').textContent !== '09:52') return 'hover during cooldown should reveal exact 09:52';
  rw.dispatchEvent(new Event('pointerleave'));
  if (document.getElementById('breakCountdown').textContent !== '~10m') return 'pointerleave should restore ~10m';
  if (document.getElementById('deepDimVeil').classList.contains('active')) return 'deepDimVeil should not be active at 8s';
  if (!window.__TAURI_CALLS__.some(c => c.cmd === 'break_window_ready')) return 'break_window_ready not invoked';
  if (!window.__TAURI_CALLS__.some(c => c.cmd === 'break_enter_fullscreen')) return 'break_enter_fullscreen not invoked after ripple bloom';
  if (!document.querySelector('.break-screen').classList.contains('entered')) return 'break-screen should reach entered state after ripple bloom';
  if (!isHidden('normalActions')) return 'normalActions must be hidden during cooldown';
  if (!isHidden('floatingActions')) return 'floatingActions must be hidden during cooldown';
  if (!isHidden('strictUnlockBtn')) return 'strictUnlockBtn must be hidden during cooldown';
  const zc = document.getElementById('zenCanvas');
  if (!zc || zc.width === 0 || zc.height === 0) return 'zenCanvas missing or empty';
  if (!document.getElementById('ringHead')) return 'ringHead pearl missing';
  if (!document.getElementById('luminanceRampVeil')) return 'luminanceRampVeil missing';
  if (!window.RestPulseZen || typeof window.RestPulseZen.triggerPulse !== 'function') return 'RestPulseZen API missing';
  // Emergency shortcut works even during cooldown
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'E', code: 'KeyE', ctrlKey: true, shiftKey: true, altKey: true }));
  const em = window.__TAURI_CALLS__.find(c => c.cmd === 'skip_phase' && c.args && c.args.force === true);
  if (!em) return 'emergency shortcut did not invoke forced skip_phase';
  return 'OK';
})()
""",
    },
    {
        "name": "break-normal",
        "file": "break.html",
        "width": 1280,
        "height": 720,
        "config": {**BASE_CFG, "theme": "light", "locale": "en"},
        "state": {
            "phase": "breaking",
            "remaining_secs": 420,
            "total_secs": 600,
            "paused": False,
            "strict_mode": False,
            "cooldown_remaining_secs": 0,
            "break_elapsed_secs": 180,
            "breath_guide_enabled": False,
            "snooze_minutes": 5,
            "chime_enabled": True,
            "theme": "light",
            "resolved_theme": "light",
            "locale": "en",
            "custom_message": "",
            "is_preview": False,
            "cycles_completed": 2,
        },
        "assert_js": """
(() => {
  const isHidden = id => document.getElementById(id).classList.contains('hidden');
  if (!isHidden('cooldownPill')) return 'cooldownPill should be hidden after cooldown';
  if (isHidden('normalActions') || isHidden('floatingActions')) return 'action bars should be visible';
  if (document.getElementById('breakCountdown').textContent !== '~7m') return 'expected calm ~7m countdown after cooldown';
  if (!document.getElementById('deepDimVeil').classList.contains('active')) return 'deepDimVeil should be active after 30s';
  if (!document.documentElement.getAttribute('data-circadian')) return 'missing data-circadian attribute';
  if (!document.getElementById('breathGuideOrb').classList.contains('hidden')) return 'breathGuide should default to hidden';
  // Hovering dial reveals exact MM:SS and leaving restores ~7m
  const rw = document.querySelector('.ring-wrapper');
  rw.dispatchEvent(new Event('pointerenter'));
  if (document.getElementById('breakCountdown').textContent !== '07:00') return 'hover should reveal exact 07:00';
  rw.dispatchEvent(new Event('pointerleave'));
  if (document.getElementById('breakCountdown').textContent !== '~7m') return 'pointerleave should restore ~7m';
  // Moving pointer gently wakes deep-dim veil
  window.dispatchEvent(new Event('pointermove'));
  if (!document.getElementById('deepDimVeil').classList.contains('awake')) return 'pointermove should lift deepDimVeil';
  const a = document.getElementById('floatingActions').getBoundingClientRect();
  const c = document.querySelector('.break-center').getBoundingClientRect();
  const overlaps = !(a.right <= c.left || a.left >= c.right || a.bottom <= c.top || a.top >= c.bottom);
  if (overlaps) return 'floatingActions overlaps break-center';
  // Interactive check: snooze +5m, +10m, skip & pause
  document.getElementById('snoozeShortBtn').click();
  document.getElementById('snoozeLongBtn').click();
  document.getElementById('skipBtn').click();
  document.getElementById('pauseBreakBtn').click();
  if (!window.__TAURI_CALLS__.some(x => x.cmd === 'snooze_break' && x.args.minutes === 5)) return 'snoozeShortBtn failed';
  if (!window.__TAURI_CALLS__.some(x => x.cmd === 'snooze_break' && x.args.minutes === 10)) return 'snoozeLongBtn failed';
  if (!window.__TAURI_CALLS__.some(x => x.cmd === 'skip_phase' && x.args.force === false)) return 'skipBtn failed';
  if (!window.__TAURI_CALLS__.some(x => x.cmd === 'pause_break')) return 'pauseBreakBtn failed';
  // Unified HiDPI surface sizing, native 1:1 grain overlay & raster micro-benchmark guardrail
  const zenEl = document.getElementById('zenCanvas');
  if (zenEl.width * zenEl.height > 640 * 360 * 1.05) return 'zenCanvas 720p buffer too large: ' + zenEl.width + 'x' + zenEl.height;
  const hi4k = window.RestPulseRender.resolveSurfaceSize({ mode: 'atmosphere', metrics: { width: 1920, height: 1080, dpr: 2 } });
  if (hi4k.bufW !== 1600 || hi4k.bufH !== 900) return '4K atmosphere surface mismatch: ' + hi4k.bufW + 'x' + hi4k.bufH;
  const crisp4k = window.RestPulseRender.resolveSurfaceSize({ mode: 'crisp', metrics: { width: 1920, height: 1080, dpr: 2 } });
  if (crisp4k.bufW !== 3840 || crisp4k.bufH !== 2160) return '4K crisp surface mismatch: ' + crisp4k.bufW + 'x' + crisp4k.bufH;
  const grainEl = document.getElementById('washiGrain');
  if (!grainEl || !grainEl.style.backgroundImage.includes('data:image/png')) return 'washiGrain missing native PNG tile';
  const zenCtx = zenEl.getContext('2d');
  const t0 = performance.now();
  for (let i = 0; i < 12; i++) { window.RestPulseZen.renderFrame(0.041); zenCtx.getImageData(0, 0, 2, 2); }
  const msPerFrame = (performance.now() - t0) / 12;
  if (msPerFrame > 8.0) return 'zenCanvas too slow: ' + msPerFrame.toFixed(2) + 'ms/frame';
  return 'OK';
})()
""",
    },
    {
        "name": "break-strict",
        "file": "break.html",
        "width": 1280,
        "height": 720,
        "config": {**BASE_CFG, "theme": "dark", "locale": "en", "strict_mode": True},
        "state": {
            "phase": "breaking",
            "remaining_secs": 480,
            "total_secs": 600,
            "paused": False,
            "strict_mode": True,
            "cooldown_remaining_secs": 0,
            "break_elapsed_secs": 120,
            "breath_guide_enabled": True,
            "snooze_minutes": 5,
            "chime_enabled": True,
            "adaptive_luminance": True,
            "theme": "dark",
            "resolved_theme": "dark",
            "ambient_luminance": 0.14,
            "locale": "en",
            "custom_message": "",
            "is_preview": False,
            "cycles_completed": 2,
        },
        "assert_js": """
(() => {
  const isHidden = id => document.getElementById(id).classList.contains('hidden');
  if (isHidden('strictUnlockBtn')) return 'strictUnlockBtn should be visible';
  if (!isHidden('floatingActions') || !isHidden('normalActions')) return 'actions must be hidden when strict locked';
  if (isHidden('shortcutHint')) return 'shortcutHint should be visible in strict mode';
  if (isHidden('breathGuideOrb')) return 'breathGuideOrb should be visible when breath_guide_enabled is true';
  return 'OK';
})()
""",
    },
    {
        "name": "break-preview",
        "file": "break.html",
        "width": 1280,
        "height": 720,
        "config": {**BASE_CFG, "theme": "light", "locale": "en"},
        "state": {
            "phase": "working",
            "remaining_secs": 1500,
            "total_secs": 1800,
            "paused": False,
            "strict_mode": False,
            "cooldown_remaining_secs": 0,
            "break_elapsed_secs": 0,
            "breath_guide_enabled": False,
            "snooze_minutes": 5,
            "chime_enabled": True,
            "adaptive_luminance": True,
            "theme": "light",
            "resolved_theme": "light",
            "locale": "en",
            "custom_message": "",
            "is_preview": True,
            "cycles_completed": 1,
        },
        "assert_js": """
(() => {
  const isHidden = id => document.getElementById(id).classList.contains('hidden');
  if (isHidden('previewActions')) return 'previewActions must be visible in preview';
  if (!isHidden('floatingActions') || !isHidden('cooldownPill')) return 'exit actions & cooldown must be hidden in preview';
  if (document.getElementById('breakCountdown').textContent !== '10:00') return 'preview should show exact break_minutes';
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
  if (!window.__TAURI_CALLS__.some(c => c.cmd === 'close_preview')) return 'Escape in preview did not invoke close_preview';
  return 'OK';
})()
""",
    },
    {
        "name": "orb-prebreak",
        "file": "orb.html",
        "width": 120,
        "height": 146,
        "config": {**BASE_CFG, "theme": "auto", "locale": "en"},
        "state": {
            "phase": "working",
            "remaining_secs": 42,
            "total_secs": 1800,
            "paused": False,
            "strict_mode": False,
            "cooldown_remaining_secs": 0,
            "micro_break_remaining_secs": 0,
            "pre_break_notify_secs": 60,
            "snooze_minutes": 5,
            "adaptive_luminance": True,
            "ambient_luminance": 0.14,
            "ambient_rgb": [24, 34, 44],
            "theme": "auto",
            "resolved_theme": "dark",
            "locale": "en",
            "custom_message": "",
            "is_preview": False,
            "has_note": True,
            "note_open": False,
            "update_available": "0.3.8",
            "cycles_completed": 2,
        },
        "before_capture_js": "document.body.style.setProperty('background', '#141a22', 'important');",
        "assert_js": """
(() => {
  const shell = document.getElementById('orbShell');
  const btn = document.getElementById('orbNoteBtn');
  const dot = document.getElementById('orbNoteDot');
  const r = shell.getBoundingClientRect();
  const b = btn.getBoundingClientRect();
  if (Math.round(r.width) !== 76 || Math.round(r.height) !== 76) return 'expected 76x76 orb, got ' + r.width + 'x' + r.height;
  if (shell.textContent.trim() !== '') return 'orb must not show countdown digits or text';
  if (shell.querySelectorAll('line').length !== 0) return 'orb must not have dial tick marks';
  if (document.documentElement.getAttribute('data-orb-mode') !== 'prebreak') return 'expected prebreak orb mode';
  if (btn.classList.contains('hidden')) return 'orbNoteBtn must be visible in prebreak mode';
  if (!btn.classList.contains('has-note')) return 'orbNoteBtn should indicate non-empty note';
  if (!dot || dot.classList.contains('hidden')) return 'orbNoteDot should be visible when has_note is true';
  if (b.height < 26 || b.height > 34) return 'orbNoteBtn height inflated: ' + b.height;
  if (b.top < r.bottom) return 'orbNoteBtn must sit below orbShell';
  if (b.left < 4 || b.right > 116 || b.top < 96 || b.bottom > 134) return 'orbNoteBtn outside XFixes hit rect (4,96,112,38): ' + JSON.stringify(b);
  if (!window.RestPulseRender || typeof window.RestPulseRender.createFrameLoop !== 'function') return 'missing RestPulseRender in orb.html';
  if (!getComputedStyle(document.documentElement).getPropertyValue('--glass-frosted').trim()) return 'missing frosted glass token';
  btn.click();
  if (!window.__TAURI_CALLS__.some(c => c.cmd === 'toggle_note' && c.args && c.args.holdBreak === true)) return 'orbNoteBtn click did not invoke toggle_note(holdBreak=true)';
  return 'OK';
})()
""",
    },
    {
        "name": "orb-micro",
        "file": "orb.html",
        "width": 104,
        "height": 104,
        "config": {**BASE_CFG, "theme": "auto", "locale": "en"},
        "state": {
            "phase": "working",
            "remaining_secs": 1185,
            "total_secs": 1800,
            "paused": False,
            "strict_mode": False,
            "cooldown_remaining_secs": 0,
            "micro_break_remaining_secs": 15,
            "pre_break_notify_secs": 60,
            "snooze_minutes": 5,
            "adaptive_luminance": True,
            "ambient_luminance": 0.82,
            "ambient_rgb": [235, 214, 192],
            "theme": "auto",
            "resolved_theme": "light",
            "locale": "en",
            "custom_message": "",
            "is_preview": False,
            "cycles_completed": 2,
        },
        "before_capture_js": "document.body.style.setProperty('background', '#e9d6be', 'important');",
        "assert_js": """
(() => {
  const shell = document.getElementById('orbShell');
  const btn = document.getElementById('orbNoteBtn');
  const r = shell.getBoundingClientRect();
  if (Math.round(r.width) !== 76 || Math.round(r.height) !== 76) return 'expected 76x76 orb';
  if (document.documentElement.getAttribute('data-orb-mode') !== 'micro') return 'expected micro orb mode';
  if (!btn.classList.contains('hidden')) return 'orbNoteBtn must be hidden in micro mode';
  if (shell.textContent.trim() !== '') return 'micro orb must not show digits';
  if (document.documentElement.getAttribute('data-effective-theme') !== 'light') return 'expected light adaptive theme over warm bright background';
  return 'OK';
})()
""",
    },
    {
        "name": "note-prebreak",
        "file": "note.html",
        "width": 320,
        "height": 228,
        "config": {**BASE_CFG, "theme": "dark", "locale": "en"},
        "state": {
            "phase": "working",
            "remaining_secs": 0,
            "total_secs": 1800,
            "paused": False,
            "strict_mode": False,
            "cooldown_remaining_secs": 0,
            "break_hold": True,
            "break_waiting_on_hold": True,
            "has_note": True,
            "note_open": True,
            "adaptive_luminance": True,
            "ambient_rgb": [22, 30, 36],
            "theme": "dark",
            "resolved_theme": "dark",
            "locale": "en",
            "custom_message": "",
            "is_preview": False,
            "cycles_completed": 2,
        },
        "notes": {
            "current": "Check Arch deps_hash cache hit and verify pill debounce.",
            "updated_at_ms": 1735451940000,
            "has_content": True,
            "history": [],
        },
        "assert_js": """
(() => {
  const input = document.getElementById('noteInput');
  if (!input.value.includes('deps_hash')) return 'noteInput should hydrate existing persistent note';
  if (document.getElementById('holdBadge').classList.contains('hidden')) return 'holdBadge should be visible when holding break';
  if (!document.getElementById('holdBadge').classList.contains('waiting')) return 'holdBadge should show waiting state at 00:00';
  if (document.getElementById('holdConfirmGroup').classList.contains('hidden')) return 'holdConfirmGroup should be visible during break hold';
  input.value = 'Check Arch deps_hash cache hit + test tray note toggle';
  input.dispatchEvent(new Event('input'));
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', ctrlKey: true }));
  if (!window.__TAURI_CALLS__.some(c => c.cmd === 'close_note_window' && c.args && c.args.text.includes('tray note toggle'))) return 'Ctrl+Enter did not flush and fold via close_note_window';
  if (!input.value.includes('tray note toggle')) return 'Ctrl+Enter must preserve note text instead of clearing';
  return 'OK';
})()
""",
    },
    {
        "name": "note-working",
        "file": "note.html",
        "width": 320,
        "height": 228,
        "config": {**BASE_CFG, "theme": "light", "locale": "en"},
        "state": {
            "phase": "working",
            "remaining_secs": 1800,
            "total_secs": 1800,
            "paused": False,
            "strict_mode": False,
            "cooldown_remaining_secs": 0,
            "break_hold": False,
            "break_waiting_on_hold": False,
            "has_note": True,
            "note_open": True,
            "adaptive_luminance": True,
            "ambient_rgb": [235, 218, 196],
            "theme": "light",
            "resolved_theme": "light",
            "locale": "en",
            "custom_message": "",
            "is_preview": False,
            "cycles_completed": 3,
        },
        "notes": {
            "current": "Resume tracing windows.rs scale_factor clamping",
            "updated_at_ms": 1735451940000,
            "has_content": True,
            "history": [
                {"text": "Double-check macOS universal dmg upload", "timestamp_ms": 1735448000000},
                {"text": "Clean up stale tag caches", "timestamp_ms": 1735444000000},
            ],
        },
        "assert_js": """
(() => {
  const input = document.getElementById('noteInput');
  if (!document.getElementById('holdBadge').classList.contains('hidden')) return 'holdBadge should be hidden outside break hold';
  if (!document.getElementById('holdConfirmGroup').classList.contains('hidden')) return 'holdConfirmGroup should be hidden outside break hold';
  if (!input.value.includes('scale_factor')) return 'noteInput text mismatch';
  if (document.getElementById('historyToggleBtn').classList.contains('hidden')) return 'historyToggleBtn should be visible with cleared history';
  document.getElementById('historyToggleBtn').click();
  const items = document.querySelectorAll('#historyList .note-history-item');
  if (items.length !== 2) return 'expected 2 history items';
  items[0].click();
  if (!window.__TAURI_CALLS__.some(c => c.cmd === 'restore_note_history' && c.args && c.args.index === 0)) return 'history click did not invoke restore_note_history';
  document.getElementById('clearNoteBtn').click();
  if (!window.__TAURI_CALLS__.some(c => c.cmd === 'clear_note')) return 'clearNoteBtn did not invoke clear_note';
  document.getElementById('closeNoteBtn').click();
  if (!window.__TAURI_CALLS__.some(c => c.cmd === 'close_note_window')) return 'closeNoteBtn did not invoke close_note_window';
  return 'OK';
})()
""",
    },
    {
        "name": "pill-paused",
        "file": "pill.html",
        "width": 216,
        "height": 70,
        "config": {**BASE_CFG, "theme": "light", "locale": "en"},
        "state": {
            "phase": "breaking",
            "remaining_secs": 318,
            "total_secs": 600,
            "paused": True,
            "strict_mode": False,
            "cooldown_remaining_secs": 0,
            "micro_break_remaining_secs": 0,
            "snooze_minutes": 5,
            "adaptive_luminance": True,
            "ambient_rgb": [235, 214, 192],
            "theme": "light",
            "resolved_theme": "light",
            "locale": "en",
            "custom_message": "",
            "is_preview": False,
            "cycles_completed": 2,
        },
        "assert_js": """
(() => {
  if (document.getElementById('pillTime').textContent !== '05:18') return 'pillTime mismatch';
  document.getElementById('pillPrimaryBtn').click();
  document.getElementById('pillSecondaryBtn').click();
  if (!window.__TAURI_CALLS__.some(x => x.cmd === 'toggle_pause')) return 'pill primary did not invoke toggle_pause';
  if (!window.__TAURI_CALLS__.some(x => x.cmd === 'skip_phase' && x.args.force === true)) return 'pill secondary did not invoke forced skip_phase';
  return 'OK';
})()
""",
    },
    {
        "name": "tray-light",
        "file": "tray.html",
        "width": 240,
        "height": 306,
        "config": {**BASE_CFG, "theme": "auto", "locale": "en"},
        "state": {
            "phase": "working",
            "remaining_secs": 216,
            "total_secs": 1800,
            "paused": False,
            "strict_mode": False,
            "cooldown_remaining_secs": 0,
            "micro_break_remaining_secs": 0,
            "snooze_minutes": 5,
            "adaptive_luminance": True,
            "ambient_luminance": 0.82,
            "ambient_rgb": [235, 218, 196],
            "theme": "auto",
            "resolved_theme": "light",
            "locale": "en",
            "custom_message": "",
            "is_preview": False,
            "has_note": True,
            "note_open": False,
            "update_available": "0.3.8",
            "cycles_completed": 2,
        },
        "before_capture_js": "document.body.style.setProperty('background', '#ebe2d2', 'important');",
        "assert_js": """
(() => {
  if (document.getElementById('trayTime').textContent !== '03:36') return 'trayTime mismatch';
  if (document.getElementById('trayPhaseLabel').textContent !== 'Work') return 'trayPhaseLabel mismatch';
  const cardBg = getComputedStyle(document.getElementById('trayCard')).backgroundColor;
  if (cardBg.startsWith('rgba(')) return 'trayCard surface should be opaque, got ' + cardBg;
  const noteBtn = document.getElementById('trayNoteBtn');
  if (!noteBtn || noteBtn.disabled) return 'trayNoteBtn should be enabled during work';
  if (document.getElementById('trayNoteDot').classList.contains('hidden')) return 'trayNoteDot should be visible when has_note is true';
  if (document.getElementById('trayUpdateDot').classList.contains('hidden')) return 'trayUpdateDot should be visible when update_available is set';
  const quitBtn = document.getElementById('trayQuitBtn');
  window.RestPulseTooltip.show(quitBtn);
  const tip = document.querySelector('.rp-tooltip');
  if (!tip || !tip.classList.contains('visible') || tip.textContent !== 'Quit') return 'custom tooltip failed';
  const tipStyle = getComputedStyle(tip);
  if (tipStyle.transitionProperty.includes('left') || tipStyle.transitionProperty.includes('top')) return 'tooltip must not transition left/top position';
  if (!tip.style.left || !tip.style.top) return 'tooltip should position via instant left/top';
  window.RestPulseTooltip.hide();
  noteBtn.click();
  if (!window.__TAURI_CALLS__.some(x => x.cmd === 'toggle_note')) return 'trayNoteBtn did not invoke toggle_note';
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
  if (!window.__TAURI_CALLS__.some(x => x.cmd === 'close_tray_menu')) return 'Escape did not invoke close_tray_menu';
  return 'OK';
})()
""",
    },
    {
        "name": "tray-dark-locked",
        "file": "tray.html",
        "width": 240,
        "height": 306,
        "config": {**BASE_CFG, "theme": "auto", "locale": "en", "strict_mode": True},
        "state": {
            "phase": "breaking",
            "remaining_secs": 540,
            "total_secs": 600,
            "paused": False,
            "strict_mode": True,
            "cooldown_remaining_secs": 0,
            "micro_break_remaining_secs": 0,
            "snooze_minutes": 5,
            "adaptive_luminance": True,
            "ambient_luminance": 0.14,
            "ambient_rgb": [22, 32, 38],
            "theme": "auto",
            "resolved_theme": "dark",
            "locale": "en",
            "custom_message": "",
            "is_preview": False,
            "has_note": True,
            "note_open": False,
            "update_available": "0.3.8",
            "cycles_completed": 2,
        },
        "before_capture_js": "document.body.style.setProperty('background', '#131920', 'important');",
        "assert_js": """
(() => {
  if (document.getElementById('trayTime').textContent !== '09:00') return 'trayTime mismatch';
  if (!document.getElementById('trayPauseBtn').disabled) return 'pause must be disabled under strict break';
  if (!document.getElementById('traySkipBtn').disabled) return 'skip must be disabled under strict break';
  if (!document.getElementById('trayResetBtn').disabled) return 'reset must be disabled under strict break';
  if (!document.getElementById('trayNoteBtn').disabled) return 'note must be disabled during active break';
  if (document.getElementById('traySettingsBtn').disabled) return 'settings must stay enabled';
  return 'OK';
})()
""",
    },
]


class QuietHandler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, format, *args):  # noqa: A002
        pass


def start_ui_server():
    handler = functools.partial(QuietHandler, directory=str(UI_DIR))
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    return server, server.server_address[1]


def build_mock_script(cfg: dict, state: dict, notes: dict | None = None, update: dict | None = None) -> str:
    notes_payload = notes or {"current": "", "updated_at_ms": 0, "has_content": False, "history": []}
    update_payload = update or {
        "current_version": APP_VERSION,
        "stage": "idle",
        "latest_version": None,
        "release_url": "https://github.com/Sightward/Timer/releases/latest",
        "asset_name": None,
        "asset_url": None,
        "asset_size": 0,
        "asset_sha256": None,
        "downloaded_bytes": 0,
        "total_bytes": 0,
        "can_auto_install": True,
        "requires_elevation": False,
        "error": None,
    }
    return f"""
(() => {{
  const __cfg = {json.dumps(cfg)};
  const __state = {json.dumps(state)};
  const __notes = {json.dumps(notes_payload)};
  const __update = {json.dumps(update_payload)};
  window.__TAURI_CALLS__ = [];
  let seed = 0.27;
  Math.random = () => {{
    seed = (seed * 9301 + 49297) % 233280;
    return seed / 233280;
  }};
  window.__TAURI__ = {{
    core: {{
      invoke: async (cmd, args) => {{
        window.__TAURI_CALLS__.push({{ cmd, args }});
        if (cmd === "get_config") return __cfg;
        if (cmd === "get_state") return __state;
        if (cmd === "get_notes") return __notes;
        if (cmd === "get_update_status") return __update;
        if (cmd === "check_for_updates") return {{ ...__update, stage: "up_to_date" }};
        if (cmd === "install_update") return {{ ...__update, stage: "downloading" }};
        if (cmd === "open_release_page") return null;
        if (cmd === "toggle_note") return __notes;
        if (cmd === "update_note") return {{ ...__notes, current: args?.text ?? __notes.current, has_content: Boolean((args?.text ?? __notes.current).trim()) }};
        if (cmd === "clear_note") return {{ ...__notes, current: "", has_content: false }};
        if (cmd === "restore_note_history") return {{ ...__notes, current: (__notes.history[args?.index || 0]?.text) || "", has_content: true }};
        return __state;
      }},
    }},
    event: {{
      listen: async () => () => {{}},
    }},
  }};
}})();
"""


def assert_non_blank(pixbuf, name: str) -> None:
    pixels = pixbuf.get_pixels()
    sample = pixels[:: max(1, len(pixels) // 4096)]
    if len(set(sample)) < 6:
        raise RuntimeError(f"snapshot {name} appears blank or single-color")


def capture_scenario(sc: dict, port: int) -> Path:
    ucm = WebKit2.UserContentManager()
    script = WebKit2.UserScript(
        build_mock_script(sc["config"], sc["state"], sc.get("notes"), sc.get("update")),
        WebKit2.UserContentInjectedFrames.TOP_FRAME,
        WebKit2.UserScriptInjectionTime.START,
        None,
        None,
    )
    ucm.add_script(script)

    win = Gtk.OffscreenWindow()
    wv = WebKit2.WebView.new_with_user_content_manager(ucm)
    wv.set_size_request(sc["width"], sc["height"])
    win.add(wv)
    win.show_all()

    out_path = OUT_DIR / f"{sc['name']}.png"
    result = {"ok": False, "error": None, "timed_out": False, "load_ms": 0.0}
    t_start = None
    started = time.perf_counter()

    def on_assert_done(view, res):
        try:
            val = view.evaluate_javascript_finish(res)
            msg = val.to_string()
            if msg != "OK":
                raise RuntimeError(f"DOM assertion failed: {msg}")
            result["ok"] = True
        except Exception as exc:  # noqa: BLE001
            result["error"] = exc
        finally:
            win.destroy()
            Gtk.main_quit()

    def do_capture():
        # Capture screenshot first (before interactive clicks mutate DOM), then run DOM assertions.
        try:
            pb = win.get_pixbuf()
            if pb is None:
                raise RuntimeError("win.get_pixbuf() returned None")
            if pb.get_width() != sc["width"] or pb.get_height() != sc["height"]:
                raise RuntimeError(
                    f"unexpected size {pb.get_width()}x{pb.get_height()} != {sc['width']}x{sc['height']}"
                )
            assert_non_blank(pb, sc["name"])
            pb.savev(str(out_path), "png", [], [])
        except Exception as exc:  # noqa: BLE001
            result["error"] = exc
            win.destroy()
            Gtk.main_quit()
            return False

        if sc.get("assert_js"):
            wv.evaluate_javascript(sc["assert_js"], -1, None, None, None, on_assert_done)
        else:
            result["ok"] = True
            win.destroy()
            Gtk.main_quit()
        return False

    def on_load(_view, ev):
        nonlocal t_start, timer_id
        if ev == WebKit2.LoadEvent.FINISHED:
            if t_start is None:
                # Isolate WebKit process startup from the page load budget.
                t_start = time.perf_counter()
                print(f"WebKit startup {sc['name']}: {(t_start - started) * 1000:.0f}ms", flush=True)
                GLib.source_remove(timer_id)
                timer_id = GLib.timeout_add(8000, on_timeout)
                wv.load_uri(f"http://127.0.0.1:{port}/{sc['file']}")
                return
            result["load_ms"] = (time.perf_counter() - t_start) * 1000.0
            if sc.get("before_capture_js"):
                def run_prep():
                    wv.evaluate_javascript(sc["before_capture_js"], -1, None, None, None, None)
                    delay = 920 if sc["file"] == "orb.html" else 260
                    GLib.timeout_add(delay, do_capture)
                    return False

                GLib.timeout_add(360, run_prep)
            else:
                delay = 1950 if sc["file"] == "break.html" else 650
                GLib.timeout_add(delay, do_capture)

    def on_timeout():
        result["timed_out"] = True
        stage = "WebKit startup" if t_start is None else "page load or capture"
        result["error"] = TimeoutError(f"{stage} timed out for {sc['name']}")
        win.destroy()
        Gtk.main_quit()
        return False

    wv.connect("load-changed", on_load)
    timer_id = GLib.timeout_add(20000, on_timeout)
    wv.load_uri("about:blank")
    Gtk.main()
    if not result["timed_out"]:
        GLib.source_remove(timer_id)

    if not result["ok"]:
        raise RuntimeError(f"failed scenario {sc['name']}: {result['error']}")
    if result["load_ms"] > 2500.0:
        raise RuntimeError(f"scenario {sc['name']} load latency {result['load_ms']:.0f}ms exceeded 2500ms budget")
    return out_path, result["load_ms"]


def main() -> int:
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    server, port = start_ui_server()
    try:
        for sc in SCENARIOS:
            path, load_ms = capture_scenario(sc, port)
            print(
                f"OK  {sc['name']:18s} {sc['width']:4d}x{sc['height']:<4d} "
                f"({load_ms:5.0f}ms) -> {path.relative_to(ROOT)}"
            )
    finally:
        server.shutdown()
    return 0


if __name__ == "__main__":
    sys.exit(main())
