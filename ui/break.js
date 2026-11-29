(() => {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;

  const RING_RADIUS = 112;
  const RING_CIRCUMFERENCE = 2 * Math.PI * RING_RADIUS;

  const ringEl = document.getElementById("ringProgress");
  const countdownEl = document.getElementById("breakCountdown");
  const sublabelEl = document.getElementById("breakSublabel");
  const headlineEl = document.getElementById("breakHeadline");
  const badgeIconEl = document.getElementById("badgeIcon");
  const badgeTextEl = document.getElementById("badgeText");

  const normalActionsEl = document.getElementById("normalActions");
  const previewActionsEl = document.getElementById("previewActions");
  const strictNoticeEl = document.getElementById("strictNotice");
  const snoozeBtn = document.getElementById("snoozeBtn");
  const snoozeTextEl = document.getElementById("snoozeText");
  const skipBtn = document.getElementById("skipBtn");
  const closePreviewBtn = document.getElementById("closePreviewBtn");
  const mindfulItems = Array.from(document.querySelectorAll("#mindfulStrip .mindful-item"));

  ringEl.style.strokeDasharray = `${RING_CIRCUMFERENCE}`;
  ringEl.style.strokeDashoffset = "0";

  const ICONS = {
    droplet: '<path d="M12 2.69l5.66 5.66a8 8 0 1 1-11.31 0z"/>',
    lock: '<rect width="18" height="11" x="3" y="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/>',
    eye: '<path d="M2 12s3-7 10-7 10 7 10 7-3 7-10 7-10-7-10-7Z"/><circle cx="12" cy="12" r="3"/>',
  };

  let activeMindful = 0;
  let previewBreakMinutes = 10;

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

  function renderSnapshot(snap) {
    applyTheme(snap.theme);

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
      strictNoticeEl.classList.add("hidden");
      previewActionsEl.classList.remove("hidden");
      return;
    }

    previewActionsEl.classList.add("hidden");
    sublabelEl.textContent = `→ ${formatResumeTime(snap.remaining_secs)}`;

    if (snap.strict_mode) {
      badgeIconEl.innerHTML = ICONS.lock;
      badgeTextEl.textContent = "严格";
      normalActionsEl.classList.add("hidden");
      strictNoticeEl.classList.remove("hidden");
    } else {
      badgeIconEl.innerHTML = ICONS.droplet;
      badgeTextEl.textContent = "休息";
      snoozeTextEl.textContent = `+${snap.snooze_minutes}m`;
      normalActionsEl.classList.remove("hidden");
      strictNoticeEl.classList.add("hidden");
    }
  }

  snoozeBtn.addEventListener("click", async () => {
    try {
      await invoke("snooze_break");
    } catch (err) {
      console.error("snooze_break failed:", err);
    }
  });

  skipBtn.addEventListener("click", async () => {
    try {
      await invoke("skip_phase", { force: false });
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

  // Emergency exit shortcut for strict mode: Ctrl+Shift+Alt+E
  window.addEventListener("keydown", async (e) => {
    if (e.ctrlKey && e.shiftKey && e.altKey && e.key.toLowerCase() === "e") {
      e.preventDefault();
      try {
        await invoke("skip_phase", { force: true });
      } catch (err) {
        console.error("emergency skip failed:", err);
      }
    }
  });

  async function init() {
    setInterval(rotateMindful, 8000);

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
