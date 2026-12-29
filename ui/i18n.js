(() => {
  const LANGUAGES = [
    { code: "auto", label: "Auto" },
    { code: "en", label: "English" },
    { code: "de", label: "Deutsch" },
    { code: "es", label: "Español" },
    { code: "fr", label: "Français" },
    { code: "it", label: "Italiano" },
    { code: "ja", label: "日本語" },
    { code: "ko", label: "한국어" },
    { code: "nl", label: "Nederlands" },
    { code: "pl", label: "Polski" },
    { code: "pt", label: "Português" },
    { code: "ru", label: "Русский" },
    { code: "tr", label: "Türkçe" },
    { code: "vi", label: "Tiếng Việt" },
    { code: "zh-CN", label: "简体中文" },
    { code: "zh-TW", label: "繁體中文" },
  ];

  const SUPPORTED = new Set(LANGUAGES.map((l) => l.code).filter((c) => c !== "auto"));
  const CACHE = Object.create(null);

  function normalize(raw) {
    if (!raw) return "en";
    const s = String(raw).trim().replace(/_/g, "-").toLowerCase();
    if (!s || s === "auto") return "en";
    if (s === "zh-tw" || s === "zh-hk" || s === "zh-mo" || s.startsWith("zh-hant")) {
      return "zh-TW";
    }
    if (s.startsWith("zh")) return "zh-CN";
    const base = s.split("-")[0];
    return SUPPORTED.has(base) ? base : "en";
  }

  function resolve(locale) {
    if (!locale || locale === "auto") {
      return normalize(navigator.language || "en");
    }
    return normalize(locale);
  }

  async function fetchBundle(code) {
    if (CACHE[code]) return CACHE[code];
    try {
      const res = await fetch(`./locales/${code}.json`);
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      CACHE[code] = await res.json();
    } catch (err) {
      console.error(`failed to load locale ${code}:`, err);
      CACHE[code] = CACHE.en || {};
    }
    return CACHE[code];
  }

  async function load(locale) {
    const code = resolve(locale);
    if (!CACHE.en) await fetchBundle("en");
    if (code !== "en") await fetchBundle(code);
    return code;
  }

  function t(locale, key) {
    const code = resolve(locale);
    const dict = CACHE[code] || CACHE.en || {};
    return dict[key] ?? (CACHE.en && CACHE.en[key]) ?? key;
  }

  function applyDOM(locale) {
    const code = resolve(locale);
    document.documentElement.lang = code;
    document.querySelectorAll("[data-i18n]").forEach((el) => {
      el.textContent = t(code, el.dataset.i18n);
    });
    document.querySelectorAll("[data-i18n-title]").forEach((el) => {
      el.dataset.tip = t(code, el.dataset.i18nTitle);
    });
    document.querySelectorAll("[data-i18n-placeholder]").forEach((el) => {
      el.placeholder = t(code, el.dataset.i18nPlaceholder);
    });
    document.querySelectorAll("[data-i18n-aria]").forEach((el) => {
      el.setAttribute("aria-label", t(code, el.dataset.i18nAria));
    });
    return code;
  }

  window.RestPulseI18n = { LANGUAGES, resolve, load, t, applyDOM };
})();
