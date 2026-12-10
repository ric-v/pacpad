// The site shell: theme switcher (washi / arcade / omarchy / mono), hero splash
// animation, scroll-eating chomper track, live demo + scenario pills, 4-lane
// dynamic Pac-Man flows with live mini-previews, 3-mode safety guard, tabbed
// install reference, web shell, command palette, help modal, and boot screen.
(function () {
  "use strict";

  var $ = function (s, r) { return (r || document).querySelector(s); };
  var $$ = function (s, r) { return Array.prototype.slice.call((r || document).querySelectorAll(s)); };
  var sysReduced = matchMedia("(prefers-reduced-motion: reduce)").matches;
  var motionOn = !sysReduced;
  var smooth = function () { return motionOn ? "smooth" : "auto"; };
  var store = {
    get: function (k) { try { return sessionStorage.getItem(k); } catch (e) { return null; } },
    set: function (k, v) { try { sessionStorage.setItem(k, v); } catch (e) {} }
  };
  function esc(s) { return String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;"); }

  // ------------------------------------------------------------- themes & motion
  var THEMES = ["washi", "arcade", "night", "mono"];
  var THEME_META = {
    washi: { bg: "#121211", edge: "v0.1.0 · arch-based distros" },
    arcade: { bg: "#000000", edge: 'v0.1.0 · theme = "arcade"' },
    night: { bg: "#161720", edge: "v0.1.0 · night palette" },
    mono: { bg: "#0b0b0b", edge: "v0.1.0 · NO_COLOR" }
  };
  var curTheme = store.get("pp-theme") || "washi";
  if (THEMES.indexOf(curTheme) < 0) curTheme = "washi";

  function applyTheme(t, announce) {
    curTheme = t;
    document.documentElement.setAttribute("data-theme", t);
    var meta = $('meta[name="theme-color"]');
    if (meta) meta.setAttribute("content", THEME_META[t].bg);
    var edgeR = $("#edge-r");
    if (edgeR) edgeR.textContent = THEME_META[t].edge;
    $$(".th-btn").forEach(function (b) {
      var on = b.dataset.themeSet === t;
      b.classList.toggle("on", on);
      b.setAttribute("aria-pressed", on ? "true" : "false");
    });
    store.set("pp-theme", t);
    if (announce) toast("ᗧ theme: " + t);
  }
  $$(".th-btn").forEach(function (b) {
    b.addEventListener("click", function () { applyTheme(b.dataset.themeSet, true); });
  });
  function cycleTheme() {
    applyTheme(THEMES[(THEMES.indexOf(curTheme) + 1) % THEMES.length], true);
  }

  var motionBtn = $("#motion-btn");
  function setMotion(on, announce) {
    motionOn = !!on;
    document.documentElement.setAttribute("data-motion", motionOn ? "on" : "off");
    if (motionBtn) motionBtn.setAttribute("aria-pressed", motionOn ? "true" : "false");
    if (announce) toast(motionOn ? "ᗧ animations on" : "ᗧ animations paused (--no-anim)");
  }
  setMotion(motionOn, false);

  // ------------------------------------------------------------- pane titles + scramble
  var panes = $$(".pane");
  panes.forEach(function (p) {
    if (p.dataset.title) {
      var h = document.createElement(p.closest(".hero") && !p.classList.contains("demo-pane") ? "div" : "h2");
      h.className = "pane-ttl"; h.textContent = " " + p.dataset.title + " ";
      h.dataset.text = h.textContent;
      p.insertBefore(h, p.firstChild);
    }
    if (p.dataset.titleR) {
      var r = document.createElement("span");
      r.className = "pane-ttl-r"; r.textContent = " " + p.dataset.titleR + " ";
      r.setAttribute("aria-hidden", "true");
      p.insertBefore(r, p.firstChild.nextSibling);
    }
  });

  var GLYPH = "▖▗▘▙▚▛▜▝▞▟░▒─│┼ᗧᗣ●·";
  function scramble(el) {
    var final = el.dataset.text || el.textContent;
    if (!motionOn) { el.textContent = final; return; }
    var start = performance.now(), dur = 460;
    (function frame(t) {
      var k = Math.min(1, (t - start) / dur), n = Math.floor(final.length * k), s = final.slice(0, n);
      for (var i = n; i < final.length; i++) s += final[i] === " " ? " " : GLYPH[(Math.random() * GLYPH.length) | 0];
      el.textContent = s;
      if (k < 1) requestAnimationFrame(frame); else el.textContent = final;
    })(start);
  }

  // ------------------------------------------------------------- reveals
  panes.forEach(function (p) { $$(".rv", p).forEach(function (el, i) { el.style.setProperty("--i", Math.min(i, 8)); }); });
  var revealIO = new IntersectionObserver(function (ents) {
    ents.forEach(function (e) {
      if (!e.isIntersecting) return;
      var el = e.target;
      el.classList.add("in");
      if (el.classList.contains("pane")) { var t = $(".pane-ttl", el); if (t) scramble(t); }
      revealIO.unobserve(el);
    });
  }, { rootMargin: "0px 0px -6% 0px", threshold: 0.05 });
  $$(".rv, .pane").forEach(function (el) { revealIO.observe(el); });

  // ------------------------------------------------------------- hero splash strip (src/ui/splash.rs)
  var spTrack = $("#sp-track"), spBtn = $("#hero-splash"), wordEl = $(".word"), spTimer = 0;
  function renderSplashFrame(pos) {
    var DOTS = 9, WORD = "pacpad", total = DOTS + WORD.length + 1, last = total - 1;
    var p = Math.min(pos, last), hasGhost = p < last, frightened = p + 5 >= last;
    var html = "";
    for (var c = 0; c < total; c++) {
      if (c < p) {
        if (c >= DOTS && c < DOTS + WORD.length) html += '<span class="c-y B">' + WORD[c - DOTS] + "</span>";
        else html += " ";
      } else if (c === p) {
        html += '<span class="c-y B">' + (p % 2 === 0 ? "ᗧ" : "ᗤ") + "</span>";
      } else if (c === last && hasGhost) {
        html += '<span class="' + (frightened ? "c-a" : "c-r") + ' B">ᗣ</span>';
      } else if (c < DOTS) {
        html += '<span class="c-f">' + (c === 4 ? "●" : "·") + "</span>";
      } else {
        html += " ";
      }
    }
    return html;
  }
  function playHeroSplash() {
    if (!spTrack) return;
    clearInterval(spTimer);
    var total = 16;
    if (!motionOn) { spTrack.innerHTML = renderSplashFrame(total - 1); return; }
    var pos = 0;
    spTrack.innerHTML = renderSplashFrame(0);
    spTimer = setInterval(function () {
      pos++;
      spTrack.innerHTML = renderSplashFrame(pos);
      if (pos >= total - 1) {
        clearInterval(spTimer);
        if (wordEl) { wordEl.classList.remove("pop"); wordEl.offsetWidth; wordEl.classList.add("pop"); }
      }
    }, 62);
  }
  if (spBtn) spBtn.addEventListener("click", playHeroSplash);
  setTimeout(playHeroSplash, 320);

  // ------------------------------------------------------------- toast + copy
  var toastEl = $("#toast"), toastT = 0;
  function toast(text, err) {
    toastEl.textContent = text;
    toastEl.classList.toggle("err", !!err);
    toastEl.classList.add("show");
    clearTimeout(toastT);
    toastT = setTimeout(function () { toastEl.classList.remove("show"); }, 2200);
  }
  function copy(text, btn) {
    var done = function () {
      toast("ᗧ copied: " + text);
      if (btn && btn.classList.contains("cp")) {
        var i = $(".cpi", btn); btn.classList.add("ok"); i.textContent = "copied";
        setTimeout(function () { btn.classList.remove("ok"); i.textContent = "copy"; }, 1600);
      }
    };
    if (navigator.clipboard && window.isSecureContext) navigator.clipboard.writeText(text).then(done, fallback);
    else fallback();
    function fallback() {
      var ta = document.createElement("textarea");
      ta.value = text; ta.style.position = "fixed"; ta.style.opacity = "0";
      document.body.appendChild(ta); ta.select();
      try { document.execCommand("copy"); done(); } catch (e) { toast("couldn't copy. select it by hand", true); }
      ta.remove();
    }
  }
  var BUILD = "git clone https://github.com/ric-v/pacpad && cd pacpad && cargo build --release";

  // ------------------------------------------------------------- tabs + scrollspy + scroll chomper
  var tabs = $("#tabs"), hl = $(".tab-hl", tabs), tabLinks = $$("a", tabs);
  var secs = $$(".sec");
  var posName = $("#pos-name"), posPct = $("#pos-pct"), scrollTrack = $("#scroll-track");
  var activeSec = null, scrollStep = 0;
  function padTop() { return parseFloat(getComputedStyle(document.documentElement).scrollPaddingTop) || 78; }
  function moveHL(a, instant) {
    if (!a) return;
    if (instant) hl.style.transition = "none";
    hl.style.left = a.offsetLeft + "px";
    hl.style.width = a.offsetWidth + "px";
    if (instant) { hl.offsetWidth; hl.style.transition = ""; }
    var tl = tabs.scrollLeft, w = tabs.clientWidth;
    if (a.offsetLeft < tl || a.offsetLeft + a.offsetWidth > tl + w) tabs.scrollTo({ left: a.offsetLeft - 20, behavior: smooth() });
  }
  function renderScrollTrack(ratio) {
    if (!scrollTrack) return;
    var W = 15, pos = Math.min(W - 1, Math.round(Math.max(0, Math.min(1, ratio)) * (W - 1)));
    var open = !motionOn || (pos % 2 === 0);
    var out = "";
    for (var i = 0; i < W; i++) {
      if (i < pos) out += " ";
      else if (i === pos) out += '<span class="c-y B">' + (open ? "ᗧ" : "ᗤ") + "</span>";
      else if (i === 3 || i === 7 || i === 11 || i === 14) out += '<span class="c-d">●</span>';
      else out += '<span class="c-f">·</span>';
    }
    scrollTrack.innerHTML = out;
  }
  function spy() {
    var line = padTop() + innerHeight * 0.25, cur = secs[0];
    secs.forEach(function (s) { if (s.getBoundingClientRect().top <= line) cur = s; });
    if (innerHeight + scrollY >= document.documentElement.scrollHeight - 4) cur = secs[secs.length - 1];
    if (cur !== activeSec) {
      activeSec = cur;
      tabLinks.forEach(function (a) {
        var on = a.dataset.sec === cur.id;
        a.classList.toggle("on", on);
        if (on) { a.setAttribute("aria-current", "true"); moveHL(a); } else a.removeAttribute("aria-current");
      });
      posName.textContent = cur.dataset.name;
    }
    var max = Math.max(1, document.documentElement.scrollHeight - innerHeight);
    var ratio = scrollY / max;
    posPct.textContent = scrollY <= 2 ? "top" : scrollY >= max - 2 ? "bot" : Math.round(ratio * 100) + "%";
    renderScrollTrack(ratio);
  }
  var spyQ = false;
  addEventListener("scroll", function () { if (!spyQ) { spyQ = true; requestAnimationFrame(function () { spyQ = false; spy(); }); } }, { passive: true });
  addEventListener("resize", function () { moveHL($("a.on", tabs), true); syncSubTabHL(true); spy(); });
  document.fonts && document.fonts.ready.then(function () { moveHL($("a.on", tabs), true); syncSubTabHL(true); });

  function goSec(id) {
    var el = document.getElementById(id);
    if (!el) return;
    setFocus(null);
    if (id === "top") scrollTo({ top: 0, behavior: smooth() });
    else el.scrollIntoView({ behavior: smooth(), block: "start" });
    history.replaceState(null, "", id === "top" ? location.pathname : "#" + id);
  }
  tabLinks.forEach(function (a) { a.addEventListener("click", function (e) { e.preventDefault(); goSec(a.dataset.sec); }); });
  $$('a[href^="#"]').forEach(function (a) {
    if (a.closest("#tabs") || a.dataset.act) return;
    a.addEventListener("click", function (e) { var id = a.getAttribute("href").slice(1); if (document.getElementById(id)) { e.preventDefault(); goSec(id); } });
  });

  // ------------------------------------------------------------- pane focus (j / k)
  var focusPane = null, navPanes = panes;
  function setFocus(p, scroll) {
    if (focusPane) focusPane.classList.remove("focus");
    focusPane = p;
    if (!p) { updateHints(); return; }
    p.classList.add("focus");
    if (scroll) {
      var top = p.getBoundingClientRect().top + scrollY - padTop();
      scrollTo({ top: Math.max(0, top), behavior: smooth() });
    }
    updateHints();
  }
  function stepPane(dir) {
    var tops = navPanes.map(function (p) { return p.getBoundingClientRect().top - padTop(); });
    var cur = focusPane ? navPanes.indexOf(focusPane) : -1, i;
    if (cur >= 0 && Math.abs(tops[cur]) < 40) i = cur + dir;
    else if (dir > 0) { i = tops.findIndex(function (t) { return t > 10; }); if (i < 0) i = navPanes.length - 1; }
    else { i = -1; tops.forEach(function (t, k) { if (t < -10) i = k; }); if (i < 0) i = 0; }
    i = Math.max(0, Math.min(navPanes.length - 1, i));
    setFocus(navPanes[i], true);
  }
  function activatePane(p) {
    if (!p) return;
    if (p.id === "demo") takeControl();
    else if (p.closest("#install")) focusShell();
    else if (p.closest("#flows")) { var n = $(".node.on", p) || $(".node", p); n.focus(); }
    else if (p.closest("#safety")) $("#guard-in").focus();
    else if (p.closest("#faq")) $(".q", p).focus();
  }

  // ------------------------------------------------------------- status line
  var modeEl = $("#mode"), hintsEl = $("#hints");
  var mode = "normal";
  var HINTS = {
    normal: [["1-5", "sections"], ["j/k", "panels"], ["t", "theme"], ["/", "search"], ["d", "drive demo"], ["i", "shell"], ["?", "keys"]],
    demo: [["keys", "go to pacpad"], ["l/F2", "pty/overlay"], ["esc", "let go"], ["F1", "pacpad help"]],
    shell: [["enter", "run"], ["↑↓", "history"], ["tab", "complete"], ["esc", "back to page"]],
    search: [["↑↓", "nav"], ["enter", "run"], ["esc", "close"]],
    nano: [["^O", "write"], ["^X", "exit"], ["^W", "search"], ["^K", "cut"]],
    vim: [["i", "insert"], ["esc", "normal"], [":w", "write"], [":q", "quit"]],
    less: [["space", "page"], ["/", "search"], ["g/G", "top/end"], ["q", "quit"]]
  };
  function setMode(m) {
    mode = m;
    modeEl.textContent = { normal: "NORMAL", demo: "DEMO", shell: "SHELL", search: "SEARCH", nano: "NANO", vim: "VIM", less: "LESS" }[m];
    modeEl.className = "mode m-" + m;
    updateHints();
  }
  function updateHints() {
    var h = HINTS[mode].slice();
    if (mode === "normal" && focusPane) h.unshift(["enter", "open panel"]);
    hintsEl.innerHTML = h.map(function (x) { return "<b>" + x[0] + "</b> " + x[1]; }).join('<span class="sp">·</span>');
  }

  // ------------------------------------------------------------- live TUI demo + scenarios
  var demoEl = $("#demo-el"), demoPane = $("#demo"), driving = false;
  var autoChip = $('[data-act="autoplay"]'), demoMode = $("#demo-mode"), keyviz = $("#keyviz");
  var PRETTY = { up: "↑", down: "↓", left: "←", right: "→", enter: "enter", esc: "esc", space: "space", tab: "tab", backtab: "⇧tab", backspace: "⌫", F1: "F1", F2: "F2" };
  var demo = window.PPDemo.mount(demoEl, {
    onKey: function (k) {
      var kb = document.createElement("kbd");
      kb.className = k.auto ? "auto" : "you";
      kb.textContent = PRETTY[k.key] || k.key;
      keyviz.appendChild(kb);
      while (keyviz.children.length > 9) keyviz.firstChild.remove();
      setTimeout(function () { kb.classList.add("out"); setTimeout(function () { kb.remove(); }, 550); }, 1600);
    },
    onAutoplay: function (on) {
      autoChip.setAttribute("aria-pressed", on ? "true" : "false");
      if (on) $$(".sc-btn").forEach(function (b) { b.classList.remove("active"); });
      syncDemoMode();
    }
  });
  function syncDemoMode() {
    demoMode.textContent = driving ? "you're driving · esc lets go" : demo.auto ? "autoplay · press d to drive" : "ready · press d to drive";
    demoMode.classList.toggle("on", driving);
  }
  function takeControl(scroll) {
    if (scroll !== false) {
      var r = demoEl.getBoundingClientRect();
      if (r.top < padTop() || r.bottom > innerHeight - 40) demoPane.scrollIntoView({ behavior: smooth(), block: innerHeight > r.height + 160 ? "center" : "start" });
    }
    demo.setAutoplay(false);
    if (driving) return;
    driving = true;
    demo.focused = true;
    demoEl.classList.add("driving"); demoPane.classList.add("driving");
    demoEl.focus({ preventScroll: true });
    setMode("demo"); syncDemoMode(); demo.draw();
  }
  function release() {
    if (!driving) return;
    driving = false;
    demo.focused = false;
    demoEl.classList.remove("driving"); demoPane.classList.remove("driving");
    if (document.activeElement === demoEl) demoEl.blur();
    setMode("normal"); syncDemoMode(); demo.draw();
  }
  demoEl.addEventListener("click", function () { if (!driving) takeControl(false); });
  demoEl.addEventListener("keydown", function (e) {
    if (!driving && (e.key === "Enter" || e.key === " ")) { e.preventDefault(); e.stopPropagation(); takeControl(false); }
  });
  document.addEventListener("pointerdown", function (e) { if (driving && !demoPane.contains(e.target)) release(); });
  demoEl.addEventListener("focusout", function () { setTimeout(function () { if (driving && !demoPane.contains(document.activeElement)) release(); }, 0); });
  function demoKey(e) {
    var k = e.key, map = { ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right", Enter: "enter", Escape: "esc", Backspace: "backspace", " ": "space", Tab: e.shiftKey ? "backtab" : "tab", F1: "F1", F2: "F2" };
    if (map[k]) return map[k];
    if (k.length === 1) return k;
    return null;
  }
  $$("#touchkeys button").forEach(function (b) {
    b.addEventListener("click", function () { if (!driving) takeControl(false); demo.key(b.dataset.k); demoEl.focus({ preventScroll: true }); });
  });
  $$(".sc-btn").forEach(function (btn) {
    btn.addEventListener("click", function () {
      release();
      $$(".sc-btn").forEach(function (b) { b.classList.toggle("active", b === btn); });
      var sc = btn.dataset.scenario;
      demo.runScenario(sc);
      demoMode.textContent = "playing: " + btn.textContent.trim();
      demoMode.classList.add("on");
    });
  });
  var demoVis = false;
  new IntersectionObserver(function (e) { demoVis = e[0].isIntersecting; demo.paused = !demoVis || document.hidden; if (!demoVis) release(); }, { threshold: 0.2 }).observe(demoEl);
  document.addEventListener("visibilitychange", function () { demo.paused = !demoVis || document.hidden; });
  demo.setAutoplay(motionOn);
  syncDemoMode();

  // ------------------------------------------------------------- dynamic 3-lane Pac-Man flows
  var NODES = {
    conf: ["pacman.conf", "read · 1 of 4", "Reads DBPath, RootDir and every [repo] section from /etc/pacman.conf, expanding Include lines inline so custom distro repos (CachyOS, Chaotic-AUR, Garuda, etc.) are searched too.", "pacpad --pacman-conf ./fixture/pacman.conf"],
    dbs: ["local + sync databases", "read · 2 of 4", "Parses /var/lib/pacman directly with zero libalpm FFI — sniffing magic bytes on each .db archive because Arch-based repos ship both gzip and zstd.", "/var/lib/pacman/local/*/desc\n/var/lib/pacman/sync/*.db   # 1f 8b → gzip · 28 b5 2f fd → zstd"],
    vercmp: ["vercmp + warm cache", "read · 3 of 4", "A pure-Rust port of pacman's vercmp compares epochs, pkgrels and pre-release suffixes for the Updates tab. Merged entries cache in index.bin fingerprinted by mtime + size.", "~/.cache/pacpad/index.bin\npacpad updates --count"],
    aur: ["live AUR RPC search", "read · 4 of 4", "The Search tab queries the AUR web API on a background thread (10-minute cache), listing AUR-only hits under repo matches with votes, popularity, and out-of-date flags.", "pacpad --no-aur   # or aur_search = false"],
    plan: ["literal argv plan", "overlay · 1 of 4", "Every action resolves to an explicit command: sudo pacman for repo packages, or your detected AUR helper (yay or paru) whenever any target is foreign.", "sudo pacman -S fd\nyay -S ghostty-git\nsudo pacman -Rns go python-pip"],
    confirm: ["confirm modal + guard", "overlay · 2 of 4", "Shows the exact command before anything runs. Removals default to -Rns (r toggles -R), partial upgrades warn first, and critical system or kernel packages require typing REMOVE.", "type REMOVE to confirm: █"],
    overlay: ["Pac-Man overlay + native cards", "overlay · 3 of 4", "A chomper eats power pellets along real pacman download & install progress. Sudo passwords, pacman [Y/n], gum Yes/No and provider choices get native cards — followed by a victory lap.", "    ᗧ····●····●   downloading  14.2 MiB/s  ·  68%"],
    pty: ["l / F2 embedded pty + logs", "overlay · 4 of 4", "Unexpected prompts or full-screen tools hand straight to the embedded vt100 pty and return once output flows. Press l for terminal, F2 for animation, Shift+PgUp/PgDn to scroll.", "~/.cache/pacpad/logs/   # newest 20 runs kept"],
    form: ["name + url or command", "apps · 1 of 3", "Webapps take a name, URL, and optional icon (auto-fetches favicon if blank). TUI apps take a name, command, and float or tile window style.", "pacpad webapp add Linear https://linear.app\npacpad tui add btop btop --float"],
    resolve: ["browser & terminal fallback", "apps · 2 of 3", "Webapps resolve Chromium-family browsers for --app mode. TUI apps resolve xdg-terminal-exec, $TERMINAL, Ghostty, kitty, WezTerm, Alacritty or foot.", "chromium --app=https://linear.app --class=pacpad-linear"],
    desktop: ["X-PacPad-Managed .desktop", "apps · 3 of 3", "Launchers live in ~/.local/share/applications/pacpad-<name>.desktop with X-PacPad-Managed=true. pacpad never edits or deletes launchers it doesn't own.", "~/.local/share/applications/pacpad-linear.desktop"]
  };

  var flow = $("#flow"), det = $("#flow-det"), viz = $("#fd-viz"), nodes = $$(".node", flow);
  var curNodeKey = "conf", vizTick = 0, flowTourOn = motionOn, flowHovered = false;
  var flowTourBtn = $("#flow-tour");

  function renderViz() {
    if (!viz) return;
    var k = curNodeKey, t = vizTick;
    var ch = (t % 2 === 0 || !motionOn) ? "ᗧ" : "ᗤ";
    if (k === "overlay") {
      var w = 22, pos = motionOn ? t % w : 11, lane = "";
      for (var i = 0; i < w; i++) lane += i < pos ? " " : i === pos ? '<span class="c-y B">' + ch + "</span>" : (i === 7 || i === 14 || i === 21) ? '<span class="c-d">●</span>' : '<span class="c-f">·</span>';
      var pct = Math.round((pos / (w - 1)) * 100);
      viz.innerHTML = '<span class="vz-title">live overlay preview</span><div class="vz-lane">' + lane + '</div><div class="vz-row"><span class="c-a B">downloading fd</span><span class="c-d">' + pct + '% · 14.2 MiB/s</span></div><div class="c-f">press l for terminal · F2 animation</div>';
    } else if (k === "aur") {
      var lw = 6, lp = motionOn ? t % lw : 2, ldr = "";
      for (var j = 0; j < lw; j++) ldr += j < lp ? " " : j === lp ? '<span class="c-y B">' + ch + "</span>" : '<span class="c-f">·</span>';
      viz.innerHTML = '<span class="vz-title">background aur rpc</span><div class="vz-lane">' + ldr + ' <span class="c-d">searching the AUR</span></div><div class="vz-row"><span>ghostty-git <span class="c-m">[aur]</span></span><span class="c-y">▲ 184</span></div><div class="vz-row"><span>yay-bin <span class="c-m">[aur]</span></span><span class="c-y">▲ 2501</span></div>';
    } else if (k === "vercmp") {
      var rows = [["ripgrep", "14.1.1-1", "15.2.0-1"], ["less", "1:668-1", "1:679-1"], ["btop", "1.4.0-1", "1.4.2-1"]];
      var hi = motionOn ? Math.floor(t / 4) % rows.length : 0;
      viz.innerHTML = '<span class="vz-title">vercmp diff (3 updates ●●●)</span>' + rows.map(function (r, idx) {
        return '<div class="vz-row" style="' + (idx === hi ? "color:var(--fg)" : "opacity:.65") + '"><span>' + (idx === hi ? '<span class="c-y">ᗧ</span> ' : "  ") + r[0] + '</span><span><span class="c-f">' + r[1] + '</span> → <span class="c-g B">' + r[2] + "</span></span></div>";
      }).join("");
    } else if (k === "theme") {
      viz.innerHTML = '<span class="vz-title">live palette tokens (' + curTheme + ')</span><div class="vz-swatches"><span class="vz-sw" style="background:var(--a)" title="accent"></span><span class="vz-sw" style="background:var(--y)" title="yellow"></span><span class="vz-sw" style="background:var(--g)" title="green"></span><span class="vz-sw" style="background:var(--m)" title="amber"></span><span class="vz-sw" style="background:var(--r)" title="red"></span></div><div class="c-d">press <kbd>t</kbd> to morph the whole site + demo</div>';
    } else if (k === "omupdate") {
      var stgs = ["snapshot", "keyring", "packages", "migrations"], si = motionOn ? Math.floor(t / 3) % stgs.length : 2;
      viz.innerHTML = '<span class="vz-title">omarchy-update -y stages</span>' + stgs.map(function (s, idx) {
        var mark = idx < si ? '<span class="c-g">✓</span>' : idx === si ? '<span class="c-y B">' + ch + "</span>" : '<span class="c-f">·</span>';
        return "<div>" + mark + "  " + (idx === si ? "<b>" + s + "</b>" : '<span class="c-d">' + s + "</span>") + "</div>";
      }).join("");
    } else if (k === "omapps") {
      viz.innerHTML = '<span class="vz-title">apps tab ownership</span><div class="vz-row"><span><span class="c-a">■</span> Linear</span><span class="c-f">2026-12-02</span></div><div class="vz-row"><span><span class="c-a">□</span> HEY</span><span class="c-m">omarchy</span></div><div class="vz-row"><span><span class="c-r">□</span> Activity Monitor</span><span class="c-m">omarchy</span></div>';
    } else if (k === "confirm") {
      viz.innerHTML = '<span class="vz-title c-r">protected guard</span><div><span class="c-r B">⚠ glibc</span> — critical system package</div><div><span class="c-m B">⚠ partial upgrade</span> — press u instead</div><div class="c-d">type <span class="c-r B">REMOVE</span> to arm enter</div>';
    } else if (k === "pty") {
      var showTerm = motionOn && (Math.floor(t / 5) % 2 === 1);
      viz.innerHTML = '<span class="vz-title">' + (showTerm ? "raw pty (press F2)" : "overlay (press l)") + '</span>' + (showTerm
        ? '<div class="c-d">(1/1) installing fd [########] 100%</div><div class="c-f">:: Running post-transaction hooks...</div>'
        : '<div class="vz-lane">      <span class="c-y B">' + ch + '</span><span class="c-f">······</span><span class="c-d">●</span></div><div class="c-g B">✓ all done · logged to ~/.cache/pacpad/logs</div>');
    } else if (k === "dbs") {
      var fmt = motionOn && (Math.floor(t / 4) % 2 === 1);
      viz.innerHTML = '<span class="vz-title">magic byte sniffer</span><div class="vz-row"><span>core.db</span><span class="c-g">1f 8b → gzip</span></div><div class="vz-row"><span>cachyos.db</span><span class="c-a">28 b5 2f fd → zstd</span></div><div class="c-f">' + (fmt ? "zero libalpm FFI · soname-proof" : "direct tar + desc parser") + "</div>";
    } else if (k === "conf") {
      viz.innerHTML = '<span class="vz-title">/etc/pacman.conf</span><div class="c-a">[core] <span class="c-f">Include = mirrorlist</span></div><div class="c-a">[extra] <span class="c-f">Include = mirrorlist</span></div><div class="c-g">✓ expanded inline · 28 packages</div>';
    } else if (k === "plan") {
      var cmds = ["sudo pacman -S fd", "yay -S ghostty-git", "yay -Syu", "sudo pacman -Rns go"];
      var ci = motionOn ? Math.floor(t / 4) % cmds.length : 0;
      viz.innerHTML = '<span class="vz-title">planned command</span><div class="c-fg B">$ ' + cmds[ci] + '</div><div class="c-f">shown verbatim before anything executes</div>';
    } else {
      viz.innerHTML = '<span class="vz-title">.desktop launcher</span><div class="c-fg">pacpad-linear.desktop</div><div class="c-g">X-PacPad-Managed=true</div><div class="c-f">chromium --app=https://linear.app</div>';
    }
  }
  setInterval(function () { if (flowVis && !document.hidden) { vizTick++; renderViz(); } }, 240);

  function pickNode(n) {
    nodes.forEach(function (x) { x.classList.toggle("on", x === n); x.setAttribute("aria-pressed", x === n ? "true" : "false"); });
    curNodeKey = n.dataset.n;
    var d = NODES[curNodeKey];
    $(".fd-t", det).textContent = d[0];
    $(".fd-p", det).textContent = d[1];
    $(".fd-b", det).textContent = d[2];
    $(".fd-c", det).textContent = d[3] || "";
    det.classList.remove("swap"); det.offsetWidth; det.classList.add("swap");
    renderViz();
  }
  nodes.forEach(function (n) {
    n.addEventListener("click", function () { flowTourOn = false; syncTourBtn(); pickNode(n); });
    n.addEventListener("keydown", function (e) {
      var i = nodes.indexOf(n), lane = n.closest(".lane"), ln = $$(".node", lane), li = ln.indexOf(n), lanes = $$(".lane", flow), lx = lanes.indexOf(lane), t = null;
      if (e.key === "ArrowRight" || e.key === "l") t = nodes[Math.min(nodes.length - 1, i + 1)];
      else if (e.key === "ArrowLeft" || e.key === "h") t = nodes[Math.max(0, i - 1)];
      else if (e.key === "ArrowDown" && lanes[lx + 1]) { var nl = $$(".node", lanes[lx + 1]); t = nl[Math.min(li, nl.length - 1)]; }
      else if (e.key === "ArrowUp" && lanes[lx - 1]) { var pl = $$(".node", lanes[lx - 1]); t = pl[Math.min(li, pl.length - 1)]; }
      if (t) { e.preventDefault(); e.stopPropagation(); flowTourOn = false; syncTourBtn(); t.focus(); pickNode(t); t.scrollIntoView({ block: "nearest", inline: "nearest", behavior: smooth() }); }
    });
  });
  flow.addEventListener("pointerenter", function () { flowHovered = true; });
  flow.addEventListener("pointerleave", function () { flowHovered = false; });
  function syncTourBtn() { if (flowTourBtn) flowTourBtn.setAttribute("aria-pressed", flowTourOn ? "true" : "false"); }
  syncTourBtn();
  pickNode($('[data-n="overlay"]', flow) || nodes[0]);

  // Auto-advance the highlighted flow node gently when visible
  setInterval(function () {
    if (!flowVis || !flowTourOn || flowHovered || !motionOn || document.hidden) return;
    var curIdx = nodes.findIndex(function (x) { return x.classList.contains("on"); });
    pickNode(nodes[(curIdx + 1) % nodes.length]);
  }, 4200);

  // Chomper runners travelling each lane & lighting up nodes
  var flowVis = false;
  new IntersectionObserver(function (e) { flowVis = e[0].isIntersecting; }, { threshold: 0.15 }).observe(flow);
  function runLane(lane, delay) {
    var runner = $(".runner", lane), ln = $$(".node", lane), mouth = 0;
    var hop = function (i) {
      if (!flowVis || !motionOn || document.hidden) { runner.style.opacity = 0; setTimeout(function () { hop(0); }, 900); return; }
      var x = function (n) { return n.offsetLeft + n.offsetWidth / 2; };
      ln[i].classList.add("lit");
      setTimeout(function () { ln[i].classList.remove("lit"); }, 780);
      if (i === ln.length - 1) {
        runner.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 360, fill: "forwards" });
        setTimeout(function () { hop(0); }, 2100 + Math.random() * 1200);
        return;
      }
      var chompInt = setInterval(function () { runner.textContent = (++mouth % 2 === 0) ? "ᗧ" : "ᗤ"; }, 110);
      var a = runner.animate(
        [{ left: x(ln[i]) + "px", opacity: 1 }, { left: x(ln[i + 1]) + "px", opacity: 1 }],
        { duration: 640, easing: "cubic-bezier(.45,0,.35,1)", fill: "forwards" }
      );
      a.onfinish = function () { clearInterval(chompInt); setTimeout(function () { hop(i + 1); }, 220); };
    };
    setTimeout(function () { hop(0); }, delay);
  }
  $$(".lane", flow).forEach(function (l, i) { runLane(l, 300 + i * 750); });

  // ------------------------------------------------------------- 3-mode safety guard
  var GUARDS = {
    glibc: {
      title: "Confirm Removal", sub: "1 package: glibc", cmd: "sudo pacman -Rns glibc",
      warn: "⚠ this touches a protected package:", reason: "  glibc — a critical system package",
      needsRemove: true, warnMode: false,
      msgs: ["nice. on a real system, that's how much it takes to remove glibc.", "confirmed. this is where pacman would ask for your password.", "you'd want a live USB nearby for this one."]
    },
    linux: {
      title: "Confirm Removal", sub: "1 package: linux", cmd: "sudo pacman -Rns linux",
      warn: "⚠ this touches a protected package:", reason: "  linux — a kernel package (linux*)",
      needsRemove: true, warnMode: false,
      msgs: ["guarded! linux, linux-lts, linux-zen, linux-cachyos and headers are all protected.", "confirmed. removing your active kernel is a quick way to an unbootable box."]
    },
    partial: {
      title: "Update Selected", sub: "1 package: ripgrep (14.1.1-1 → 15.2.0-1)", cmd: "sudo pacman -S --needed ripgrep",
      warn: "⚠ partial upgrade: unsupported on Arch", reason: "  press esc and use u for a full system update instead",
      needsRemove: false, warnMode: true,
      msgs: ["proceeded — though u (pacman -Syu / yay -Syu) is always safer on Arch-based distros."]
    }
  };
  var curGuard = "glibc", gCount = 0;
  var gIn = $("#guard-in"), gOk = $("#guard-ok"), gm = $("#gm-box"), gMsg = $("#guard-msg"), gInWrap = $("#gm-in-wrap");

  function setGuard(key) {
    curGuard = key;
    var g = GUARDS[key];
    $$(".gt").forEach(function (b) { var on = b.dataset.guard === key; b.classList.toggle("on", on); b.setAttribute("aria-selected", on ? "true" : "false"); });
    $("#gm-title").textContent = g.title;
    $("#gm-sub").textContent = g.sub;
    $("#gm-cmd").textContent = g.cmd;
    $("#gm-warn").textContent = g.warn;
    $("#gm-warn").className = (g.warnMode ? "c-m" : "c-r") + " B gm-w";
    $("#gm-reason").textContent = g.reason;
    $("#gm-reason").className = g.warnMode ? "c-m" : "c-r";
    gm.classList.toggle("warn-mode", g.warnMode);
    gm.classList.remove("armed");
    gInWrap.hidden = !g.needsRemove;
    gIn.value = "";
    gOk.disabled = g.needsRemove;
    gMsg.className = "gm-msg c-f";
    gMsg.textContent = g.needsRemove ? "try typing REMOVE. this one's safe: it's a website." : "partial upgrades warn explicitly before running.";
  }
  $$(".gt").forEach(function (b) { b.addEventListener("click", function () { setGuard(b.dataset.guard); }); });

  gIn.addEventListener("input", function () {
    var v = gIn.value, ok = v === "REMOVE";
    gOk.disabled = !ok; gm.classList.toggle("armed", ok);
    gMsg.className = "gm-msg " + (ok ? "c-g" : "c-f");
    gMsg.textContent = ok ? "enter is armed." : v && "REMOVE".indexOf(v) !== 0 ? "it has to be REMOVE, in capitals." : "try typing REMOVE. this one's safe: it's a website.";
  });
  gIn.addEventListener("keydown", function (e) {
    e.stopPropagation();
    if (e.key === "Enter") { e.preventDefault(); if (gIn.value === "REMOVE") guardOk(); else { gm.classList.remove("shake"); gm.offsetWidth; gm.classList.add("shake"); } }
    if (e.key === "Escape") guardCancel();
  });
  function guardOk() {
    var g = GUARDS[curGuard];
    gMsg.className = "gm-msg c-y";
    gMsg.textContent = g.msgs[gCount++ % g.msgs.length];
    gIn.value = "";
    gOk.disabled = g.needsRemove;
    gm.classList.remove("armed");
  }
  function guardCancel() {
    gIn.value = "";
    gOk.disabled = GUARDS[curGuard].needsRemove;
    gm.classList.remove("armed");
    gMsg.className = "gm-msg c-f";
    gMsg.textContent = "cancelled. nothing ran, which is the point.";
    gIn.blur();
  }

  // ------------------------------------------------------------- install sub-tabs + web shell
  var instTabs = $("#inst-tabs"), stHL = $(".st-hl", instTabs), stBtns = $$(".st", instTabs);
  function syncSubTabHL(instant) {
    var on = $(".st.on", instTabs);
    if (!on || !stHL) return;
    if (instant) stHL.style.transition = "none";
    stHL.style.left = on.offsetLeft + "px";
    stHL.style.width = on.offsetWidth + "px";
    if (instant) { stHL.offsetWidth; stHL.style.transition = ""; }
  }
  stBtns.forEach(function (b) {
    b.addEventListener("click", function () {
      var target = b.dataset.panel;
      stBtns.forEach(function (x) { var on = x === b; x.classList.toggle("on", on); x.setAttribute("aria-selected", on ? "true" : "false"); });
      $$(".subpanel").forEach(function (p) { var show = p.dataset.panel === target; p.hidden = !show; p.classList.toggle("on", show); });
      syncSubTabHL(false);
    });
  });

  var shellEl = $("#shell"), shellWrap = shellEl.parentNode, wantShellFocus = false;
  var shell = window.PPShell.mount(shellEl, {
    onLaunch: function () { setTimeout(function () { takeControl(); }, 220); },
    onReady: function () { if (wantShellFocus) { wantShellFocus = false; shell.focus(); } },
    onBlur: function () { shellEl.blur(); }
  });
  var shellIn = $(".sh-in", shellEl);
  shellIn.addEventListener("focus", function () { shellWrap.classList.add("focus"); setMode("shell"); });
  shellIn.addEventListener("blur", function () { shellWrap.classList.remove("focus"); if (mode === "shell") setMode("normal"); });
  var progMode = null;
  document.addEventListener("pp-mode", function (e) {
    var m = e.detail;
    if (m === "shell") { progMode = null; setMode(document.activeElement === shellIn ? "shell" : "normal"); return; }
    progMode = m; shellWrap.classList.add("focus"); setMode(m);
  });
  shellWrap.addEventListener("focusin", function (e) { if (progMode && e.target.classList.contains("ed-in")) { shellWrap.classList.add("focus"); setMode(progMode); } });
  shellWrap.addEventListener("focusout", function (e) { if (progMode && e.target.classList.contains("ed-in")) { shellWrap.classList.remove("focus"); if (mode === progMode) setMode("normal"); } });
  new IntersectionObserver(function (e, o) { if (e[0].isIntersecting) { shell.start(); o.disconnect(); } }, { threshold: 0.3 }).observe(shellEl);
  function focusShell() {
    var r = shellEl.getBoundingClientRect();
    if (r.top < padTop() || r.bottom > innerHeight) shellWrap.scrollIntoView({ behavior: smooth(), block: "center" });
    if (shell.state === "idle") shell.start();
    if (shell.state === "intro") { wantShellFocus = true; shell.skip(); }
    else shell.focus();
  }
  window.ppRunInShell = function (cmd) { focusShell(); var go = function () { if (shell.state === "ready") shell.runTyped(cmd); else setTimeout(go, 100); }; setTimeout(go, motionOn ? 380 : 0); };

  // ------------------------------------------------------------- faq
  var qas = $$(".qa");
  qas.forEach(function (qa) {
    var q = $(".q", qa);
    q.addEventListener("click", function () { toggleQA(qa); });
    q.addEventListener("keydown", function (e) {
      var i = qas.indexOf(qa), t = null;
      if (e.key === "ArrowDown") t = qas[i + 1]; else if (e.key === "ArrowUp") t = qas[i - 1];
      if (t) { e.preventDefault(); e.stopPropagation(); $(".q", t).focus(); }
    });
  });
  function toggleQA(qa, force) {
    var open = force !== undefined ? force : !qa.classList.contains("open");
    qa.classList.toggle("open", open);
    $(".q", qa).setAttribute("aria-expanded", open ? "true" : "false");
  }

  // ------------------------------------------------------------- command palette & help
  var palOv = $("#palette"), helpOv = $("#help"), palQ = $("#pal-q"), palList = $("#pal-list"), palN = $("#pal-n");
  var lastFocus = null;
  function openOv(ov) {
    lastFocus = document.activeElement;
    if (driving) release();
    ov.hidden = false; ov.classList.remove("show"); ov.offsetWidth; ov.classList.add("show");
  }
  function closeOv(ov) {
    ov.hidden = true;
    if (mode === "search") setMode("normal");
    if (lastFocus && lastFocus.focus && lastFocus !== document.body) lastFocus.focus({ preventScroll: true });
  }
  [palOv, helpOv].forEach(function (ov) { ov.addEventListener("pointerdown", function (e) { if (e.target === ov) closeOv(ov); }); });
  function openHelp() { if (!helpOv.hidden) return closeOv(helpOv); openOv(helpOv); $(".helpbox", helpOv).setAttribute("tabindex", "-1"); $(".helpbox", helpOv).focus(); }

  var CMDS = [
    ["1", "go to pacpad", "section", function () { goSec("top"); }],
    ["2", "go to dynamic flows", "section", function () { goSec("flows"); }],
    ["3", "go to safety", "section", function () { goSec("safety"); }],
    ["4", "go to install", "section", function () { goSec("install"); }],
    ["5", "go to faq", "section", function () { goSec("faq"); }],
    ["t", "cycle theme palette", "theme", cycleTheme],
    ["", "theme: washi (default sumi-e)", "theme", function () { applyTheme("washi", true); }],
    ["", "theme: arcade (neon on black)", "theme", function () { applyTheme("arcade", true); }],
    ["", "theme: night (dark indigo)", "theme", function () { applyTheme("night", true); }],
    ["", "theme: mono (NO_COLOR)", "theme", function () { applyTheme("mono", true); }],
    ["d", "drive the live TUI demo", "demo", function () { takeControl(); }],
    ["", "demo flow: watch Pac-Man overlay", "demo", function () { goSec("top"); demo.runScenario("overlay"); }],
    ["", "demo flow: vercmp updates + partial warning", "demo", function () { goSec("top"); demo.runScenario("updates"); }],
    ["", "demo flow: live AUR search & build", "demo", function () { goSec("top"); demo.runScenario("aur"); }],
    ["", "demo flow: clean all orphans (O)", "demo", function () { goSec("top"); demo.runScenario("orphans"); }],
    ["", "demo flow: webapps & TUI launchers", "demo", function () { goSec("top"); demo.runScenario("apps"); }],
    ["i", "open the web shell", "shell", function () { focusShell(); }],
    ["", "run: pacpad updates", "shell", function () { window.ppRunInShell("pacpad updates"); }],
    ["", "run: pacpad info ripgrep", "shell", function () { window.ppRunInShell("pacpad info ripgrep"); }],
    ["", "run: pacpad list --orphans", "shell", function () { window.ppRunInShell("pacpad list --orphans"); }],
    ["", "run: cat ~/.config/pacpad/config.toml", "shell", function () { window.ppRunInShell("cat ~/.config/pacpad/config.toml"); }],
    ["", "run: cargo test", "shell", function () { window.ppRunInShell("cargo test"); }],
    ["y", "copy build command", "action", function () { copy(BUILD); }],
    ["?", "keyboard shortcuts", "help", function () { openHelp(); }],
    ["", "open github.com/ric-v/pacpad", "link", function () { location.href = "https://github.com/ric-v/pacpad"; }]
  ];
  qas.forEach(function (qa) { CMDS.push(["", "faq: " + $(".q", qa).textContent.replace("▸", "").trim(), "faq", function () { goSec("faq"); toggleQA(qa, true); setTimeout(function () { $(".q", qa).focus({ preventScroll: true }); }, 450); }]); });

  function pkgCmds() {
    return window.PP.packages.concat(window.PP.available).map(function (p) {
      return ["", "pkg: " + p.name + " — " + p.desc, p.update ? "update" : p.installed ? "installed" : "repo", function () { showInDemo(p.name); }];
    });
  }
  function showInDemo(name) {
    takeControl();
    demo.S.modal = null; demo.S.form = null; demo.S.help = false;
    if (demo.S.run && demo.S.run.status !== "running") demo.S.run = null;
    if (demo.S.screen !== "main" || demo.S.run) { toast("demo is busy — try again in a second", true); return; }
    demo.setTab(1); demo.S.search.q = name; demo.S.search.cursor = 0; demo.triggerAurSearch(); demo.draw();
  }

  function fuzzy(text, q) {
    if (!q) return { s: 0, html: esc(text) };
    var t = text.toLowerCase(), i = 0, s = 0, last = -2, marks = [];
    for (var j = 0; j < t.length && i < q.length; j++) {
      if (t[j] === q[i]) { marks.push(j); s += last === j - 1 ? 6 : 1; if (j === 0 || t[j - 1] === " " || t[j - 1] === ":") s += 4; last = j; i++; }
    }
    if (i < q.length) return null;
    var sub = t.indexOf(q); if (sub >= 0) s += 30 - Math.min(sub, 20);
    var html = "", set = {}; marks.forEach(function (m) { set[m] = 1; });
    for (var k = 0; k < text.length; k++) html += set[k] ? "<mark>" + esc(text[k]) + "</mark>" : esc(text[k]);
    return { s: s - text.length * 0.02, html: html };
  }

  var palRows = [], palCur = 0;
  function renderPal() {
    var q = palQ.value.trim().toLowerCase(), pool = q ? CMDS.concat(pkgCmds()) : CMDS;
    palRows = [];
    pool.forEach(function (c) { var m = fuzzy(c[1], q); if (m) palRows.push({ c: c, m: m }); });
    if (q) palRows.sort(function (a, b) { return b.m.s - a.m.s; });
    palRows = palRows.slice(0, 40);
    palCur = Math.min(palCur, Math.max(0, palRows.length - 1));
    palList.innerHTML = palRows.length ? palRows.map(function (r, i) {
      return '<li role="option" id="po-' + i + '" data-i="' + i + '"' + (i === palCur ? ' class="on" aria-selected="true"' : "") + '><span class="k">' + (r.c[0] ? "<kbd>" + esc(r.c[0]) + "</kbd>" : "") + '</span><span class="t">' + r.m.html + '</span><span class="h">' + r.c[2] + "</span></li>";
    }).join("") : '<li class="empty">no matches for "' + esc(palQ.value) + '"</li>';
    palQ.setAttribute("aria-activedescendant", palRows.length ? "po-" + palCur : "");
    palN.textContent = palRows.length + " match(es)";
    var on = $("li.on", palList); if (on) on.scrollIntoView({ block: "nearest" });
  }
  function openPal() { openOv(palOv); setMode("search"); palQ.value = ""; palCur = 0; renderPal(); palQ.focus(); }
  function runPal(i) { var r = palRows[i]; if (!r) return; closeOv(palOv); lastFocus = null; r.c[3](); }
  palQ.addEventListener("input", function () { palCur = 0; renderPal(); });
  palQ.addEventListener("keydown", function (e) {
    e.stopPropagation();
    if (e.key === "ArrowDown" || (e.key === "n" && e.ctrlKey) || (e.key === "Tab" && !e.shiftKey)) { e.preventDefault(); palCur = Math.min(palRows.length - 1, palCur + 1); renderPal(); }
    else if (e.key === "ArrowUp" || (e.key === "p" && e.ctrlKey) || (e.key === "Tab" && e.shiftKey)) { e.preventDefault(); palCur = Math.max(0, palCur - 1); renderPal(); }
    else if (e.key === "Enter") { e.preventDefault(); runPal(palCur); }
    else if (e.key === "Escape") { e.preventDefault(); closeOv(palOv); }
  });
  palList.addEventListener("pointermove", function (e) { var li = e.target.closest("li[data-i]"); if (li && +li.dataset.i !== palCur) { palCur = +li.dataset.i; $$("li", palList).forEach(function (x) { x.classList.toggle("on", x === li); }); } });
  palList.addEventListener("click", function (e) { var li = e.target.closest("li[data-i]"); if (li) runPal(+li.dataset.i); });

  // ------------------------------------------------------------- actions
  function toggleAuto() { if (demo.auto) { demo.setAutoplay(false); } else { release(); demo.setAutoplay(true); } syncDemoMode(); }
  function resetDemo() {
    $$(".sc-btn").forEach(function (b) { b.classList.remove("active"); });
    if (demo.auto) { demo.setAutoplay(false); demo.setAutoplay(true); } else demo.reset();
    toast("ᗧ demo reset");
  }
  var ACTS = {
    palette: openPal, help: openHelp,
    drive: function () { takeControl(); },
    install: function () { goSec("install"); setTimeout(focusShell, motionOn ? 450 : 0); },
    copy: function (b) { copy(b.dataset.copy, b); },
    "shell-run": function (b) { window.ppRunInShell(b.dataset.cmd); },
    autoplay: toggleAuto, reset: resetDemo,
    "demo-help": function () { takeControl(false); demo.key("F1"); },
    "guard-ok": guardOk, "guard-cancel": guardCancel,
    motion: function () { setMotion(!motionOn, true); if (!motionOn) demo.setAutoplay(false); },
    "flow-tour": function () { flowTourOn = !flowTourOn; syncTourBtn(); }
  };
  document.addEventListener("click", function (e) {
    var b = e.target.closest("[data-act]");
    if (!b || !ACTS[b.dataset.act]) return;
    e.preventDefault();
    ACTS[b.dataset.act](b);
  });

  // ------------------------------------------------------------- global keyboard layer
  function typing(t) { return t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.isContentEditable); }
  document.addEventListener("keydown", function (e) {
    if (booting) { e.preventDefault(); endBoot(); return; }
    if (!helpOv.hidden) { if (e.key === "Escape" || e.key === "?" || e.key === "q") { e.preventDefault(); closeOv(helpOv); } return; }
    if (!palOv.hidden) return;

    if (driving) {
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      var k = demoKey(e);
      if (!k) return;
      e.preventDefault();
      if (k === "esc" && !demo.canEscape()) { release(); return; }
      demo.key(k);
      return;
    }
    if (typing(e.target)) return;
    if ((e.ctrlKey || e.metaKey) && (e.key === "k" || e.key === "K")) { e.preventDefault(); openPal(); return; }
    if (e.ctrlKey || e.metaKey || e.altKey) return;

    var key = e.key, onBtn = e.target.closest && e.target.closest("button, a, [tabindex]");
    if (/^[1-5]$/.test(key)) { e.preventDefault(); goSec(["top", "flows", "safety", "install", "faq"][+key - 1]); return; }
    switch (key) {
      case "/": e.preventDefault(); openPal(); return;
      case "?": e.preventDefault(); openHelp(); return;
      case "t": e.preventDefault(); cycleTheme(); return;
      case "j": e.preventDefault(); stepPane(1); return;
      case "k": e.preventDefault(); stepPane(-1); return;
      case "g": e.preventDefault(); scrollTo({ top: 0, behavior: smooth() }); setFocus(null); return;
      case "G": e.preventDefault(); scrollTo({ top: document.documentElement.scrollHeight, behavior: smooth() }); setFocus(null); return;
      case "d": e.preventDefault(); takeControl(); return;
      case "i": e.preventDefault(); focusShell(); return;
      case "y": e.preventDefault(); copy(BUILD); return;
      case "a": e.preventDefault(); toggleAuto(); toast(demo.auto ? "autoplay on" : "autoplay off"); return;
      case "Escape": setFocus(null); if (document.activeElement && document.activeElement !== document.body) document.activeElement.blur(); return;
      case "Enter": if (focusPane && (!onBtn || onBtn === document.body)) { e.preventDefault(); activatePane(focusPane); } return;
    }
  });

  // ------------------------------------------------------------- boot screen (first visit only)
  var boot = $("#boot"), bootChomp = $("#boot-chomp"), booting = false, bootTimer = [];
  function endBoot() {
    if (!booting) return;
    booting = false;
    bootTimer.forEach(clearTimeout);
    boot.classList.add("out");
    setTimeout(function () { boot.classList.remove("on", "out"); playHeroSplash(); }, 560);
  }
  if (motionOn && !store.get("pp-booted") && !location.hash) {
    store.set("pp-booted", "1");
    booting = true;
    boot.classList.add("on");
    var log = $(".boot-log", boot), c = window.PP.counts();
    var bp = 0;
    var chompT = setInterval(function () {
      if (!booting) return clearInterval(chompT);
      bootChomp.innerHTML = renderSplashFrame(bp++);
      if (bp > 16) clearInterval(chompT);
    }, 55);
    bootTimer.push(chompT);
    var lines = [
      ["ok", "Read /etc/pacman.conf (gzip + zstd, no libalpm)"],
      ["ok", "Indexed " + c.total + " installed · " + c.updates + " updates · " + c.orphan + " orphans"],
      ["ok", "Loaded Pac-Man overlay + embedded pty"],
      ["ok", "Reached target: pacpad"],
      ["", "press any key to skip"]
    ];
    lines.forEach(function (l, i) {
      bootTimer.push(setTimeout(function () {
        log.innerHTML += (l[0] === "ok" ? '[  <span class="ok">OK</span>  ] ' : "\n") + esc(l[1]) + "\n";
      }, 100 + i * 115));
    });
    bootTimer.push(setTimeout(endBoot, 100 + lines.length * 115 + 360));
    boot.addEventListener("pointerdown", endBoot);
  }

  // ------------------------------------------------------------- init
  applyTheme(curTheme, false);
  setMode("normal");
  spy();
  moveHL($("a.on", tabs), true);
  syncSubTabHL(true);
  void scrollStep;
})();
