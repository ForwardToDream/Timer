(() => {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;
  const I18n = window.RestPulseI18n;
  const { isMac, pad, renderKeycaps, applyEffectiveTheme } = window.RestPulseShared;

  const triggerBtn = document.getElementById("noteTrigger");
  const composeCard = document.getElementById("composeCard");
  const recallCard = document.getElementById("recallCard");
  const holdBadge = document.getElementById("holdBadge");
  const noteInput = document.getElementById("noteInput");
  const submitHint = document.getElementById("submitHint");
  const cancelComposeBtn = document.getElementById("cancelComposeBtn");
  const saveComposeBtn = document.getElementById("saveComposeBtn");
  const recallBody = document.getElementById("recallBody");
  const historyList = document.getElementById("historyList");
  const historyToggleBtn = document.getElementById("historyToggleBtn");
  const copyNoteBtn = document.getElementById("copyNoteBtn");
  const copyNoteIcon = document.getElementById("copyNoteIcon");
  const closeRecallBtn = document.getElementById("closeRecallBtn");

  const COPY_SVG =
    '<rect width="14" height="14" x="8" y="8" rx="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/>';
  const CHECK_PATH = '<polyline points="20 6 9 17 4 12"/>';

  let activeLocale = "en";
  let currentMode = "trigger";
  let latestNotes = [];
  let copyTimer = null;

  submitHint.innerHTML = renderKeycaps(isMac ? ["⌘", "↵"] : ["Ctrl", "↵"]);

  function formatTime(ms) {
    if (!ms) return "";
    const d = new Date(ms);
    return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
  }

  function flashCopyFeedback() {
    copyNoteIcon.innerHTML = CHECK_PATH;
    if (copyTimer) clearTimeout(copyTimer);
    copyTimer = setTimeout(() => {
      copyNoteIcon.innerHTML = COPY_SVG;
    }, 1100);
  }

  async function copyText(text) {
    if (!text) return;
    try {
      if (navigator.clipboard && navigator.clipboard.writeText) {
        await navigator.clipboard.writeText(text);
      }
      flashCopyFeedback();
    } catch (_err) {
      // Fallback for restricted clipboard contexts
      flashCopyFeedback();
    }
  }

  function renderNotes(payload) {
    if (!payload) return;
    currentMode = payload.mode || "trigger";
    latestNotes = Array.isArray(payload.notes) ? payload.notes : [];

    triggerBtn.classList.toggle("hidden", currentMode !== "trigger");
    composeCard.classList.toggle("hidden", currentMode !== "compose");
    recallCard.classList.toggle("hidden", currentMode !== "recall");

    if (currentMode === "compose") {
      setTimeout(() => noteInput.focus(), 30);
    }

    if (currentMode === "recall") {
      recallBody.textContent = latestNotes[0]?.text || "";
      const older = latestNotes.slice(1, 5);
      historyToggleBtn.classList.toggle("hidden", older.length === 0);
      historyList.innerHTML = "";
      for (const item of older) {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "note-history-item";
        const spanText = document.createElement("span");
        spanText.className = "note-history-text";
        spanText.textContent = item.text;
        const spanTime = document.createElement("span");
        spanTime.className = "note-history-time tabular";
        spanTime.textContent = formatTime(item.timestamp_ms);
        btn.append(spanText, spanTime);
        btn.addEventListener("click", () => copyText(item.text));
        historyList.appendChild(btn);
      }
    }
  }

  function renderTimerSnap(snap) {
    if (!snap) return;
    applyEffectiveTheme({
      theme: snap.theme,
      resolvedTheme: snap.resolved_theme,
      ambientRgb: snap.ambient_rgb,
      ambientLuminance: snap.ambient_luminance,
      adaptiveEnabled: snap.adaptive_luminance,
    });
    activeLocale = I18n.applyDOM(snap.locale);
    if (holdBadge) {
      holdBadge.classList.toggle("waiting", Boolean(snap.break_waiting_on_hold));
    }
  }

  async function submitCompose() {
    const text = noteInput.value.trim();
    if (!text) {
      await invoke("close_note_window").catch(() => {});
      return;
    }
    try {
      await invoke("save_parked_note", { text });
      noteInput.value = "";
    } catch (err) {
      console.error("save_parked_note failed:", err);
    }
  }

  triggerBtn.addEventListener("click", async () => {
    try {
      const payload = await invoke("set_note_mode", { mode: "compose" });
      renderNotes(payload);
    } catch (err) {
      console.error("set_note_mode failed:", err);
    }
  });

  saveComposeBtn.addEventListener("click", submitCompose);
  cancelComposeBtn.addEventListener("click", () => {
    invoke("close_note_window").catch(() => {});
  });
  closeRecallBtn.addEventListener("click", () => {
    invoke("close_note_window").catch(() => {});
  });

  copyNoteBtn.addEventListener("click", () => {
    copyText(latestNotes[0]?.text || "");
  });

  historyToggleBtn.addEventListener("click", () => {
    const open = historyList.classList.toggle("hidden");
    historyToggleBtn.classList.toggle("active", !open);
  });

  window.addEventListener("keydown", (e) => {
    if (currentMode === "compose") {
      if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
        e.preventDefault();
        submitCompose();
      } else if (e.key === "Escape") {
        e.preventDefault();
        invoke("close_note_window").catch(() => {});
      }
    } else if (currentMode === "recall" && e.key === "Escape") {
      e.preventDefault();
      invoke("close_note_window").catch(() => {});
    }
  });

  async function init() {
    await listen("timer:tick", async (event) => {
      if (event && event.payload) {
        if (I18n.resolve(event.payload.locale) !== activeLocale) {
          await I18n.load(event.payload.locale);
        }
        renderTimerSnap(event.payload);
      }
    });

    await listen("note:update", (event) => {
      if (event && event.payload) {
        renderNotes(event.payload);
      }
    });

    try {
      const [snap, notes] = await Promise.all([invoke("get_state"), invoke("get_notes")]);
      await I18n.load(snap.locale || "auto");
      renderTimerSnap(snap);
      renderNotes(notes);
    } catch (err) {
      console.error("failed to hydrate note window:", err);
    }
  }

  init();
})();
