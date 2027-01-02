/* FolaMC web — the launcher experience.
   Screens: Login → Select Mode → the client (Home, Instances, Discover,
   Skins, Gallery, Servers) with Settings — the web mirror of the real
   launcher shell. State persists in localStorage; theme/appearance state
   lives in theme.js. */
(function () {
  "use strict";

  var D = window.FOLA_DATA;
  var $ = function (s, r) { return (r || document).querySelector(s); };
  var $$ = function (s, r) { return Array.prototype.slice.call((r || document).querySelectorAll(s)); };
  var state = {
    account: null, engine: null, instances: null, servers: null,
    activeTab: "home", memory: 4096, javaPath: "C:\\Program Files\\Java\\jdk-21", beta: false, discordRpc: true
  };
  var LS = "folamc-web-launcher";
  var RUST_INSTANCES = [
    { id: "h1", name: "Horizon — Survival", icon: "⛏", hue: 12, version: "Horizon 0.6", loader: "Rust / Native", last: "today", played: "18 h", memory: 6144, group: "Horizon" },
    { id: "h2", name: "Sunrise Testworld", icon: "☀", hue: 35, version: "Horizon 0.5", loader: "Rust / Native", last: "3 days ago", played: "6 h", memory: 4096, group: "Horizon" },
    { id: "h3", name: "horizon-prepare sandbox", icon: "◆", hue: 0, version: "prepare 0.4", loader: "Tool", last: "yesterday", played: "1 h", memory: 2048, group: "Tools" }
  ];

  /* ---------- storage ---------- */
  function save() {
    try { localStorage.setItem(LS, JSON.stringify(state)); } catch (e) {}
  }
  function load() {
    try {
      var raw = JSON.parse(localStorage.getItem(LS) || "{}");
      for (var k in raw) if (k in state) state[k] = raw[k];
    } catch (e) {}
    if (!Array.isArray(state.instances)) state.instances = null;
    if (!Array.isArray(state.servers)) state.servers = null;
  }

  /* ---------- helpers ---------- */
  function el(html) {
    var t = document.createElement("template");
    t.innerHTML = html.trim();
    return t.content.firstElementChild;
  }
  function snackbar(msg, actionLabel, actionFn) {
    var sb = $("#snackbar");
    if (!sb) return;
    sb.innerHTML = "";
    var span = el('<span class="grow"></span>');
    span.textContent = msg;
    sb.appendChild(span);
    if (actionLabel) {
      var btn = el('<button class="btn btn-text" style="color:var(--md-sys-color-inverse-primary)"></button>');
      btn.textContent = actionLabel;
      btn.onclick = function () { sb.classList.remove("show"); if (actionFn) actionFn(); };
      sb.appendChild(btn);
    }
    sb.classList.add("show");
    clearTimeout(snackbar._t);
    snackbar._t = setTimeout(function () { sb.classList.remove("show"); }, 4200);
  }
  function instances() {
    if (state.engine === "rust") return RUST_INSTANCES;
    return state.instances || D.DEFAULT_INSTANCES;
  }

  /* ---------- navigation: login → mode select → client ---------- */
  function showScreen(id) {
    $$(".screen").forEach(function (s) { s.classList.toggle("active", s.id === id); });
    var shell = $("#shell-frame");
    if (shell) shell.dataset.screen = id;
  }
  function gotoClient(engine) {
    state.engine = engine;
    save();
    syncEngine();
    showScreen("screen-client");
    switchTab(state.activeTab || "home", true);
  }
  $("#btn-ms-signin").addEventListener("click", function () {
    state.account = { name: "xREJENx", type: "Microsoft" };
    save(); syncAccount();
    showScreen("screen-mode");
  });
  $("#btn-login-offline").addEventListener("click", function () {
    var input = $("#offline-name");
    var name = (input.value || "").trim();
    if (!name) { input.focus(); snackbar("Type a player name first."); return; }
    state.account = { name: name, type: "Offline" };
    save(); syncAccount();
    showScreen("screen-mode");
  });
  $("#btn-login-skip").addEventListener("click", function () {
    showScreen("screen-mode");
  });
  $$(".engine-card").forEach(function (card) {
    card.addEventListener("click", function () { gotoClient(card.dataset.engine); });
  });

  function syncAccount() {
    var pill = $("#account-pill");
    if (state.account) {
      pill.textContent = state.account.name;
      pill.classList.add("chip", "tonal-strong");
    } else {
      pill.textContent = "Not signed in";
      pill.classList.remove("tonal-strong");
    }
    var face = $("#rail-face");
    if (face) face.textContent = (state.account ? state.account.name : "?").substring(0, 1).toUpperCase();
  }
  function syncEngine() {
    var isRust = state.engine === "rust";
    var chip = $("#engine-chip");
    chip.textContent = isRust ? "Rust · Horizon" : "Java";
    $("#btn-move-engine .msr").nextSibling.textContent = isRust ? " Move to Java" : " Move to Rust";
    $("#btn-move-engine").lastChild.textContent = isRust ? " Move to Java" : " Move to Rust";
    renderHome();
    renderInstances();
  }

  /* ---------- nav rail ---------- */
  $$(".nav-item[data-tab]").forEach(function (btn) {
    btn.addEventListener("click", function () { switchTab(btn.dataset.tab); });
  });
  function switchTab(tab, silent) {
    state.activeTab = tab;
    $$(".nav-item[data-tab]").forEach(function (b) { b.classList.toggle("active", b.dataset.tab === tab); });
    $$(".screen-area .tab-panel").forEach(function (p) { p.classList.toggle("active", p.id === "panel-" + tab); });
    if (!silent) save();
  }

  /* ---------- home ---------- */
  function tileIconBg(hue) {
    return "background: hsl(" + hue + " 40% 42%); color: #fff;";
  }
  function renderHome() {
    var list = $("#home-instances");
    list.innerHTML = "";
    instances().slice(0, 4).forEach(function (i) {
      var card = el(
        '<div class="card clickable instance-tile" style="background:var(--md-sys-color-surface-container)">' +
        '<div class="top"><div class="icon" style="' + tileIconBg(i.hue) + '">' + i.icon + '</div>' +
        '<div class="meta"><div class="name"></div><div class="sub"></div></div></div>' +
        '<div class="actions"><button class="btn btn-tonal" style="min-height:36px;padding:0 16px"><span class="msr fill">play_arrow</span>Play</button>' +
        '<button class="icon-btn" title="Instance settings"><span class="msr">settings</span></button></div></div>');
      card.querySelector(".name").textContent = i.name;
      card.querySelector(".sub").textContent = i.version + " · " + i.loader + " · played " + i.played;
      card.querySelector(".btn-tonal").addEventListener("click", function (e) { e.stopPropagation(); launch(i.name); });
      card.addEventListener("click", function () { switchTab("instances"); });
      list.appendChild(card);
    });
  }
  function renderNews() {
    var wrap = $("#home-news");
    wrap.innerHTML = "";
    D.NEWS.forEach(function (n) {
      var row = el('<div class="card clickable" style="display:flex;gap:16px;align-items:flex-start">' +
        '<span class="msr fill" style="color:var(--md-sys-color-primary);font-size:22px">' + n.icon + '</span>' +
        '<div class="grow"><div class="small muted" style="font:var(--md-typescale-label-m)"></div>' +
        '<div style="font:var(--md-typescale-title-s);margin:4px 0"></div>' +
        '<div class="small muted"></div></div></div>');
      row.querySelector(".small.muted").textContent = new Date(n.date).toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" }) + " · " + n.tag;
      row.querySelectorAll(".small")[1].textContent = n.body;
      row.querySelector("[style*='title-s']").textContent = n.title;
      wrap.appendChild(row);
    });
  }
  function launch(name) {
    snackbar("Launching " + name + "… (web demo — the launcher does this for real)", "OK", null);
  }

  /* ---------- instances ---------- */
  function renderInstances() {
    var list = instances();
    var groups = {};
    list.forEach(function (i) { (groups[i.group] = groups[i.group] || []).push(i); });
    var wrap = $("#instances-grid");
    wrap.innerHTML = "";
    Object.keys(groups).forEach(function (g) {
      var head = el('<div class="row" style="margin-top:8px"><span class="chip outlined"></span></div>');
      head.querySelector(".chip").textContent = g + " — " + groups[g].length;
      wrap.appendChild(head);
      groups[g].forEach(function (i) {
        var tile = el('<div class="card clickable instance-tile">' +
          '<div class="top"><div class="icon" style="' + tileIconBg(i.hue) + '">' + i.icon + '</div>' +
          '<div class="meta"><div class="name"></div><div class="sub"></div></div></div>' +
          '<div class="actions"><button class="btn btn-filled" style="min-height:36px;padding:0 16px"><span class="msr fill">play_arrow</span>Play</button>' +
          '<button class="icon-btn" title="Edit"><span class="msr">edit</span></button>' +
          '<button class="icon-btn" title="Export"><span class="msr">share</span></button></div></div>');
        tile.querySelector(".name").textContent = i.name;
        tile.querySelector(".sub").textContent = i.version + " · " + i.loader + " · " + i.memory + " MB";
        tile.querySelector(".btn-filled").addEventListener("click", function (e) { e.stopPropagation(); launch(i.name); });
        wrap.appendChild(tile);
      });
    });
  }

  /* ---------- discover ---------- */
  var dState = { source: "Modrinth", tab: 0, sort: 1, q: "" };
  function renderDiscover() {
    var tab = D.DISCOVER[dState.tab];
    var items = tab.items.filter(function (p) {
      if (dState.source !== "All" && p.src !== dState.source) return false;
      if (dState.q && (p.name + " " + p.author + " " + p.desc).toLowerCase().indexOf(dState.q.toLowerCase()) < 0) return false;
      return true;
    });
    if (dState.sort === 1) items = items.slice().sort(function (a, b) { return parseFloat(b.dl) - parseFloat(a.dl); });
    if (dState.sort === 3) items = items.slice().reverse();
    var grid = $("#discover-grid");
    grid.innerHTML = "";
    $("#discover-count").textContent = items.length + " projects";
    items.forEach(function (p) {
      var card = el('<div class="card clickable project-card">' +
        '<div class="p-head"><div class="p-icon" style="background:hsl(' + p.hue + ' 45% 45%);color:#fff"><span class="msr fill">' + (D.DISCOVER[dState.tab].tab === "Mods" ? "extension" : D.DISCOVER[dState.tab].tab === "Shaders" ? "auto_awesome" : D.DISCOVER[dState.tab].tab === "Data Packs" ? "storage" : D.DISCOVER[dState.tab].tab === "Resource Packs" ? "palette" : "inventory_2") + '</span></div>' +
        '<div class="grow"><div class="p-title"></div><div class="small muted"></div></div></div>' +
        '<div class="p-desc"></div>' +
        '<div class="p-foot"><span class="downloads"><span class="msr">download</span></span>' +
        '<button class="btn btn-tonal" style="min-height:36px;padding:0 16px">Install</button></div></div>');
      card.querySelector(".p-title").textContent = p.name;
      card.querySelector(".small").textContent = "by " + p.author + " · " + p.src;
      card.querySelector(".p-desc").textContent = p.desc;
      card.querySelector(".downloads").textContent = p.dl;
      card.querySelector(".downloads").insertAdjacentHTML("afterbegin", '<span class="msr">download</span>');
      card.querySelector(".btn-tonal").addEventListener("click", function (e) {
        e.stopPropagation();
        openProjectPopup(card, p);
      });
      grid.appendChild(card);
    });
  }
  function openProjectPopup(anchor, p) {
    var pop = $("#project-popover");
    var r = anchor.getBoundingClientRect();
    pop.style.left = Math.min(r.left, window.innerWidth - 500) + "px";
    pop.style.top = Math.max(12, r.top - 8) + "px";
    $("#pp-title").textContent = p.name;
    $("#pp-sub").textContent = "by " + p.author + " · " + p.src + " · " + p.tag;
    $("#pp-desc").textContent = p.desc + " In the launcher, this page grows out of the Install button — every travel carries its popup.";
    $("#pp-install").onclick = function () { closeProjectPopup(); snackbar("Added " + p.name + " to the download queue (demo)"); };
    pop.classList.add("open");
    $("#scrim-popover").classList.add("open");
  }
  function closeProjectPopup() {
    $("#project-popover").classList.remove("open");
    $("#scrim-popover").classList.remove("open");
  }
  document.addEventListener("click", function (e) {
    if ($("#project-popover").classList.contains("open") && !e.target.closest("#project-popover")) closeProjectPopup();
  });
  document.addEventListener("keydown", function (e) {
    if (e.key === "Escape") { closeProjectPopup(); closeDialog(); closeLightbox(); }
  });
  $$(".d-source button").forEach(function (b) {
    b.addEventListener("click", function () {
      $$(".d-source button").forEach(function (x) { x.setAttribute("aria-pressed", x === b); });
      dState.source = b.textContent.trim() === "All" ? "All" : b.textContent.trim();
      renderDiscover();
    });
  });
  $$(".d-tab").forEach(function (t, idx) {
    t.addEventListener("click", function () {
      $$(".d-tab").forEach(function (x) { x.setAttribute("aria-selected", x === t); });
      dState.tab = idx; renderDiscover();
    });
  });
  $("#d-search").addEventListener("input", function () {
    clearTimeout(window._dSearch);
    window._dSearch = setTimeout(function () { dState.q = $("#d-search").value; renderDiscover(); }, 220);
  });
  $("#d-sort").addEventListener("change", function () {
    dState.sort = parseInt(this.selectedIndex, 10); renderDiscover();
  });

  /* ---------- skins ---------- */
  var SKINS = [
    { file: "fola.png", name: "Fola Pink", note: "the brand seed" },
    { file: "midnight.png", name: "Midnight", note: "M3 baseline" },
    { file: "java.png", name: "Java", note: "the Java engine" },
    { file: "rust.png", name: "Rust", note: "the Horizon engine" },
    { file: "steve.png", name: "Classic", note: "the default" },
    { file: "alex.png", name: "Alex", note: "the other default" }
  ];
  var PARTS = [
    { x: 8, y: 8, w: 8, h: 8, left: 32, top: 0, z: 2 },      /* head front */
    { x: 40, y: 8, w: 8, h: 8, left: 32, top: 0, z: 3, o: 0.85 }, /* hat front */
    { x: 20, y: 20, w: 8, h: 12, left: 32, top: 64, z: 1 },  /* body front */
    { x: 44, y: 20, w: 4, h: 12, left: 0, top: 64, z: 1 },   /* right arm */
    { x: 44, y: 20, w: 4, h: 12, left: 96, top: 64, z: 1, flip: true }, /* left arm (mirrored) */
    { x: 4, y: 20, w: 4, h: 12, left: 32, top: 160, z: 1 },  /* right leg */
    { x: 4, y: 20, w: 4, h: 12, left: 64, top: 160, z: 1, flip: true }  /* left leg (mirrored) */
  ];
  function buildSkin(fig, file) {
    fig.innerHTML = "";
    PARTS.forEach(function (p) {
      var d = el('<div class="part"></div>');
      var S = 8;
      d.style.width = p.w * S + "px";
      d.style.height = p.h * S + "px";
      d.style.left = p.left + "px";
      d.style.top = p.top + "px";
      d.style.zIndex = p.z;
      d.style.backgroundImage = "url(assets/skins/" + file + ")";
      d.style.backgroundPosition = -(p.x * S) + "px " + -(p.y * S) + "px";
      d.style.opacity = p.o || 1;
      if (p.flip) d.style.transform = "scaleX(-1)";
      fig.appendChild(d);
    });
  }
  function renderSkins() {
    var fig = $("#skin-fig");
    var sel = window._selSkin || SKINS[0];
    buildSkin(fig, sel.file);
    $("#skin-name").textContent = sel.name;
    $("#skin-note").textContent = "64×32 classic layout · " + sel.note;
    var grid = $("#skin-grid");
    grid.innerHTML = "";
    SKINS.forEach(function (s) {
      var t = el('<button class="skin-thumb' + (s === sel ? " selected" : "") + '" title="' + s.name + '">' +
        '<span class="face" style="background-image:url(assets/skins/' + s.file + ');background-position:-16px -16px"></span></button>');
      t.addEventListener("click", function () { window._selSkin = s; renderSkins(); });
      grid.appendChild(t);
    });
  }
  $("#btn-change-skin").addEventListener("click", function () {
    snackbar("Signed-in accounts upload skins through Microsoft / Ely.by — demo only");
  });

  /* ---------- gallery ---------- */
  function renderGallery() {
    var grid = $("#shot-grid");
    grid.innerHTML = "";
    D.GALLERY.forEach(function (g) {
      var b = el('<button class="shot" title="' + g.name + '"><img src="assets/img/gallery/' + g.file + '" alt="' + g.name + '"></button>');
      b.addEventListener("click", function () {
        $("#lightbox img").src = "assets/img/gallery/" + g.file;
        $("#lightbox .cap").textContent = g.name + " — " + g.note;
        $("#lightbox").classList.add("open");
      });
      grid.appendChild(b);
    });
  }
  function closeLightbox() { var lb = $("#lightbox"); if (lb) lb.classList.remove("open"); }
  $("#lightbox .icon-btn").addEventListener("click", closeLightbox);
  $("#lightbox").addEventListener("click", function (e) { if (e.target === this) closeLightbox(); });

  /* ---------- servers ---------- */
  function renderServers() {
    var list = $("#server-list");
    list.innerHTML = "";
    (state.servers || D.DEFAULT_SERVERS).forEach(function (s) {
      var row = el('<div class="list-row clickable server-row" style="display:flex">' +
        '<span class="status-dot ' + s.status + '"></span>' +
        '<div class="grow"><div class="headline"></div><div class="support"></div></div>' +
        '<span class="chip outlined"></span>' +
        '<button class="icon-btn" title="Console"><span class="msr">terminal</span></button></div>');
      row.querySelector(".headline").textContent = s.name + "  ·  " + s.address;
      row.querySelector(".support").textContent = s.desc;
      row.querySelector(".chip").textContent = s.version + " · " + s.players;
      row.querySelector(".icon-btn").addEventListener("click", function (e) { e.stopPropagation(); openConsole(s); });
      list.appendChild(row);
    });
  }
  function openConsole(s) {
    $("#console-title").textContent = s.name + " — console";
    var c = $("#console-body");
    c.innerHTML = "";
    [["info", "Starting minecraft server version " + s.version],
     ["info", "Loading properties"],
     ["info", "Default game type: SURVIVAL"],
     ["info", "Preparing level \u0022world\u0022"],
     ["info", "Preparing spawn area: 84%"],
     ["info", "Done (3.412s)! For help, type \u0022help\u0022"],
     ["warn", "Can\u0027t keep up! Is the server overloaded? (demo)"]
    ].forEach(function (l) {
      var line = el('<div class="line"><span class="lvl ' + l[0] + '">' + (l[0] === "warn" ? "WARN" : "INFO") + "</span></div>");
      line.appendChild(document.createTextNode(l[1]));
      c.appendChild(line);
    });
    $("#console-dialog").classList.add("open");
    $("#scrim").classList.add("open");
  }

  /* ---------- dialogs ---------- */
  function closeDialog() {
    $$(".dialog.open").forEach(function (d) { d.classList.remove("open"); });
    $("#scrim").classList.remove("open");
  }
  $$(".dialog [data-close]").forEach(function (b) { b.addEventListener("click", closeDialog); });
  $("#scrim").addEventListener("click", closeDialog);

  $("#btn-add-server").addEventListener("click", function () { $("#server-dialog").classList.add("open"); $("#scrim").classList.add("open"); });
  $("#server-form").addEventListener("submit", function (e) {
    e.preventDefault();
    var f = e.target;
    (state.servers = state.servers || JSON.parse(JSON.stringify(D.DEFAULT_SERVERS))).push({
      name: f.elements.name.value || "New server", address: f.elements.address.value || "0.0.0.0",
      version: f.elements.version.value || "1.21.4", players: "0/20", status: "starting", desc: "Added on the web demo."
    });
    save(); renderServers(); closeDialog(); f.reset();
    snackbar("Server added — hosting starts through the launcher (demo)");
  });

  $("#fab-create").addEventListener("click", openCreate);
  $("#home-create").addEventListener("click", openCreate);
  function openCreate() {
    var sel = $("#ci-version");
    sel.innerHTML = "";
    D.VERSIONS.forEach(function (v) { var o = document.createElement("option"); o.value = o.textContent = v; sel.appendChild(o); });
    var ld = $("#ci-loader");
    ld.innerHTML = "";
    D.LOADERS.forEach(function (l) { var o = document.createElement("option"); o.value = l.name; o.textContent = l.name; ld.appendChild(o); });
    $("#ci-memory-value").textContent = "4096 MB";
    $("#ci-memory").value = 4096;
    $("#create-dialog").classList.add("open");
    $("#scrim").classList.add("open");
    $("#ci-name").focus();
  }
  $("#ci-memory").addEventListener("input", function () {
    $("#ci-memory-value").textContent = this.value + " MB";
    var pct = (this.value - 1024) / (16384 - 1024) * 100;
    this.style.setProperty("--fill", pct + "%");
  });
  $("#create-form").addEventListener("submit", function (e) {
    e.preventDefault();
    var name = $("#ci-name").value.trim();
    if (!name) { $("#ci-name").focus(); return; }
    (state.instances = state.instances || JSON.parse(JSON.stringify(D.DEFAULT_INSTANCES))).unshift({
      id: "w" + Date.now(), name: name, icon: "✦", hue: Math.floor(Math.random() * 360),
      version: $("#ci-version").value, loader: $("#ci-loader").value, last: "never", played: "0 h",
      memory: parseInt($("#ci-memory").value, 10), group: "Web created"
    });
    save(); closeDialog(); e.target.reset();
    switchTab("instances");
    renderInstances();
    snackbar("Instance created (saved in your browser)");
  });

  /* ---------- settings dialog ---------- */
  $("#btn-settings").addEventListener("click", openSettings);
  $("#home-settings").addEventListener("click", openSettings);
  function openSettings() {
    var s = window.FOLA_THEME.get();
    $$("#settings-themes .theme-chip").forEach(function (c) {
      c.setAttribute("aria-pressed", c.dataset.theme === s.theme);
    });
    $$("#settings-mode button").forEach(function (b) {
      b.setAttribute("aria-pressed", b.dataset.mode === s.mode);
    });
    $("#settings-contrast").value = s.contrast;
    $("#sc-contrast-value").textContent = s.contrast === 0 ? "Standard" : (s.contrast > 0 ? "Medium+" : "Low");
    var mem = $("#settings-memory");
    mem.value = state.memory; mem.style.setProperty("--fill", ((state.memory - 1024) / (16384 - 1024) * 100) + "%");
    $("#sm-value").textContent = state.memory + " MB";
    $("#beta-switch").checked = state.beta;
    $("#rpc-switch").checked = state.discordRpc;
    $("#java-path").value = state.javaPath;
    $("#settings-dialog").classList.add("open");
    $("#scrim").classList.add("open");
  }
  $$("#settings-themes .theme-chip").forEach(function (c) {
    c.addEventListener("click", function () {
      var seed = c.dataset.theme === "dynamic" ? (window.FOLA_THEME.get().seed || "#F8A8B4") : null;
      window.FOLA_THEME.set(seed ? { theme: "dynamic", seed: seed } : { theme: c.dataset.theme });
      $$("#settings-themes .theme-chip").forEach(function (x) { x.setAttribute("aria-pressed", x === c); });
    });
  });
  $$("#settings-mode button").forEach(function (b) {
    b.addEventListener("click", function () {
      window.FOLA_THEME.set({ mode: b.dataset.mode });
      $$("#settings-mode button").forEach(function (x) { x.setAttribute("aria-pressed", x === b); });
    });
  });
  $("#settings-contrast").addEventListener("input", function () {
    window.FOLA_THEME.set({ contrast: parseInt(this.value, 10) });
    $("#sc-contrast-value").textContent = this.value === "0" ? "Standard" : (this.value > 0 ? "Medium+" : "Low");
  });
  $("#settings-memory").addEventListener("input", function () {
    state.memory = parseInt(this.value, 10); save();
    $("#sm-value").textContent = state.memory + " MB";
    this.style.setProperty("--fill", ((this.value - 1024) / (16384 - 1024) * 100) + "%");
  });
  $("#beta-switch").addEventListener("change", function () {
    state.beta = this.checked; save();
    snackbar(this.checked ? "Update channel: Beta — reads FolaAssets-BETA releases" : "Update channel: Release — reads FolaAssets releases");
  });
  $("#rpc-switch").addEventListener("change", function () { state.discordRpc = this.checked; save(); });
  $("#btn-patchnotes").addEventListener("click", function () { location.href = "patchnotes.html"; });
  $("#btn-notice").addEventListener("click", function () { window.open("https://github.com/Fola-Org/FolaMC/blob/main/NOTICE", "_blank", "noopener"); });

  /* ---------- top bar ---------- */
  $("#btn-move-engine").addEventListener("click", function () { gotoClient(state.engine === "rust" ? "java" : "rust"); });
  $("#btn-exit").addEventListener("click", function () { showScreen("screen-login"); });
  $("#btn-switch-account").addEventListener("click", function () { state.account = null; save(); syncAccount(); showScreen("screen-login"); });

  /* ---------- keyboard: N opens quick create (launcher QoL) ---------- */
  document.addEventListener("keydown", function (e) {
    if (e.key.toLowerCase() === "n" && !e.target.closest("input, textarea, select") && $("#screen-client").classList.contains("active") && !$$(".dialog.open").length) {
      e.preventDefault(); openCreate();
    }
  });

  /* ---------- boot ---------- */
  load();
  renderHome(); renderNews(); renderInstances(); renderDiscover(); renderSkins(); renderGallery(); renderServers();
  syncAccount(); syncEngine();
  var first = state.account ? (state.engine ? "screen-client" : "screen-mode") : "screen-login";
  showScreen(first);
  if (first === "screen-client") switchTab(state.activeTab || "home", true);
})();
