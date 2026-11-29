(() => {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;

  const RING_RADIUS = 112;
  const RING_CIRCUMFERENCE = 2 * Math.PI * RING_RADIUS;

  const ringEl = document.getElementById("ringProgress");
  const countdownEl = document.getElementById("breakCountdown");
  const sublabelEl = document.getElementById("breakSublabel");
  const headlineEl = document.getElementById("breakHeadline");
  const resumePillEl = document.getElementById("resumeTimePill");
  const badgeIconEl = document.getElementById("badgeIcon");
  const badgeTextEl = document.getElementById("badgeText");

  const normalActionsEl = document.getElementById("normalActions");
  const previewActionsEl = document.getElementById("previewActions");
  const strictNoticeEl = document.getElementById("strictNotice");
  const snoozeBtn = document.getElementById("snoozeBtn");
  const skipBtn = document.getElementById("skipBtn");
  const closePreviewBtn = document.getElementById("closePreviewBtn");

  const tipCardEl = document.getElementById("tipCard");
  const tipIconEl = document.getElementById("tipIcon");
  const tipTitleEl = document.getElementById("tipTitle");
  const tipDescEl = document.getElementById("tipDesc");

  ringEl.style.strokeDasharray = `${RING_CIRCUMFERENCE}`;
  ringEl.style.strokeDashoffset = "0";

  const TIPS = [
    {
      title: "补充水分",
      desc: "小口饮用 150–200ml 温水，帮助身体保持专注与循环代谢。",
      svg: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 2.69l5.66 5.66a8 8 0 1 1-11.31 0z"/></svg>',
    },
    {
      title: "20-20-20 护眼法则",
      desc: "把视线从屏幕移开，远眺 6 米外景物至少 20 秒，放松睫状肌。",
      svg: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M2 12s3-7 10-7 10 7 10 7-3 7-10 7-10-7-10-7Z"/><circle cx="12" cy="12" r="3"/></svg>',
    },
    {
      title: "舒展肩颈与脊柱",
      desc: "站起身轻轻向后绕肩 10 次，左右缓慢侧倾拉伸颈部肌群。",
      svg: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="5" r="2"/><path d="M7 21v-6l-2-3 5-3h4l5 3-2 3v6"/></svg>',
    },
    {
      title: "4-4-6 深呼吸",
      desc: "鼻吸 4 秒、屏息 4 秒、缓慢呼气 6 秒，让交感神经平静下来。",
      svg: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M17.7 7.7a2.5 2.5 0 1 1 1.8 4.3H2"/><path d="M9.6 4.6A2 2 0 1 1 11 8H2"/><path d="M12.6 19.4A2 2 0 1 0 14 16H2"/></svg>',
    },
    {
      title: "离开工位走几步",
      desc: "活动下肢与脚踝 1 分钟，改善久坐导致的血液淤积与腰背酸痛。",
      svg: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M13 4v6l4 2"/><circle cx="12" cy="12" r="9"/></svg>',
    },
  ];

  const ICONS = {
    droplet:
      '<path d="M12 2.69l5.66 5.66a8 8 0 1 1-11.31 0z"/>',
    lock:
      '<rect width="18" height="11" x="3" y="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/>',
    eye:
      '<path d="M2 12s3-7 10-7 10 7 10 7-3 7-10 7-10-7-10-7Z"/><circle cx="12" cy="12" r="3"/>',
  };

  let tipIndex = 0;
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

  function renderTip(index) {
    const item = TIPS[index % TIPS.length];
    tipIconEl.innerHTML = item.svg;
    tipTitleEl.textContent = item.title;
    tipDescEl.textContent = item.desc;
  }

  function rotateTip() {
    tipCardEl.classList.add("fading");
    setTimeout(() => {
      tipIndex = (tipIndex + 1) % TIPS.length;
      renderTip(tipIndex);
      tipCardEl.classList.remove("fading");
    }, 320);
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
    headlineEl.textContent = customMsg || "起身活动一下，喝杯温水吧";

    if (snap.is_preview) {
      badgeIconEl.innerHTML = ICONS.eye;
      badgeTextEl.textContent = "预览模式";
      sublabelEl.textContent = "休息界面预览";
      resumePillEl.textContent = `预览休息时长 ${previewBreakMinutes} 分钟`;
      normalActionsEl.classList.add("hidden");
      strictNoticeEl.classList.add("hidden");
      previewActionsEl.classList.remove("hidden");
      return;
    }

    previewActionsEl.classList.add("hidden");
    sublabelEl.textContent = "剩余休息时间";
    resumePillEl.textContent = `将于 ${formatResumeTime(snap.remaining_secs)} 自动恢复工作`;

    if (snap.strict_mode) {
      badgeIconEl.innerHTML = ICONS.lock;
      badgeTextEl.textContent = "严格模式 · 休息中";
      normalActionsEl.classList.add("hidden");
      strictNoticeEl.classList.remove("hidden");
    } else {
      badgeIconEl.innerHTML = ICONS.droplet;
      badgeTextEl.textContent = "休息与饮水时间";
      snoozeBtn.textContent = `延后 ${snap.snooze_minutes} 分钟`;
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
    renderTip(0);
    setInterval(rotateTip, 12000);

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
