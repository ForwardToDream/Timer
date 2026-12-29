(() => {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;
  const I18n = window.RestPulseI18n;
  const { formatMMSS, applyEffectiveTheme } = window.RestPulseShared;

  const pillTimeEl = document.getElementById("pillTime");
  const pillPrimaryBtn = document.getElementById("pillPrimaryBtn");
  const pillSecondaryBtn = document.getElementById("pillSecondaryBtn");

  let activeLocale = "en";

  function renderSnapshot(snap) {
    applyEffectiveTheme({
      theme: snap.theme,
      resolvedTheme: snap.resolved_theme,
      ambientRgb: snap.ambient_rgb,
      adaptiveEnabled: snap.adaptive_luminance,
    });

    const locale = I18n.applyDOM(snap.locale);
    activeLocale = locale;
    const t = (k) => I18n.t(locale, k);

    pillTimeEl.textContent = formatMMSS(snap.remaining_secs);
    pillPrimaryBtn.dataset.tip = t("resumeBreak");
    pillPrimaryBtn.setAttribute("aria-label", t("resumeBreak"));
    pillSecondaryBtn.dataset.tip = t("endBreak");
    pillSecondaryBtn.setAttribute("aria-label", t("endBreak"));
  }

  pillPrimaryBtn.addEventListener("click", async () => {
    try {
      await invoke("toggle_pause");
    } catch (err) {
      console.error("pill resume failed:", err);
    }
  });

  pillSecondaryBtn.addEventListener("click", async () => {
    try {
      await invoke("skip_phase", { force: true });
    } catch (err) {
      console.error("pill end break failed:", err);
    }
  });

  async function init() {
    await listen("timer:tick", async (event) => {
      if (event && event.payload) {
        if (I18n.resolve(event.payload.locale) !== activeLocale) {
          await I18n.load(event.payload.locale);
        }
        renderSnapshot(event.payload);
      }
    });

    try {
      const snap = await invoke("get_state");
      await I18n.load(snap.locale || "auto");
      renderSnapshot(snap);
    } catch (err) {
      console.error("failed to hydrate pill:", err);
    }
  }

  init();
})();
