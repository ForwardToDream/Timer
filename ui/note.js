(() => {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;
  const I18n = window.RestPulseI18n;
  const { isMac, pad, renderKeycaps, applyEffectiveTheme } = window.RestPulseShared;

  const AUTOSAVE_DELAY_MS = 180;

  const holdBadge = document.getElementById("holdBadge");
  const holdConfirmGroup = document.getElementById("holdConfirmGroup");
  const savedIndicator = document.getElementById("savedIndicator");
  const noteInput = document.getElementById("noteInput");
  const submitHint = document.getElementById("submitHint");
  const closeNoteBtn = document.getElementById("closeNoteBtn");
  const doneNoteBtn = document.getElementById("doneNoteBtn");
  const copyNoteBtn = document.getElementById("copyNoteBtn");
  const copyNoteIcon = document.getElementById("copyNoteIcon");
  const clearNoteBtn = document.getElementById("clearNoteBtn");
  const historyToggleBtn = document.getElementById("historyToggleBtn");
  const historyList = document.getElementById("historyList");

  const COPY_SVG =
    '<rect width="14" height="14" x="8" y="8" rx="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/>';
  const CHECK_PATH = '<polyline points="20 6 9 17 4 12"/>';

  let activeLocale = "en";
  let lastSyncedText = "";
  let hasHydrated = false;
  let isHoldingBreak = false;
  let historyItems = [];
  let saveTimer = null;
  let savedHintTimer = null;
  let copyTimer = null;

  submitHint.innerHTML = renderKeycaps(isMac ? ["⌘", "↵"] : ["Ctrl", "↵"]);

  function formatTime(ms) {
    if (!ms) return "";
    const d = new Date(ms);
    return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
  }

  function updateToolStates() {
    const empty = !noteInput.value.trim();
    copyNoteBtn.disabled = empty;
    clearNoteBtn.disabled = empty;
  }

  function flashCopyFeedback() {
    copyNoteIcon.innerHTML = CHECK_PATH;
    if (copyTimer) clearTimeout(copyTimer);
    copyTimer = setTimeout(() => {
      copyNoteIcon.innerHTML = COPY_SVG;
    }, 1100);
  }

  function flashSavedIndicator() {
    if (isHoldingBreak) return;
    savedIndicator.classList.add("visible");
    if (savedHintTimer) clearTimeout(savedHintTimer);
    savedHintTimer = setTimeout(() => {
      savedIndicator.classList.remove("visible");
    }, 1200);
  }

  async function copyText(text) {
    if (!text) return;
    try {
      if (navigator.clipboard && navigator.clipboard.writeText) {
        await navigator.clipboard.writeText(text);
      }
      flashCopyFeedback();
    } catch (_err) {
      flashCopyFeedback();
    }
  }

  function renderHistory() {
    historyToggleBtn.classList.toggle("hidden", historyItems.length === 0);
    if (historyItems.length === 0) {
      historyList.classList.add("hidden");
      historyToggleBtn.classList.remove("active");
    }
    historyList.innerHTML = "";
    historyItems.forEach((item, index) => {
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
      btn.addEventListener("click", () => restoreHistory(index));
      historyList.appendChild(btn);
    });
  }

  function applyNotes(payload, forceReplace = false) {
    if (!payload) return;
    historyItems = Array.isArray(payload.history) ? payload.history : [];
    renderHistory();

    const incoming = typeof payload.current === "string" ? payload.current : "";
    if (forceReplace || !hasHydrated || (noteInput.value === lastSyncedText && incoming !== lastSyncedText)) {
      noteInput.value = incoming;
      lastSyncedText = incoming;
    }
    hasHydrated = true;
    updateToolStates();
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

    isHoldingBreak = Boolean(snap.break_hold);
    holdBadge.classList.toggle("hidden", !isHoldingBreak);
    holdBadge.classList.toggle("waiting", Boolean(snap.break_waiting_on_hold));
    holdConfirmGroup.classList.toggle("hidden", !isHoldingBreak);
    savedIndicator.classList.toggle("hidden", isHoldingBreak);
  }

  async function flushSave(showFeedback = false) {
    if (saveTimer) {
      clearTimeout(saveTimer);
      saveTimer = null;
    }
    const text = noteInput.value;
    if (text === lastSyncedText) return;
    lastSyncedText = text;
    try {
      const updated = await invoke("update_note", { text });
      if (updated) {
        historyItems = Array.isArray(updated.history) ? updated.history : historyItems;
        renderHistory();
      }
      if (showFeedback && text.trim()) {
        flashSavedIndicator();
      }
    } catch (err) {
      console.error("update_note failed:", err);
    }
  }

  function scheduleSave() {
    if (saveTimer) clearTimeout(saveTimer);
    saveTimer = setTimeout(() => {
      flushSave(true);
    }, AUTOSAVE_DELAY_MS);
  }

  async function closeAndKeep() {
    if (saveTimer) {
      clearTimeout(saveTimer);
      saveTimer = null;
    }
    const text = noteInput.value;
    lastSyncedText = text;
    try {
      await invoke("close_note_window", { text });
    } catch (err) {
      console.error("close_note_window failed:", err);
    }
  }

  async function clearCurrentNote() {
    if (saveTimer) {
      clearTimeout(saveTimer);
      saveTimer = null;
    }
    try {
      if (noteInput.value !== lastSyncedText) {
        lastSyncedText = noteInput.value;
        await invoke("update_note", { text: noteInput.value });
      }
      const next = await invoke("clear_note");
      applyNotes(next, true);
      noteInput.focus();
    } catch (err) {
      console.error("clear_note failed:", err);
    }
  }

  async function restoreHistory(index) {
    if (saveTimer) {
      clearTimeout(saveTimer);
      saveTimer = null;
    }
    try {
      if (noteInput.value !== lastSyncedText) {
        lastSyncedText = noteInput.value;
        await invoke("update_note", { text: noteInput.value });
      }
      const next = await invoke("restore_note_history", { index });
      applyNotes(next, true);
      historyList.classList.add("hidden");
      historyToggleBtn.classList.remove("active");
      noteInput.focus();
    } catch (err) {
      console.error("restore_note_history failed:", err);
    }
  }

  noteInput.addEventListener("input", () => {
    updateToolStates();
    scheduleSave();
  });

  noteInput.addEventListener("blur", () => {
    flushSave(false);
  });

  window.addEventListener("focus", () => {
    if (document.activeElement !== noteInput) {
      noteInput.focus();
      const len = noteInput.value.length;
      noteInput.setSelectionRange(len, len);
    }
  });

  window.addEventListener("blur", () => {
    flushSave(false);
  });

  window.addEventListener("pagehide", () => {
    flushSave(false);
  });

  document.addEventListener("visibilitychange", () => {
    if (document.hidden) flushSave(false);
  });

  doneNoteBtn.addEventListener("click", closeAndKeep);
  closeNoteBtn.addEventListener("click", closeAndKeep);
  copyNoteBtn.addEventListener("click", () => {
    copyText(noteInput.value.trim());
  });
  clearNoteBtn.addEventListener("click", clearCurrentNote);

  historyToggleBtn.addEventListener("click", () => {
    const hidden = historyList.classList.toggle("hidden");
    historyToggleBtn.classList.toggle("active", !hidden);
  });

  window.addEventListener("keydown", (e) => {
    if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
      e.preventDefault();
      closeAndKeep();
    } else if (e.key === "Escape") {
      e.preventDefault();
      if (!historyList.classList.contains("hidden")) {
        historyList.classList.add("hidden");
        historyToggleBtn.classList.remove("active");
        return;
      }
      closeAndKeep();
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
        applyNotes(event.payload, false);
      }
    });

    try {
      const [snap, notes] = await Promise.all([invoke("get_state"), invoke("get_notes")]);
      await I18n.load(snap.locale || "auto");
      renderTimerSnap(snap);
      applyNotes(notes, true);
      if (document.hasFocus()) {
        noteInput.focus();
        const len = noteInput.value.length;
        noteInput.setSelectionRange(len, len);
      }
    } catch (err) {
      console.error("failed to hydrate note window:", err);
    }
  }

  init();
})();
