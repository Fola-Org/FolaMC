/* FolaMC web — theme engine.
   Manages: theme (4 M3 schemes + dynamic), mode (light/dark/system),
   contrast. Persists in localStorage, applies the instant you change them —
   the launcher's own "Palette, mode and contrast" settings behaviour. */
(function () {
  "use strict";

  var LS = "folamc-web-appearance";
  var DEFAULTS = { theme: "fola-pink", mode: "system", contrast: 0, seed: "" };

  function load() {
    try {
      var raw = JSON.parse(localStorage.getItem(LS) || "{}");
    } catch (e) { raw = {}; }
    var s = {};
    for (var k in DEFAULTS) s[k] = raw[k] === undefined ? DEFAULTS[k] : raw[k];
    if (["fola-pink", "midnight", "java-blue", "rust-ember", "dynamic"].indexOf(s.theme) < 0) s.theme = DEFAULTS.theme;
    if (["light", "dark", "system"].indexOf(s.mode) < 0) s.mode = DEFAULTS.mode;
    if (typeof s.contrast !== "number" || isNaN(s.contrast)) s.contrast = 0;
    if (s.theme === "dynamic" && !/^#[0-9a-fA-F]{6}$/.test(s.seed || "")) s.seed = "#6750A4";
    return s;
  }

  function save(state) { try { localStorage.setItem(LS, JSON.stringify(state)); } catch (e) {} }

  function isDarkMode(state) {
    if (state.mode === "dark") return true;
    if (state.mode === "light") return false;
    return window.matchMedia("(prefers-color-scheme: dark)").matches;
  }

  /* Apply dynamic scheme roles (custom seed) via the vendored Material
     Color Utilities. Contrast adjustments follow M3: raise/lower key tone. */
  function applyDynamic(state, dark) {
    var roles = window.FOLA_MCU.schemeFromSeed(state.seed, dark);
    var html = document.documentElement;
    var names = ["primary","onPrimary","primaryContainer","onPrimaryContainer","secondary","onSecondary","secondaryContainer","onSecondaryContainer","tertiary","onTertiary","tertiaryContainer","onTertiaryContainer","error","onError","errorContainer","onErrorContainer","surface","onSurface","surfaceVariant","onSurfaceVariant","outline","outlineVariant","inverseSurface","inverseOnSurface","inversePrimary","scrim","shadow","surfaceDim","surfaceBright","surfaceContainerLowest","surfaceContainerLow","surfaceContainer","surfaceContainerHigh","surfaceContainerHighest"];
    names.forEach(function (n) {
      if (!roles[n]) return;
      var prop = "--md-sys-color-" + n.replace(/([A-Z])/g, "-$1").toLowerCase();
      html.style.setProperty(prop, roles[n].toLowerCase());
    });
    html.style.setProperty("--md-sys-color-background", roles.surface.toLowerCase());
    html.style.setProperty("--md-sys-color-on-background", roles.onSurface.toLowerCase());
    html.style.setProperty("--md-sys-color-surface-tint", roles.primary.toLowerCase());
  }

  function apply() {
    var state = load();
    var dark = isDarkMode(state);
    var html = document.documentElement;
    /* a page without the vendored colour engine can't run the dynamic scheme —
       it renders the default theme instead (state keeps the dynamic choice) */
    var effective = state.theme === "dynamic" && !window.FOLA_MCU ? "fola-pink" : state.theme;
    html.setAttribute("data-theme", effective);
    html.setAttribute("data-mode", state.mode);
    html.style.colorScheme = state.mode === "system" ? "light dark" : state.mode;
    /* clear dynamic overrides first so switching away resets */
    for (var i = 0; i < dynamicProps.length; i++) html.style.removeProperty(dynamicProps[i]);
    if (state.theme === "dynamic" && window.FOLA_MCU) applyDynamic(state, dark);
    html.setAttribute("data-contrast", String(state.contrast));
    applyContrast(dark, state);
  }

  var dynamicProps = ["--md-sys-color-primary","--md-sys-color-on-primary","--md-sys-color-primary-container","--md-sys-color-on-primary-container","--md-sys-color-secondary","--md-sys-color-on-secondary","--md-sys-color-secondary-container","--md-sys-color-on-secondary-container","--md-sys-color-tertiary","--md-sys-color-on-tertiary","--md-sys-color-tertiary-container","--md-sys-color-on-tertiary-container","--md-sys-color-error","--md-sys-color-on-error","--md-sys-color-error-container","--md-sys-color-on-error-container","--md-sys-color-surface","--md-sys-color-on-surface","--md-sys-color-surface-variant","--md-sys-color-on-surface-variant","--md-sys-color-outline","--md-sys-color-outline-variant","--md-sys-color-inverse-surface","--md-sys-color-inverse-on-surface","--md-sys-color-inverse-primary","--md-sys-color-scrim","--md-sys-color-shadow","--md-sys-color-surface-dim","--md-sys-color-surface-bright","--md-sys-color-surface-container-lowest","--md-sys-color-surface-container-low","--md-sys-color-surface-container","--md-sys-color-surface-container-high","--md-sys-color-surface-container-highest","--md-sys-color-background","--md-sys-color-on-background","--md-sys-color-surface-tint"];

  /* M3 contrast levels: shift on-surface tone pairs toward stronger pairs.
     Level +1: darker on-colors, lighter surfaces (light) — approximated with
     color-mix; level -1: softer. */
  function applyContrast(dark, state) {
    var html = document.documentElement;
    if (state.contrast === 0) return;
    var boost = state.contrast > 0; // +1 or -1
    var dir = boost ? (dark ? 100 : 0) : (dark ? 0 : 100);
    var mixes = {
      "on-surface": [ "on-surface", "surface" ],
      "on-primary": [ "on-primary", "primary" ],
      "on-secondary-container": [ "on-secondary-container", "secondary-container" ],
      "on-primary-container": [ "on-primary-container", "primary-container" ],
      "on-surface-variant": [ "on-surface-variant", "surface-variant" ]
    };
    Object.keys(mixes).forEach(function (target) {
      var pair = mixes[target];
      var v = "color-mix(in srgb, var(--md-sys-color-" + pair[0] + ") 70%, " + (dir === 100 ? "white" : "black") + ")";
      html.style.setProperty("--md-sys-color-" + target, v);
    });
  }

  function set(patch) {
    var state = load();
    for (var k in patch) state[k] = patch[k];
    save(state);
    apply();
    document.dispatchEvent(new CustomEvent("fola:theme", { detail: state }));
  }

  window.FOLA_THEME = {
    get: load,
    set: set,
    isDark: function () { return isDarkMode(load()); },
    apply: apply
  };

  document.addEventListener("DOMContentLoaded", apply);
  window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", function () {
    if (load().mode === "system") apply();
  });
})();
