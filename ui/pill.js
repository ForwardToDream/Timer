(() => {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;

  const pillTimeEl = document.getElementById("pillTime");
  const pillResumeBtn = document.getElementById("pillResumeBtn");
  const pillEndBtn = document.getElementById("pillEndBtn");

  function pad(n) {
    return String(n).padStart(2, "0");
  }

  function formatMMSS(secs) {
    const s = Math.max(0, Math.floor(secs));
    return `${pad(Math.floor(s / 60))}:${pad(s % 60)}`;
  }

  function renderSnapshot(snap) {
    document.documentElement.setAttribute("data-theme", snap.theme || "auto");
    pillTimeEl.textContent = formatMMSS(snap.remaining_secs);
  }

  pillResumeBtn.addEventListener("click", async () => {
    try {
      await invoke("toggle_pause");
    } catch (err) {
      console.error("pill resume failed:", err);
    }
  });

  pillEndBtn.addEventListener("click", async () => {
    try {
      await invoke("skip_phase", { force: true });
    } catch (err) {
      console.error("pill end break failed:", err);
    }
  });

  async function init() {
    await listen("timer:tick", (event) => {
      if (event && event.payload) {
        renderSnapshot(event.payload);
      }
    });

    try {
      const snap = await invoke("get_state");
      renderSnapshot(snap);
    } catch (err) {
      console.error("failed to hydrate pill:", err);
    }
  }

  init();
})();
