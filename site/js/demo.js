// A playable emulation of pacpad's TUI, drawn on a character grid the same
// way ratatui draws it: same tabs, chomper row marker, pellet checkboxes,
// ghost orphans, live AUR search loader, Updates tab with vercmp & partial-
// upgrade warning, Omarchy apps, and the animated Pac-Man transaction overlay
// with native cards, l/F2 terminal toggle, and victory lap.
(function () {
  "use strict";

  var W = 94, H = 24, BH = H - 8, DET = 30, LIST = W - 2 - DET - 1, BODY = 5;
  var TABS = ["1 Installed", "2 Search", "3 Apps", "4 Updates"];
  var FILTERS = ["All", "Explicit", "Dependencies", "Orphans", "Foreign (AUR)"];
  var SORTS = ["Name", "Size", "Install date"];

  // ---------------------------------------------------------------- grid
  function Grid() {
    this.rows = [];
    for (var y = 0; y < H; y++) {
      var r = [];
      for (var x = 0; x < W; x++) r.push({ ch: " ", fg: "", bg: "", b: false });
      this.rows.push(r);
    }
  }
  function parse(st) {
    var o = { fg: null, bg: null, b: false };
    (st || "").split(" ").forEach(function (t) {
      if (!t) return;
      if (t === "B") o.b = true;
      else if (t.indexOf("bg-") === 0) o.bg = t.slice(3);
      else o.fg = t;
    });
    return o;
  }
  Grid.prototype.put = function (x, y, str, st) {
    if (y < 0 || y >= H) return x;
    var s = parse(st), chars = Array.from(String(str));
    for (var i = 0; i < chars.length; i++) {
      var cx = x + i;
      if (cx < 0 || cx >= W) continue;
      var c = this.rows[y][cx];
      c.ch = chars[i];
      c.fg = s.fg || "";
      if (s.bg !== null) c.bg = s.bg;
      c.b = s.b;
    }
    return x + chars.length;
  };
  Grid.prototype.bg = function (x, y, w, bg) {
    for (var i = 0; i < w; i++) if (this.rows[y] && this.rows[y][x + i]) this.rows[y][x + i].bg = bg;
  };
  Grid.prototype.clear = function (x, y, w, h, bg) {
    for (var j = 0; j < h; j++) for (var i = 0; i < w; i++) {
      var c = this.rows[y + j] && this.rows[y + j][x + i];
      if (c) { c.ch = " "; c.fg = ""; c.bg = bg || ""; c.b = false; }
    }
  };
  Grid.prototype.box = function (x, y, w, h, st) {
    this.put(x, y, "┌" + rep("─", w - 2) + "┐", st);
    for (var j = 1; j < h - 1; j++) { this.put(x, y + j, "│", st); this.put(x + w - 1, y + j, "│", st); }
    this.put(x, y + h - 1, "└" + rep("─", w - 2) + "┘", st);
  };
  var WIDE = /[^\u0000-\u007f─-▟]/;
  Grid.prototype.html = function () {
    var out = [];
    for (var y = 0; y < H; y++) {
      var row = this.rows[y], line = "", run = "", key = null;
      var flush = function () {
        if (run === "") return;
        var k = key.split("|"), cls = [];
        if (k[0]) cls.push("c-" + k[0]);
        if (k[1]) cls.push("b-" + k[1]);
        if (k[2] === "1") cls.push("B");
        line += cls.length ? '<span class="' + cls.join(" ") + '">' + run + "</span>" : run;
        run = "";
      };
      for (var x = 0; x < W; x++) {
        var c = row[x], k2 = c.fg + "|" + c.bg + "|" + (c.b ? 1 : 0);
        if (k2 !== key) { flush(); key = k2; }
        var ch = c.ch === "<" ? "&lt;" : c.ch === ">" ? "&gt;" : c.ch === "&" ? "&amp;" : c.ch;
        run += WIDE.test(c.ch) ? '<i class="w1">' + ch + "</i>" : ch;
      }
      flush();
      out.push(line);
    }
    return out.join("\n");
  };

  function rep(s, n) { return n > 0 ? new Array(n + 1).join(s) : ""; }
  function fit(s, n) { s = String(s); var a = Array.from(s); return a.length > n ? a.slice(0, Math.max(0, n - 1)).join("") + "…" : s + rep(" ", n - a.length); }
  function rfit(s, n) { s = String(s); var a = Array.from(s); return a.length >= n ? fit(s, n) : rep(" ", n - a.length) + s; }
  function centerX(str, w) { return Math.max(1, Math.floor(((w || W) - Array.from(String(str)).length) / 2)); }
  function wrap(text, w) {
    var words = String(text).split(" "), lines = [], cur = "";
    words.forEach(function (wd) {
      if ((cur + (cur ? " " : "") + wd).length > w) { if (cur) lines.push(cur); cur = wd; }
      else cur += (cur ? " " : "") + wd;
    });
    if (cur) lines.push(cur);
    return lines;
  }
  function size(mb) { return mb < 1 ? Math.round(mb * 1024) + " KB" : mb >= 100 ? Math.round(mb) + " MB" : mb.toFixed(1) + " MB"; }
  function mib(mb) { return (mb * 0.953674).toFixed(2) + " MiB"; }

  function chomper(open) { return open ? "ᗧ" : "ᗤ"; }
  function mouthOpen(tick, every) { return Math.floor(tick / Math.max(1, every || 1)) % 2 === 0; }
  function loaderStr(tick, width) {
    var pos = tick % width, out = "";
    for (var i = 0; i < width; i++) out += i < pos ? " " : i === pos ? chomper(mouthOpen(tick, 1)) : "·";
    return out;
  }
  function pingPong(tick, track) {
    if (track <= 1) return 0;
    var span = track - 1, period = span * 2, phase = tick % period;
    return phase <= span ? phase : period - phase;
  }

  // ---------------------------------------------------------------- state
  function freshState() {
    return {
      screen: "splash", splash: 0,
      tab: 0, tabTick: 0,
      inst: { filter: 0, sort: 0, cursor: 0, scroll: 0 },
      search: { q: "", cursor: 0, scroll: 0, aurStatus: "idle", aurHits: [] },
      apps: { cursor: 0 },
      updates: { cursor: 0, scroll: 0 },
      sel: {},
      modal: null, form: null, help: false, run: null, banner: null,
      tick: 0
    };
  }

  function Demo(el, opts) {
    this.el = el;
    this.opts = opts || {};
    this.pre = el.querySelector("pre");
    this.S = freshState();
    this.gen = 0;
    this.auto = false;
    this.aurTimer = null;
    var self = this;
    window.PP.onChange(function () { self.clampCursors(); self.draw(); });
    // Wall-clock tick (110ms) drives chomper, AUR loader, overlay progress, victory lap & banner reveal
    setInterval(function () {
      if (self.paused) return;
      self.S.tick++;
      var S = self.S;
      var need = false;
      if (S.screen === "main") {
        if (S.run) need = true;
        if (S.banner) {
          if (S.tick - S.banner.at >= 36) S.banner = null;
          need = true;
        }
        if (S.tab === 1 && S.search.aurStatus === "loading") need = true;
        if (S.tick % 5 === 0) need = true;
        if (S.tick - S.tabTick <= 3) need = true;
      }
      if (need) self.draw();
    }, 110);
    this.pre.addEventListener("click", function (e) { self.click(e); });
    this.startSplash();
  }

  var D = Demo.prototype;
  D.emit = function (name, data) { if (this.opts[name]) this.opts[name](data); };

  D.startSplash = function () {
    var self = this, S = this.S, g = ++this.gen;
    S.screen = "splash"; S.splash = 0; this.draw();
    var total = 10 + 6 + 1;
    var step = function () {
      if (g !== self.gen) return;
      S.splash++;
      self.draw();
      if (S.splash < total - 1) setTimeout(step, 68);
      else setTimeout(function () {
        if (g !== self.gen) return;
        S.screen = "main"; S.tabTick = S.tick;
        self.draw(); self.emit("onReady");
      }, 360);
    };
    setTimeout(step, 220);
  };

  // ---------------------------------------------------------------- data views
  D.installedList = function () {
    var S = this.S, f = S.inst.filter, list = window.PP.packages.filter(function (p) {
      if (f === 1) return p.reason === "explicit";
      if (f === 2) return p.reason === "dependency";
      if (f === 3) return p.reason === "dependency" && p.orphan;
      if (f === 4) return p.repo === "aur";
      return true;
    });
    var s = S.inst.sort;
    list.sort(function (a, b) {
      if (s === 1) return a.size - b.size;
      if (s === 2) return a.date < b.date ? -1 : a.date > b.date ? 1 : 0;
      return a.name < b.name ? -1 : 1;
    });
    return list;
  };
  D.searchRepoList = function () { return window.PP.search(this.S.search.q); };
  D.searchAllList = function () {
    return this.searchRepoList().concat(this.S.search.aurHits || []);
  };
  D.triggerAurSearch = function () {
    var self = this, S = this.S, q = S.search.q.trim();
    clearTimeout(this.aurTimer);
    if (q.length < 2) { S.search.aurStatus = "idle"; S.search.aurHits = []; return; }
    S.search.aurStatus = "loading"; S.search.aurHits = [];
    this.aurTimer = setTimeout(function () {
      if (S.search.q.trim() !== q) return;
      S.search.aurHits = window.PP.searchAur(q);
      S.search.aurStatus = "ready";
      self.clampCursors();
      self.draw();
    }, 460);
  };
  D.updatesList = function () { return window.PP.updates(); };
  D.appList = function () {
    var a = window.PP.apps;
    return a.filter(function (x) { return x.kind === "webapp"; }).concat(a.filter(function (x) { return x.kind === "tui"; }));
  };
  D.clampCursors = function () {
    var S = this.S;
    S.inst.cursor = Math.max(0, Math.min(S.inst.cursor, this.installedList().length - 1));
    S.search.cursor = Math.max(0, Math.min(S.search.cursor, this.searchAllList().length - 1));
    S.apps.cursor = Math.max(0, Math.min(S.apps.cursor, this.appList().length - 1));
    S.updates.cursor = Math.max(0, Math.min(S.updates.cursor, this.updatesList().length - 1));
  };
  D.current = function () {
    var S = this.S;
    if (S.tab === 0) return this.installedList()[S.inst.cursor];
    if (S.tab === 1) { var r = this.searchAllList()[S.search.cursor]; return r && r.p; }
    if (S.tab === 3) return this.updatesList()[S.updates.cursor];
    return null;
  };
  D.targets = function () {
    var names = Object.keys(this.S.sel).filter(function (k) { return this.S.sel[k]; }, this).sort();
    if (names.length) return names;
    var c = this.current();
    return c ? [c.name] : [];
  };

  // ---------------------------------------------------------------- drawing
  D.draw = function () {
    var g = new Grid(), S = this.S;
    if (S.screen === "splash") this.drawSplash(g);
    else if (S.screen === "shell") this.drawShell(g);
    else if (S.run) {
      this.drawRun(g);
    } else {
      this.drawFrame(g);
      if (S.tab === 0) this.drawInstalled(g);
      else if (S.tab === 1) this.drawSearch(g);
      else if (S.tab === 2) this.drawApps(g);
      else this.drawUpdates(g);
      if (S.modal) this.drawModal(g);
      if (S.form) this.drawForm(g);
      if (S.help) this.drawHelp(g);
    }
    this.pre.innerHTML = g.html();
  };

  // Matches src/ui/splash.rs: chomper eats dots, ghost turns frightened indigo, then gets eaten
  D.drawSplash = function (g) {
    var S = this.S, DOTS = 10, WORD = "pacpad", total = DOTS + WORD.length + 1;
    var pos = Math.min(S.splash, total - 1), last = total - 1;
    var x0 = Math.floor((W - total) / 2), y = Math.floor(H / 2) - 1;
    var hasGhost = pos < last, frightened = pos + 5 >= last;
    for (var c = 0; c < total; c++) {
      var x = x0 + c;
      if (c < pos) {
        if (c >= DOTS && c < DOTS + WORD.length) g.put(x, y, WORD[c - DOTS], "y B");
      } else if (c === pos) {
        g.put(x, y, chomper(pos % 2 === 0), "y B");
      } else if (c === last && hasGhost) {
        g.put(x, y, "ᗣ", frightened ? "a B" : "r B");
      } else if (c < DOTS) {
        g.put(x, y, "·", "f");
      }
    }
    g.put(centerX("press any key to skip"), y + 2, "press any key to skip", "f");
  };

  D.drawShell = function (g) {
    var p = window.PP.user + "@" + window.PP.host + " ~ $ ";
    g.put(1, 1, p, "g"); g.put(1 + p.length, 1, "pacpad", "");
    g.put(1, 2, p, "g"); g.put(1 + p.length, 2, " ", "bg-fg");
    g.put(1, 4, "pacpad exited. press enter to run it again.", "f");
  };

  D.drawFrame = function (g) {
    var S = this.S;
    g.box(0, 0, W, H, "b");
    g.put(1, 0, " pac", "r B"); g.put(5, 0, "pad ", "a B");
    var x = 1, since = S.tick - S.tabTick;
    this.hitTabs = [];
    TABS.forEach(function (t, i) {
      if (i > 0) x = g.put(x, 1, "│", "b");
      var slot = i !== S.tab ? "  " : since === 0 ? "·ᗤ" : since === 1 ? " ᗧ" : "ᗧ ";
      x = g.put(x, 1, slot, "y B");
      var x0 = x;
      x = g.put(x, 1, " " + t + " ", i === S.tab ? "ink bg-acc B" : "d");
      this.hitTabs.push([x0 - 2, x, i]);
    }, this);
    var hostLbl = window.PP.host;
    g.put(W - 2 - hostLbl.length, 1, hostLbl, "f");

    g.put(0, 2, "├" + rep("─", W - 2) + "┤", "b");
    g.put(0, 4, "├" + rep("─", W - 2) + "┤", "b");
    g.put(1 + LIST, 4, "┬", "b");
    for (var y = BODY; y < BODY + BH; y++) g.put(1 + LIST, y, "│", "b");

    // Bottom divider OR chomper-revealing result banner (src/ui/mod.rs)
    if (S.banner) {
      var elapsed = S.tick - S.banner.at, text = S.banner.text, isErr = S.banner.err;
      var col = isErr ? "r" : elapsed < 22 ? "g B" : "d";
      g.put(0, BODY + BH, "├" + rep(" ", W - 2) + "┤", "b");
      if (isErr) {
        var vis = elapsed >= 4 || elapsed % 2 === 0;
        g.put(2, BODY + BH, (vis ? "ᗣ " : "  ") + fit(text, W - 6), col);
      } else {
        var shown = elapsed * 3;
        if (shown < text.length) {
          var eaten = text.slice(0, shown), rest = Math.min(36, text.length - shown - 1);
          var bx = g.put(4, BODY + BH, eaten, col);
          bx = g.put(bx, BODY + BH, chomper(mouthOpen(elapsed, 1)), "y B");
          g.put(bx, BODY + BH, rep("·", Math.max(0, rest)), "f");
        } else {
          g.put(2, BODY + BH, "ᗧ " + fit(text, W - 6), col);
        }
      }
    } else {
      g.put(0, BODY + BH, "├" + rep("─", W - 2) + "┤", "b");
      g.put(1 + LIST, BODY + BH, "┴", "b");
    }
    this.drawFooter(g);
  };

  D.drawFooter = function (g) {
    var S = this.S, y = BODY + BH + 1, x = 2;
    var items;
    if (S.tab === 0) items = [["↑↓/jk", "fg", "nav"], ["←→/hl", "fg", "filter"], ["space", "fg", "select"], ["i", "g", "install"], ["d", "r", "remove"], ["O", "r", "orphans"], ["u", "m", "update"], ["/", "fg", "search"], ["F1", "fg", "help"]];
    else if (S.tab === 1) items = [["↑↓", "fg", "nav"], ["type", "fg", "search + AUR"], ["space", "fg", "select"], ["enter", "g", "install"], ["esc", "fg", "clear"], ["tab", "fg", "switch"]];
    else if (S.tab === 2) items = [["↑↓/jk", "fg", "nav"], ["a", "g", "add webapp"], ["t", "g", "add tui"], ["enter", "a", "launch"], ["e", "fg", "edit"], ["d", "r", "remove"], ["tab", "fg", "switch"]];
    else items = [["↑↓/jk", "fg", "nav"], ["space", "fg", "select"], ["u", "g", "update all"], ["enter", "m", "update selected"], ["tab", "fg", "switch"], ["q", "fg", "quit"]];
    items.forEach(function (it) {
      if (x + it[0].length + it[2].length + 5 > W - 2) return;
      x = g.put(x, y, " " + it[0] + " ", it[1] + " bg-sel B");
      x = g.put(x, y, " " + it[2] + "  ", "d");
    });
  };

  D.drawDetail = function (g, p) {
    var x = 2 + LIST, y = BODY, w = DET - 1;
    if (!p) { g.put(x, y, "(nothing selected)", "f"); return; }
    var nx = g.put(x, y, fit(p.name, w - 9).trimEnd(), "fg B");
    g.put(nx + 1, y, p.repo === "aur" ? "[aur]" : "[" + p.repo + "]", p.repo === "aur" ? "m" : "d");
    y++;
    wrap(p.desc, w).slice(0, 2).forEach(function (l) { g.put(x, y++, l, "d"); });
    y++;
    var meta = [["VERSION", p.version, "fg"]];
    if (p.update) meta.push(["AVAILABLE", p.update, "g B"]);
    if (p.aurOnly) {
      meta.push(["VOTES", String(p.votes || 0), "y"]);
      meta.push(["POPULARITY", (p.pop || 0).toFixed(2), "fg"]);
      if (p.outOfDate) meta.push(["STATUS", "flagged out of date", "r"]);
      else meta.push(["STATUS", "AUR (not installed)", "m"]);
    } else {
      meta.push(["SIZE", size(p.size), "fg"]);
      meta.push(["LICENSE", p.license, "fg"]);
      if (p.installed) {
        meta.push(["INSTALLED", p.date, "fg"]);
        meta.push(["REASON", p.reason === "explicit" ? "Explicit" : p.orphan ? "ᗣ Orphan" : "Dependency", p.reason === "explicit" ? "g" : p.orphan ? "a" : "d"]);
      } else meta.push(["STATUS", "not installed", "f"]);
    }
    meta.push(["UPSTREAM", p.url.replace(/^https?:\/\//, ""), "a"]);
    meta.forEach(function (m) {
      if (y >= BODY + BH - 1) return;
      g.put(x, y, fit(m[0], 11), "f"); g.put(x + 11, y, fit(m[1], w - 11), m[2]); y++;
    });
    var prot = window.PP.protection(p);
    if (prot && y < BODY + BH) { g.put(x, y++, fit("PROTECTED  " + prot, w), "r"); }
    y++;
    if (p.deps && p.deps.length && y < BODY + BH - 1) {
      g.put(x, y++, "DEPENDENCIES", "f");
      wrap(p.deps.join(" · "), w).forEach(function (l) { if (y < BODY + BH) g.put(x, y++, l, "d"); });
    }
  };

  D.listWindow = function (state, n, rows) {
    if (state.cursor < state.scroll) state.scroll = state.cursor;
    if (state.cursor >= state.scroll + rows) state.scroll = state.cursor - rows + 1;
    state.scroll = Math.max(0, Math.min(state.scroll, Math.max(0, n - rows)));
    return state.scroll;
  };

  D.drawInstalled = function (g) {
    var S = this.S, list = this.installedList(), x = 2;
    this.hitFilters = [];
    FILTERS.forEach(function (f, i) {
      var lbl = i === 3 ? "ᗣ " + f : f;
      var x0 = x;
      x = g.put(x, 3, " " + lbl + " ", i === S.inst.filter ? "ink bg-acc B" : "d");
      this.hitFilters.push([x0, x, i]);
      x += 1;
    }, this);
    var srt = "Sort: " + SORTS[S.inst.sort] + " ▲";
    g.put(W - 2 - srt.length, 3, srt, "f");
    g.put(1, BODY, fit("      NAME", 25) + fit("VERSION", 15) + fit("REPO", 9) + rfit("SIZE", 8), "f");
    var rows = BH - 1, top = this.listWindow(S.inst, list.length, rows);
    var marker = chomper(mouthOpen(S.tick, 5));
    this.hitList = { y0: BODY + 1, top: top, n: list.length, which: "inst" };
    for (var i = 0; i < rows && top + i < list.length; i++) {
      var p = list[top + i], y = BODY + 1 + i, cur = top + i === S.inst.cursor;
      if (cur) g.bg(1, y, LIST, "sel");
      var sel = !!S.sel[p.name];
      if (cur) g.put(1, y, marker, "y B");
      g.put(3, y, sel ? "●" : "·", sel ? "y B" : "f");
      var dot = p.orphan ? "ᗣ" : p.reason === "explicit" ? "●" : "○";
      var dotC = p.orphan ? "a" : p.reason === "explicit" ? "g" : "f";
      g.put(5, y, dot, dotC);
      g.put(7, y, fit(p.name, 19), cur ? "fg B" : p.reason === "dependency" ? "d" : "fg");
      g.put(26, y, fit(p.version, 14), "d");
      g.put(41, y, fit("[" + p.repo + "]", 9), p.repo === "aur" ? "m" : "f");
      g.put(50, y, rfit(size(p.size), 8), "d");
    }
    if (!list.length) g.put(4, BODY + 2, "no packages match this filter", "f");
    this.drawDetail(g, list[S.inst.cursor]);
  };

  D.drawSearch = function (g) {
    var S = this.S, repoRes = this.searchRepoList(), aurRes = S.search.aurHits || [], res = repoRes.concat(aurRes);
    var x = g.put(2, 3, "Search: ", "f"); x = g.put(x, 3, "› ", "a"); x = g.put(x, 3, S.search.q, "fg");
    if (mouthOpen(S.tick, 4) || !this.focused) g.put(x, 3, " ", "bg-fg");
    var cnt = repoRes.length + " match(es)" + (aurRes.length ? " + " + aurRes.length + " aur" : "");
    g.put(W - 2 - cnt.length, 3, cnt, "f");
    g.put(1, BODY, fit("     NAME", 25) + fit("VERSION", 14) + fit("SOURCE", 9) + "STATUS", "f");
    var rows = BH - 1, top = this.listWindow(S.search, res.length, rows);
    var marker = chomper(mouthOpen(S.tick, 5));
    this.hitList = { y0: BODY + 1, top: top, n: res.length, which: "search" };
    var y = BODY + 1;
    for (var i = 0; i < rows && top + i < res.length; i++, y++) {
      var r = res[top + i], p = r.p, cur = top + i === S.search.cursor;
      if (cur) { g.bg(1, y, LIST, "sel"); g.put(1, y, marker, "y B"); }
      var sel = !!S.sel[p.name];
      g.put(3, y, sel ? "●" : "·", sel ? "y B" : "f");
      var nm = p.name + (p.outOfDate ? " !" : "");
      g.put(5, y, fit(nm, 20), cur ? "fg B" : "fg");
      g.put(26, y, fit(p.version, 13), "d");
      g.put(40, y, fit("[" + p.repo + "]", 9), p.repo === "aur" ? "m" : "f");
      if (p.aurOnly) {
        g.put(49, y, p.outOfDate ? "▲ " + p.votes + " (ood)" : "▲ " + p.votes, p.outOfDate ? "r" : "f");
      } else {
        g.put(49, y, p.installed ? "✓ installed" : "not installed", p.installed ? "g" : "f");
      }
    }
    if (S.search.q && y < BODY + BH) {
      if (S.search.aurStatus === "loading") {
        g.put(4, y, loaderStr(S.tick, 5) + " searching the AUR", "y");
      } else if (S.search.aurStatus === "ready" && !aurRes.length) {
        g.put(4, y, "no AUR-only matches", "f");
      }
    }
    if (!S.search.q) {
      g.put(4, BODY + 2, "type to search installed, repo, and AUR packages", "f");
      g.put(4, BODY + 3, "try: ghostty, zellij, ripgrep, zen", "f");
    } else if (!res.length && S.search.aurStatus !== "loading") {
      g.put(4, BODY + 2, "no matches for \"" + S.search.q + "\"", "f");
    }
    this.drawDetail(g, res[S.search.cursor] && res[S.search.cursor].p);
  };

  D.drawApps = function (g) {
    var S = this.S, list = this.appList();
    var ownWeb = list.filter(function (a) { return a.kind === "webapp" && a.source !== "omarchy"; }).length;
    var ownTui = list.filter(function (a) { return a.kind === "tui" && a.source !== "omarchy"; }).length;
    var omCount = list.filter(function (a) { return a.source === "omarchy"; }).length;
    var sub = "Managed by pacpad — " + ownWeb + " web app" + (ownWeb === 1 ? "" : "s") + " · " + ownTui + " tui app" + (ownTui === 1 ? "" : "s");
    if (omCount) sub += " · " + omCount + " from Omarchy";
    g.put(2, 3, fit(sub, W - 16), "f");
    g.put(W - 10, 3, "↵ launch", "f");

    var y = BODY, marker = chomper(mouthOpen(S.tick, 5));
    this.hitApps = [];
    if (!list.length) {
      var pos = pingPong(S.tick, 18);
      g.put(Math.floor((LIST - 11) / 2), BODY + 4, "No apps yet", "d B");
      g.put(Math.floor((LIST - 18) / 2) + pos, BODY + 6, chomper(mouthOpen(S.tick, 1)), "y B");
      g.put(Math.floor((LIST - 30) / 2), BODY + 8, "a add a webapp · t add a TUI app", "f");
    } else {
      var section = function (title, kind, col) {
        var items = list.filter(function (a) { return a.kind === kind; });
        if (!items.length) return;
        g.put(2, y++, title, "f");
        list.forEach(function (a, i) {
          if (a.kind !== kind) return;
          var cur = i === S.apps.cursor, om = a.source === "omarchy";
          if (cur) { g.bg(1, y, LIST, "sel"); g.put(1, y, marker, "y B"); }
          g.put(3, y, om ? "□" : "■", col);
          g.put(5, y, fit(a.name, 17), cur ? "fg B" : "fg");
          g.put(23, y, fit(a.url || a.command, 25), "f");
          g.put(49, y, fit(om ? "omarchy" : a.created, 11), om ? "m" : "f");
          this.hitApps.push([y, i]);
          y++;
        }, this);
        y++;
      }.bind(this);
      section("WEBAPPS", "webapp", "a");
      section("TUI APPS", "tui", "r");
    }

    var a = list[S.apps.cursor], x = 2 + LIST, w = DET - 1, dy = BODY;
    if (!a) { g.put(x, dy, "(nothing selected)", "f"); return; }
    var nx = g.put(x, dy, fit(a.name, w - 10).trimEnd(), "fg B");
    g.put(nx + 1, dy++, a.kind === "webapp" ? "[webapp]" : "[tui]", a.kind === "webapp" ? "a" : "r");
    g.put(x, dy++, fit(a.url || a.command, w), "d");
    dy++;
    var om = a.source === "omarchy";
    g.put(x, dy, "SOURCE", "f"); g.put(x + 13, dy++, om ? "Omarchy (read-only)" : "pacpad", om ? "m" : "g");
    var cls = a.kind === "webapp" ? (om ? a.name : "pacpad-" + window.PP.slug(a.name)) : (om ? "TUI.tile" : "pacpad-tui-" + (a.style || "float"));
    g.put(x, dy, "WINDOW CLASS", "f"); g.put(x + 13, dy++, fit(cls, w - 13), "fg");
    if (!om) { g.put(x, dy, "CREATED", "f"); g.put(x + 13, dy++, a.created, "fg"); }
    dy++;
    g.put(x, dy++, om ? "REMOVE COMMAND" : "LAUNCH COMMAND", "f");
    var cmd = om
      ? (a.kind === "webapp" ? "omarchy-webapp-remove " + a.name : "omarchy-tui-remove " + a.name)
      : (a.kind === "webapp" ? "chromium --app=" + a.url + " --class=" + cls : "xdg-terminal-exec --app-id=" + cls + " -e " + a.command);
    wrap(cmd, w).forEach(function (l) { if (dy < BODY + BH) g.put(x, dy++, l, "d"); });
  };

  // Matches src/ui/updates.rs: vercmp diff list, amber power pellets, sleeping chomper when up to date
  D.drawUpdates = function (g) {
    var S = this.S, list = this.updatesList(), n = list.length;
    var x = g.put(2, 3, n + " update" + (n === 1 ? "" : "s") + " available", n ? "m B" : "d");
    if (n) x = g.put(x + 2, 3, rep("●", Math.min(n, 20)), "m");
    var selN = Object.keys(S.sel).filter(function (k) { return S.sel[k]; }).length;
    if (selN) g.put(x + 2, 3, "·  " + selN + " selected", "d");
    g.put(W - 21, 3, "from local sync dbs", "f");

    if (!n) {
      var z = mouthOpen(S.tick, 8) ? "z  " : "z z";
      g.put(Math.floor((LIST - 6) / 2), BODY + 4, "ᗧ ", "y B");
      g.put(Math.floor((LIST - 6) / 2) + 2, BODY + 4, z, "f");
      g.put(Math.floor((LIST - 24) / 2), BODY + 6, "Everything is up to date", "g B");
      g.put(Math.floor((LIST - 44) / 2), BODY + 7, "u runs a full system update & refreshes dbs", "f");
      this.drawDetail(g, null);
      return;
    }

    g.put(1, BODY, fit("     NAME", 21) + fit("INSTALLED", 13) + "   " + fit("AVAILABLE", 13) + "REPO", "f");
    var rows = BH - 1, top = this.listWindow(S.updates, n, rows);
    var marker = chomper(mouthOpen(S.tick, 5));
    this.hitList = { y0: BODY + 1, top: top, n: n, which: "updates" };
    for (var i = 0; i < rows && top + i < n; i++) {
      var p = list[top + i], y = BODY + 1 + i, cur = top + i === S.updates.cursor;
      if (cur) { g.bg(1, y, LIST, "sel"); g.put(1, y, marker, "y B"); }
      var sel = !!S.sel[p.name];
      g.put(3, y, sel ? "●" : "·", sel ? "y B" : "f");
      g.put(5, y, fit(p.name, 16), cur ? "fg B" : "fg");
      g.put(22, y, fit(p.version, 12), "d");
      g.put(35, y, "→", "f");
      g.put(37, y, fit(p.update, 12), "g B");
      g.put(50, y, fit("[" + p.repo + "]", 9), "f");
    }
    this.drawDetail(g, list[S.updates.cursor]);
  };

  // Matches src/ui/running.rs: Pac-Man overlay + native cards + l/F2 terminal view + victory lap!
  D.drawRun = function (g) {
    var S = this.S, r = S.run;
    var overlay = r.mode === "overlay";
    var accent = r.status === "running" ? "y" : r.status === "done" ? "g" : "r";
    var bgSt = r.status === "running" ? "ink bg-yel B" : r.status === "done" ? "ink bg-grn B" : "ink bg-red B";
    var glyph = r.status === "running" ? chomper(mouthOpen(S.tick, 2)) : r.status === "done" ? "✓" : "✗";
    var ttl = r.status === "running"
      ? " " + glyph + " " + (overlay ? r.label : "Running: " + r.title) + " "
      : r.status === "done" ? " ✓ Done: " + r.label + " " : " ✗ Failed: " + r.label + " ";

    g.box(0, 0, W, H, accent);
    g.put(centerX(ttl), 0, ttl, bgSt);

    if (overlay) {
      this.drawOverlay(g, r);
    } else {
      var lines = r.lines.slice(-(H - 3));
      lines.forEach(function (l, i) { g.put(2, 1 + i, fit(l.t, W - 4), l.c || "fg"); });
      if (r.wait && lines.length && mouthOpen(S.tick, 3)) {
        var last = lines[lines.length - 1], cx = 2 + Array.from(last.t).length;
        g.put(Math.min(cx, W - 3), 1 + lines.length - 1, " ", "bg-fg");
      }
    }

    // Running footer
    var fy = H - 2, fx = 2;
    var pairs;
    if (overlay && r.status !== "running") pairs = [["any key", "back to pacpad"], ["l", "show terminal"]];
    else if (overlay && r.wait && r.wait.type === "password") pairs = [["enter", "submit"], ["esc", "show terminal"]];
    else if (overlay && r.wait && r.wait.type === "yn") pairs = [["y", "yes"], ["n", "no"], ["enter", "yes (default)"], ["l", "show terminal"]];
    else if (overlay) pairs = [["l", "show terminal"], ["ctrl+c", "cancel"]];
    else {
      pairs = r.status !== "running" ? [["any key", "back to pacpad"], ["F2", "animation"]] : [["F2", "animation"], ["other keys", "go to command"]];
    }
    var totalW = pairs.reduce(function (s, p) { return s + p[0].length + p[1].length + 6; }, 0);
    fx = Math.max(2, Math.floor((W - totalW) / 2));
    pairs.forEach(function (p) {
      fx = g.put(fx, fy, " " + p[0] + " ", "fg bg-sel B");
      fx = g.put(fx, fy, " " + p[1] + "   ", "d");
    });
  };

  D.drawOverlay = function (g, r) {
    var S = this.S, width = 52, lx = Math.floor((W - width) / 2);
    var hasCard = !!(r.wait && r.status === "running");
    var y = hasCard ? 4 : 7;

    // 1. Progress lane (eaten / pellet / power pellet / chomper / ghost)
    var cells = [];
    for (var i = 0; i < width; i++) cells.push("p");
    if (r.pkgCount >= 1 && r.pkgCount < width) {
      for (var k = 1; k <= r.pkgCount; k++) {
        var at = Math.max(0, Math.floor((k * width) / r.pkgCount) - 1);
        cells[at] = "P";
      }
    }
    if (r.status === "done") {
      // Victory lap: clears a fresh row of pellets across 12 ticks, then rests at the end
      var vt = S.tick - (r.doneAt || S.tick);
      var vpos = Math.min(width - 1, Math.floor((vt * width) / 12));
      for (var v = 0; v < width; v++) cells[v] = v < vpos ? " " : v === vpos ? "C" : "p";
    } else if (r.fraction !== null && r.fraction !== undefined) {
      var pos = Math.min(width - 1, Math.round(Math.max(0, Math.min(1, r.fraction)) * (width - 1)));
      for (var e = 0; e < pos; e++) cells[e] = " ";
      cells[pos] = r.status === "failed" ? "G" : "C";
    } else {
      // Indeterminate AUR build: chomper paces back and forth with a ghost on his tail
      var ppos = pingPong(S.tick, width), nxt = pingPong(S.tick + 1, width);
      cells[ppos] = "C";
      var tail = (nxt > ppos || ppos === 0) ? ppos - 4 : ppos + 4;
      if (tail >= 0 && tail < width) cells[tail] = "G";
    }
    for (var c = 0; c < width; c++) {
      var cell = cells[c];
      if (cell === " ") g.put(lx + c, y, " ");
      else if (cell === "p") g.put(lx + c, y, "·", "f");
      else if (cell === "P") g.put(lx + c, y, "●", "d");
      else if (cell === "C") g.put(lx + c, y, chomper(mouthOpen(S.tick, 1)), "y B");
      else if (cell === "G") g.put(lx + c, y, "ᗣ", "r B");
    }

    // 2. Phase + item + (n/m)
    y += 2;
    var pTxt = r.status === "done" ? "✓ all done" : r.status === "failed" ? "failed" : r.phase || "working";
    var pCol = r.status === "done" ? "g B" : r.status === "failed" ? "r B" : r.building ? "m B" : "a B";
    var fullPhase = pTxt + (r.item && r.status === "running" ? "  " + r.item : "") + (r.step && r.status === "running" ? "  (" + r.step + ")" : "");
    var px = centerX(fullPhase);
    px = g.put(px, y, pTxt, pCol);
    if (r.item && r.status === "running") px = g.put(px, y, "  " + r.item, "fg");
    if (r.step && r.status === "running") g.put(px, y, "  (" + r.step + ")", "d");

    // 3. Stats / package count / percent
    y++;
    var det = [];
    if (r.stats && r.status === "running") det.push(r.stats);
    else if (r.pkgCount) det.push(r.pkgCount + " package" + (r.pkgCount === 1 ? "" : "s"));
    if (r.status === "done") det.push("100%");
    else if (r.fraction !== null && r.fraction !== undefined) det.push(Math.round(r.fraction * 100) + "%");
    else if (r.building && r.status === "running") det.push("building from the AUR");
    var dLine = det.join("  ·  ");
    g.put(centerX(dLine), y, dLine, "d");

    // 4. Dim last line
    y += 2;
    if (r.lastLine) {
      var ll = fit(r.lastLine, 60).trimEnd();
      g.put(centerX(ll), y, ll, "f");
    }

    // 5. Native card (password / pacman asks)
    if (hasCard) {
      var cw = 56, ch = r.wait.type === "password" ? 5 : 7;
      var cx = Math.floor((W - cw) / 2), cy = y + 2;
      g.clear(cx, cy, cw, ch, "");
      g.box(cx, cy, cw, ch, "y");
      var cTitle = r.wait.type === "password" ? " password " : " pacman asks ";
      g.put(cx + Math.floor((cw - cTitle.length) / 2), cy, cTitle, "y B");
      if (r.wait.type === "password") {
        g.put(cx + 2, cy + 1, "Password for " + window.PP.user, "fg");
        var dots = rep("●", Math.min(r.wait.buf.length, cw - 8));
        var dx = g.put(cx + 2, cy + 2, dots, "y B");
        if (mouthOpen(S.tick, 3)) g.put(dx, cy + 2, "▏", "fg");
      } else {
        (r.wait.summary || []).slice(0, 3).forEach(function (sl, idx) {
          g.put(cx + 2, cy + 1 + idx, fit(sl, cw - 4), "d");
        });
        g.put(cx + 2, cy + ch - 2, fit(r.wait.question || "Proceed with installation? [Y/n]", cw - 4), "fg B");
      }
    }
  };

  D.modalBox = function (g, w, h, title, st, titleSt) {
    var x = Math.floor((W - w) / 2), y = Math.floor((H - h) / 2);
    g.clear(x, y, w, h, "");
    g.box(x, y, w, h, st);
    g.put(x + Math.floor((w - title.length) / 2), y, title, titleSt);
    return { x: x + 2, y: y + 1, w: w - 4, h: h - 2, bx: x, by: y };
  };

  D.drawModal = function (g) {
    var m = this.S.modal;
    if (m.kind === "removeApp") {
      var om = m.app.source === "omarchy";
      var b = this.modalBox(g, 64, 9, " Remove Launcher ", "r", "ink bg-red B"), y = b.y;
      g.put(b.x, y, m.app.name, "fg B"); g.put(b.x + m.app.name.length + 1, y++, m.app.kind === "webapp" ? "[webapp]" : "[tui]", "a");
      y++;
      g.put(b.x, y++, om ? "runs Omarchy's removal script" : "removes", "d");
      g.put(b.x, y++, om
        ? (m.app.kind === "webapp" ? "omarchy-webapp-remove " + m.app.name : "omarchy-tui-remove " + m.app.name)
        : "~/.local/share/applications/pacpad-" + window.PP.slug(m.app.name) + ".desktop", "fg");
      y++;
      this.keyHints(g, b.x, y, true, "remove");
      return;
    }
    var guarded = m.guard.length > 0, partial = m.action === "upgrade";
    var lines = 6 + (m.action === "remove" ? 3 : 0) + (partial ? 3 : 0) + (guarded ? 3 + m.guard.length : 0);
    var title = {
      install: " Install ", remove: " Confirm Removal ", reinstall: " Reinstall ",
      explicit: " Mark Explicit ", deps: " Mark as Dependency ", update: " Update System ",
      upgrade: " Update Selected ", files: " List Files ", orphans: " Remove All Orphans "
    }[m.action] || " Confirm ";
    var red = m.action === "remove" || m.action === "orphans";
    var b2 = this.modalBox(g, 68, lines + 2, title, red ? "r" : partial ? "m" : "a", red ? "ink bg-red B" : partial ? "ink bg-amb B" : "ink bg-acc B"), y2 = b2.y;
    if (m.pkgs.length) { g.put(b2.x, y2++, fit(m.pkgs.length + " package" + (m.pkgs.length === 1 ? "" : "s") + ": " + m.pkgs.join(", "), b2.w), "d"); y2++; }
    g.put(b2.x, y2++, "$", "f");
    g.put(b2.x, y2++, fit(this.cmd(m), b2.w), "fg B");
    y2++;
    if (m.action === "remove") {
      g.put(b2.x, y2++, m.recursive ? "-Rns: also removes now-unneeded dependencies and configs" : "-R: removes only the listed package(s)", "f");
      g.put(b2.x, y2++, "r  toggle -Rns / -R", "f");
      y2++;
    }
    if (partial) {
      g.put(b2.x, y2++, "⚠ partial upgrade: Arch doesn't support updating only some packages", "m B");
      g.put(b2.x, y2++, "  press esc and use u for a full system update instead", "m");
      y2++;
    }
    if (guarded) {
      g.put(b2.x, y2++, "⚠ this touches a protected package:", "r B");
      m.guard.forEach(function (gr) { g.put(b2.x + 2, y2++, gr[0] + " — " + gr[1], "r"); });
      y2++;
      var tx = g.put(b2.x, y2, "type REMOVE to confirm: ", "d");
      tx = g.put(tx, y2, m.typed, "r B");
      g.put(tx, y2++, "█", "r");
      y2++;
    }
    this.keyHints(g, b2.x, b2.y + lines - 1, !guarded || m.typed === "REMOVE", "confirm");
  };

  D.keyHints = function (g, x, y, can, label) {
    x = g.put(x, y, " esc ", "ink bg-fnt B");
    x = g.put(x, y, " cancel  ", "d");
    x = g.put(x, y, " enter ", can ? "ink bg-grn B" : "ink bg-fnt B");
    g.put(x, y, " " + label, "d");
  };

  D.drawForm = function (g) {
    var f = this.S.form, web = f.kind === "webapp";
    var fields = web ? [["NAME", "name"], ["URL", "url"], ["ICON (URL, PATH, OR BLANK FOR AUTO)", "icon"]] : [["NAME", "name"], ["COMMAND", "command"], ["ICON PATH (OPTIONAL)", "icon"], ["WINDOW STYLE", "style"]];
    var title = (f.editing ? (web ? " Edit Web App " : " Edit TUI App ") : (web ? " New Web App " : " New TUI App "));
    var h = fields.length * 3 + 5, b = this.modalBox(g, 64, h, title, "a", "ink bg-acc B"), y = b.y + 1, self = this;
    fields.forEach(function (fd, i) {
      var on = i === f.focus;
      g.put(b.x, y, fd[1] === "style" && on ? "WINDOW STYLE (←→ to change)" : fd[0], on ? "a B" : "f");
      if (fd[1] === "style") {
        var x = g.put(b.x, y + 1, " Float ", f.style === "float" ? "ink bg-acc B" : "d");
        g.put(x + 2, y + 1, " Tile ", f.style === "tile" ? "ink bg-acc B" : "d");
      } else {
        var v = f[fd[1]] || "", tx = g.put(b.x, y + 1, fit(v, b.w - 1).trimEnd(), "fg");
        if (on && mouthOpen(self.S.tick, 3)) g.put(tx, y + 1, " ", "bg-fg");
        g.put(b.x, y + 2, rep("─", b.w), on ? "a" : "b");
      }
      y += 3;
    });
    if (f.error) g.put(b.x, y, "⚠ " + f.error, "r");
    var hy = b.y + b.h - 1, x2 = g.put(b.x, hy, " esc ", "ink bg-fnt B");
    x2 = g.put(x2, hy, " cancel  ", "d"); x2 = g.put(x2, hy, " tab ", "ink bg-fnt B"); x2 = g.put(x2, hy, " next field  ", "d");
    x2 = g.put(x2, hy, " enter ", "ink bg-grn B"); g.put(x2, hy, f.editing ? " save" : " create", "d");
  };

  var HELP = [
    ["Global", [["1-4 / Tab", "switch tabs"], ["F1", "toggle this help"], ["q / Ctrl+C", "quit"]]],
    ["Installed", [["↑↓ / jk", "move"], ["←→ / hl", "cycle filter"], ["space / s", "select / sort"], ["i / d / r", "install / remove / reinstall"], ["e / D", "explicit / as dependency"], ["O / u", "clean orphans / update"]]],
    ["Search & Updates", [["type", "fuzzy search + live AUR"], ["space / enter", "select / install or upgrade"], ["u", "full system update"]]],
    ["Overlay & Apps", [["l / F2", "show terminal / animation"], ["a / t", "add webapp / add TUI"], ["e / d", "edit / remove launcher"]]]
  ];
  D.drawHelp = function (g) {
    var b = this.modalBox(g, 84, 18, " Keybindings ", "a", "ink bg-acc B");
    var col = function (secs, x) {
      var y = b.y + 1;
      secs.forEach(function (s, i) {
        if (i) y++;
        g.put(x, y++, s[0], "a B");
        s[1].forEach(function (kv) { g.put(x + 1, y, fit(kv[0], 14), "fg"); g.put(x + 15, y++, kv[1], "d"); });
      });
    };
    col([HELP[0], HELP[1]], b.x);
    col([HELP[2], HELP[3]], b.x + 42);
    g.put(b.x, b.y + b.h - 1, "F1 · esc · q · enter  close", "f");
  };

  // ---------------------------------------------------------------- commands + overlay runner
  D.cmd = function (m) {
    var p = m.pkgs.join(" "), aur = m.pkgs.some(function (n) { var x = window.PP.find(n); return x && x.repo === "aur"; });
    switch (m.action) {
      case "install": case "reinstall": return aur ? "yay -S " + p : "sudo pacman -S " + p;
      case "remove": return "sudo pacman " + (m.recursive ? "-Rns " : "-R ") + p;
      case "orphans": return "sudo pacman -Rns " + p;
      case "explicit": return "sudo pacman -D --asexplicit " + p;
      case "deps": return "sudo pacman -D --asdeps " + p;
      case "update": return "yay -Syu";
      case "upgrade": return "sudo pacman -S --needed " + p;
      case "files": return "pacman -Ql " + p;
    }
    return "";
  };

  D.labelFor = function (m) {
    var p = m.pkgs.length > 2 ? m.pkgs.length + " packages" : m.pkgs.join(", ");
    switch (m.action) {
      case "install": return "Installing " + p;
      case "reinstall": return "Reinstalling " + p;
      case "remove": return "Removing " + p;
      case "orphans": return "Removing " + m.pkgs.length + " orphans";
      case "update": return "Updating system";
      case "upgrade": return "Updating " + p;
      case "explicit": return "Marking explicit";
      case "deps": return "Marking as dependency";
      case "files": return "Listing files of " + p;
    }
    return "Running";
  };

  D.openModal = function (action, customPkgs) {
    var S = this.S, pkgs = customPkgs || (action === "update" ? [] : this.targets());
    if (action === "files") pkgs = pkgs.slice(0, 1);
    if (!pkgs.length && action !== "update") return;
    var guard = [];
    if (action === "remove") pkgs.forEach(function (n) { var r = window.PP.protection(window.PP.find(n)); if (r) guard.push([n, r]); });
    S.modal = { kind: "confirm", action: action, pkgs: pkgs, recursive: true, guard: guard, typed: "" };
  };

  D.confirm = function () {
    var S = this.S, m = S.modal;
    if (m.kind === "removeApp") {
      window.PP.removeApp(m.app.kind, m.app.name);
      S.modal = null; this.flash("removed " + JSON.stringify(m.app.name));
      return;
    }
    if (m.guard.length && m.typed !== "REMOVE") return;
    S.modal = null;
    this.run(m);
  };

  D.flash = function (text, err) { this.S.banner = { text: text, err: !!err, at: this.S.tick }; this.draw(); };

  D.run = function (m) {
    var S = this.S, self = this, g = this.gen, cmd = this.cmd(m);
    var PP = window.PP, pkgs = m.pkgs.map(function (n) { return PP.find(n); }).filter(Boolean);
    var isFiles = m.action === "files";
    var r = S.run = {
      title: cmd, label: this.labelFor(m),
      mode: isFiles ? "terminal" : "overlay",
      lines: [], status: "running", wait: null,
      phase: "starting", item: "", step: "", stats: "", lastLine: "$ " + cmd,
      fraction: 0.04, pkgCount: pkgs.length || (m.action === "update" ? PP.updates().length : 0),
      building: false, doneAt: null
    };
    var out = function (t, c) { r.lines.push({ t: t, c: c }); if (t) r.lastLine = t; self.draw(); };
    var sleep = function (ms) { return new Promise(function (res) { setTimeout(function () { res(g === self.gen); }, ms); }); };
    var waitCard = function (type, opts) {
      out(opts.raw || opts.question || "", "fg");
      return new Promise(function (res) {
        r.wait = { type: type, buf: "", question: opts.question, summary: opts.summary || [], resolve: res };
        self.draw(); self.emit("onWait", type);
      });
    };
    var tween = function (from, to, ms, onStep) {
      var start = Date.now();
      return new Promise(function (res) {
        var step = function () {
          if (g !== self.gen) return res(false);
          var k = Math.min(1, (Date.now() - start) / ms);
          r.fraction = from + (to - from) * k;
          if (onStep) onStep(k);
          self.draw();
          if (k < 1) setTimeout(step, 55); else res(true);
        };
        step();
      });
    };
    var sudo = function () { return waitCard("password", { raw: "[sudo] password for " + PP.user + ": " }); };
    var names = function (list) { return (list || pkgs).map(function (p) { return p.name + "-" + (p.update || p.version); }).join("  "); };
    var total = pkgs.reduce(function (a, p) { return a + p.size; }, 0);

    var script = (async function () {
      var a = m.action, n = pkgs.length;
      if (a === "remove" || a === "orphans") {
        r.phase = "waiting for sudo";
        if (!(await sudo())) return "aborted";
        r.phase = "checking dependencies"; r.fraction = 0.14;
        out("checking dependencies...", "fg"); await sleep(340);
        out("Packages (" + n + ") " + names()); out("Total Removed Size: " + mib(total));
        r.phase = "confirming";
        var ok = await waitCard("yn", {
          raw: ":: Do you want to remove these packages? [Y/n] ",
          question: "Do you want to remove these packages? [Y/n]",
          summary: ["Packages (" + n + ") " + names(), "Total Removed Size:  " + mib(total)]
        });
        if (!ok) return "aborted";
        out(":: Processing package changes...", "fg");
        for (var i = 0; i < n; i++) {
          r.phase = "removing"; r.item = pkgs[i].name; r.step = (i + 1) + "/" + n;
          out("(" + (i + 1) + "/" + n + ") removing " + pkgs[i].name + " [################] 100%");
          if (!(await tween(0.2 + (i / n) * 0.65, 0.2 + ((i + 1) / n) * 0.65, 520))) return;
        }
        r.phase = "running hooks"; r.item = "Arming ConditionNeedsUpdate"; r.step = "1/1";
        out(":: Running post-transaction hooks..."); await tween(0.85, 0.98, 280);
        PP.remove(m.pkgs);
        return "done: " + r.label;
      }

      if (a === "install" || a === "reinstall" || a === "upgrade") {
        var aur = pkgs.filter(function (p) { return p.repo === "aur"; });
        if (aur.length) {
          r.building = true; r.fraction = null; r.phase = "building"; r.item = aur[0].name;
          out("AUR Explicit (" + aur.length + "): " + names(aur), "a");
          out("==> Making package: " + aur[0].name + " " + aur[0].version, "g"); await sleep(420);
          out("==> Retrieving sources...", "g"); await sleep(520);
          out("==> Validating source files with sha256sums... Passed", "g"); await sleep(420);
          out("==> Entering fakeroot environment...", "g"); await sleep(480);
          out("==> Finished making: " + aur[0].name + " " + aur[0].version, "g"); await sleep(320);
          r.building = false; r.fraction = 0.25;
        }
        r.phase = "waiting for sudo";
        if (!(await sudo())) return "aborted";
        r.phase = "resolving dependencies"; r.fraction = 0.28;
        out("resolving dependencies..."); await sleep(280);
        out("Packages (" + n + ") " + names());
        var dlMb = Math.max(0.8, total * 0.27);
        r.phase = "confirming";
        var ok2 = await waitCard("yn", {
          raw: ":: Proceed with installation? [Y/n] ",
          question: "Proceed with installation? [Y/n]",
          summary: ["Packages (" + n + ") " + names(), "Download: " + mib(dlMb) + "  ·  Installed: " + mib(total)]
        });
        if (!ok2) return "aborted";
        out(":: Retrieving packages...", "fg");
        r.phase = "downloading";
        for (var k = 0; k < n; k++) {
          r.item = pkgs[k].name; r.step = (k + 1) + "/" + n;
          out(" " + pkgs[k].name + "-" + (pkgs[k].update || pkgs[k].version) + "-x86_64.pkg.tar.zst");
          if (!(await tween(0.32 + (k / n) * 0.36, 0.32 + ((k + 1) / n) * 0.36, 640, function (q) {
            var cur = (dlMb * ((k + q) / n)).toFixed(1);
            var secs = Math.max(1, Math.round((n - k - q) * 1.4));
            r.stats = (k + 1) + "/" + n + " files  ·  " + cur + " MiB  ·  14.2 MiB/s  ·  00:0" + secs + " left";
          }))) return;
        }
        r.stats = "";
        r.phase = "checking integrity"; r.item = ""; r.step = n + "/" + n;
        out("(" + n + "/" + n + ") checking package integrity [################] 100%");
        if (!(await tween(0.68, 0.76, 300))) return;
        out(":: Processing package changes...", "fg");
        for (var q2 = 0; q2 < n; q2++) {
          r.phase = a === "upgrade" ? "upgrading" : "installing";
          r.item = pkgs[q2].name; r.step = (q2 + 1) + "/" + n;
          out("(" + (q2 + 1) + "/" + n + ") " + r.phase + " " + pkgs[q2].name + " [################] 100%");
          if (!(await tween(0.76 + (q2 / n) * 0.18, 0.76 + ((q2 + 1) / n) * 0.18, 420))) return;
        }
        r.phase = "running hooks"; r.item = "Arming ConditionNeedsUpdate"; r.step = "1/1";
        out(":: Running post-transaction hooks..."); await tween(0.94, 0.99, 250);
        if (a === "upgrade") PP.applyUpdates(m.pkgs);
        else PP.install(m.pkgs);
        return "done: " + r.label;
      }

      if (a === "update") {
        var ups = PP.updates();
        r.pkgCount = ups.length;
        if (PP.omarchy) {
          r.phase = "waiting for sudo";
          if (!(await sudo())) return "aborted";
          r.phase = "creating snapshot"; r.item = "limine-snapper"; r.step = "1/4";
          out(":: Creating pre-update snapshot...", "a");
          if (!(await tween(0.08, 0.28, 520))) return;
          r.phase = "syncing databases"; r.item = "omarchy · core · extra"; r.step = "2/4";
          out(":: Synchronizing package databases...", "fg");
          if (!(await tween(0.28, 0.48, 480))) return;
          r.phase = "upgrading packages"; r.item = ups.length ? ups.map(function (u) { return u.name; }).join(", ") : "up to date"; r.step = "3/4";
          if (ups.length) {
            if (!(await tween(0.48, 0.84, 780, function (q) {
              r.stats = Math.max(1, Math.ceil(q * ups.length)) + "/" + ups.length + " files  ·  " + (q * 18.4).toFixed(1) + " MiB  ·  16.8 MiB/s";
            }))) return;
          }
          r.stats = ""; r.phase = "running migrations"; r.item = "omarchy 4.0"; r.step = "4/4";
          out(":: Running Omarchy migrations...", "g");
          if (!(await tween(0.84, 0.99, 420))) return;
          PP.applyUpdates();
          return "done: Omarchy updated (" + ups.length + " packages)";
        }
        r.phase = "syncing databases"; r.item = "core · extra";
        out(":: Synchronizing package databases...", "fg");
        if (!(await tween(0.06, 0.34, 620))) return;
        if (!ups.length) {
          out(" there is nothing to do");
          await tween(0.34, 0.99, 320);
          return "done: system is up to date";
        }
        r.phase = "downloading"; r.item = ups.length + " packages";
        out(":: Retrieving packages...", "fg");
        if (!(await tween(0.34, 0.72, 760, function (q) {
          r.stats = Math.max(1, Math.ceil(q * ups.length)) + "/" + ups.length + " files  ·  " + (q * 16.2).toFixed(1) + " MiB  ·  15.4 MiB/s";
        }))) return;
        r.stats = "";
        r.phase = "upgrading"; r.item = ups[ups.length - 1].name; r.step = ups.length + "/" + ups.length;
        out(":: Processing package changes...", "fg");
        if (!(await tween(0.72, 0.98, 520))) return;
        PP.applyUpdates();
        return "done: updated " + ups.length + " packages";
      }

      if (a === "explicit" || a === "deps") {
        r.phase = "waiting for sudo";
        if (!(await sudo())) return "aborted";
        m.pkgs.forEach(function (nm) { out(nm + ": install reason updated"); });
        PP.mark(m.pkgs, a === "explicit" ? "explicit" : "dependency");
        await tween(0.3, 0.99, 260);
        return "done: marked " + m.pkgs.join(", ");
      }

      if (a === "files") {
        var nm2 = m.pkgs[0], fl = ["/usr/", "/usr/bin/", "/usr/bin/" + nm2, "/usr/share/doc/" + nm2 + "/README.md", "/usr/share/licenses/" + nm2 + "/LICENSE", "/usr/share/man/man1/" + nm2 + ".1.gz"];
        for (var f = 0; f < fl.length; f++) { out(nm2 + " " + fl[f]); await sleep(35); }
        return "listed files of " + nm2;
      }
    })();

    script.then(function (msg) {
      if (g !== self.gen || !S.run) return;
      r.wait = null;
      r.stats = "";
      r.status = msg === "aborted" ? "failed" : "done";
      r.doneAt = S.tick;
      r.result = msg === "aborted" ? "failed: transaction aborted" : msg;
      if (r.status === "failed") r.mode = "terminal";
      S.sel = {};
      self.draw();
      self.emit("onRunEnd", r.status);
    });
  };

  // ---------------------------------------------------------------- input
  D.key = function (k, auto) {
    var S = this.S;
    this.emit("onKey", { key: k, auto: !!auto });
    if (S.screen === "splash") { S.screen = "main"; S.tabTick = S.tick; this.draw(); return true; }
    if (S.screen === "shell") { if (k === "enter") this.startSplash(); return true; }

    if (S.run) {
      var r = S.run;
      // l toggles to terminal; F2 returns to animation
      if (k === "l" && r.mode === "overlay" && (!r.wait || r.wait.type !== "password")) {
        r.mode = "terminal"; this.draw(); return true;
      }
      if (k === "F2" && r.mode === "terminal") {
        r.mode = "overlay"; this.draw(); return true;
      }
      if (r.wait) {
        if (r.wait.type === "password") {
          if (k === "enter") { var w = r.wait; r.wait = null; w.resolve(true); }
          else if (k === "esc") { r.mode = "terminal"; }
          else if (k === "backspace") r.wait.buf = r.wait.buf.slice(0, -1);
          else if (k.length === 1) r.wait.buf += k;
        } else if (r.wait.type === "yn") {
          if (k === "enter" || k === "y" || k === "Y") { var w2 = r.wait; r.wait = null; w2.resolve(true); }
          else if (k === "n" || k === "N") { var w3 = r.wait; r.wait = null; w3.resolve(false); }
        } else if (k === "enter") { var w4 = r.wait; r.wait = null; w4.resolve(true); }
        this.draw(); return true;
      }
      if (r.status !== "running") {
        S.run = null;
        if (r.result) this.flash(r.result, r.status === "failed");
        this.draw();
      }
      return true;
    }

    if (S.help) { if (k === "F1" || k === "esc" || k === "q" || k === "enter") S.help = false; this.draw(); return true; }
    if (S.modal) return this.keyModal(k);
    if (S.form) return this.keyForm(k);

    if (k === "F1") { S.help = true; this.draw(); return true; }
    if (k === "tab") { this.setTab((S.tab + 1) % 4); return true; }
    if (k === "backtab") { this.setTab((S.tab + 3) % 4); return true; }

    if (S.tab === 1) return this.keySearch(k);
    if (/^[1-4]$/.test(k)) { this.setTab(+k - 1); return true; }
    if (k === "q") { S.screen = "shell"; this.draw(); return true; }
    if (S.tab === 0) return this.keyInstalled(k);
    if (S.tab === 2) return this.keyApps(k);
    if (S.tab === 3) return this.keyUpdates(k);
    return k !== "esc";
  };

  D.setTab = function (t) {
    this.S.tab = t; this.S.tabTick = this.S.tick; this.S.sel = {};
    this.clampCursors(); this.draw();
  };

  D.keyInstalled = function (k) {
    var S = this.S, n = this.installedList().length;
    switch (k) {
      case "down": case "j": S.inst.cursor = Math.min(n - 1, S.inst.cursor + 1); break;
      case "up": case "k": S.inst.cursor = Math.max(0, S.inst.cursor - 1); break;
      case "right": case "l": S.inst.filter = (S.inst.filter + 1) % FILTERS.length; S.inst.cursor = 0; S.inst.scroll = 0; S.sel = {}; break;
      case "left": case "h": S.inst.filter = (S.inst.filter + FILTERS.length - 1) % FILTERS.length; S.inst.cursor = 0; S.inst.scroll = 0; S.sel = {}; break;
      case "space": var c = this.current(); if (c) S.sel[c.name] = !S.sel[c.name]; break;
      case "s": S.inst.sort = (S.inst.sort + 1) % SORTS.length; break;
      case "/": this.setTab(1); return true;
      case "i": this.openModal("install"); break;
      case "d": this.openModal("remove"); break;
      case "r": this.openModal("reinstall"); break;
      case "e": this.openModal("explicit"); break;
      case "D": this.openModal("deps"); break;
      case "u": this.openModal("update"); break;
      case "O":
        var orph = window.PP.orphans().map(function (p) { return p.name; });
        if (!orph.length) { this.flash("no orphans to remove"); return true; }
        this.openModal("orphans", orph);
        break;
      case "f": this.openModal("files"); break;
      case "o": var p = this.current(); if (p) this.flash("opened " + p.url); return true;
      default: return k !== "esc";
    }
    this.draw(); return true;
  };

  D.keySearch = function (k) {
    var S = this.S, n = this.searchAllList().length;
    if (k === "down") S.search.cursor = Math.min(n - 1, S.search.cursor + 1);
    else if (k === "up") S.search.cursor = Math.max(0, S.search.cursor - 1);
    else if (k === "space") { var c = this.current(); if (c) S.sel[c.name] = !S.sel[c.name]; }
    else if (k === "enter") this.openModal("install");
    else if (k === "esc") { if (!S.search.q) return false; S.search.q = ""; S.search.cursor = 0; this.triggerAurSearch(); }
    else if (k === "backspace") { S.search.q = S.search.q.slice(0, -1); S.search.cursor = 0; this.triggerAurSearch(); }
    else if (k.length === 1) { S.search.q += k; S.search.cursor = 0; S.search.scroll = 0; this.triggerAurSearch(); }
    else return true;
    this.draw(); return true;
  };

  D.keyApps = function (k) {
    var S = this.S, list = this.appList(), a = list[S.apps.cursor];
    switch (k) {
      case "down": case "j": S.apps.cursor = Math.min(list.length - 1, S.apps.cursor + 1); break;
      case "up": case "k": S.apps.cursor = Math.max(0, S.apps.cursor - 1); break;
      case "a": S.form = { kind: "webapp", name: "", url: "", icon: "", focus: 0 }; break;
      case "t": S.form = { kind: "tui", name: "", command: "", icon: "", style: "float", focus: 0 }; break;
      case "e":
        if (a && a.source === "omarchy") { this.flash("Omarchy apps aren't edited here", true); return true; }
        if (a) S.form = a.kind === "webapp" ? { kind: "webapp", name: a.name, url: a.url, icon: "", focus: 0, editing: a } : { kind: "tui", name: a.name, command: a.command, icon: "", style: a.style || "float", focus: 0, editing: a };
        break;
      case "d": if (a) S.modal = { kind: "removeApp", app: a }; break;
      case "enter": if (a) { this.flash("launched " + a.name); return true; } break;
      default: return k !== "esc";
    }
    this.draw(); return true;
  };

  D.keyUpdates = function (k) {
    var S = this.S, list = this.updatesList(), n = list.length;
    switch (k) {
      case "down": case "j": S.updates.cursor = Math.min(n - 1, S.updates.cursor + 1); break;
      case "up": case "k": S.updates.cursor = Math.max(0, S.updates.cursor - 1); break;
      case "space": var c = this.current(); if (c) S.sel[c.name] = !S.sel[c.name]; break;
      case "enter": if (n) this.openModal("upgrade"); break;
      case "u": this.openModal("update"); break;
      case "o": var p = this.current(); if (p) this.flash("opened " + p.url); return true;
      default: return k !== "esc";
    }
    this.draw(); return true;
  };

  D.keyModal = function (k) {
    var m = this.S.modal;
    if (k === "esc") { this.S.modal = null; }
    else if (k === "enter") this.confirm();
    else if (m.kind === "confirm" && m.action === "remove" && k === "r") m.recursive = !m.recursive;
    else if (m.kind === "confirm" && m.guard.length) {
      if (k === "backspace") m.typed = m.typed.slice(0, -1);
      else if (k.length === 1 && m.typed.length < 12) m.typed += k;
    }
    this.draw(); return true;
  };

  D.keyForm = function (k) {
    var f = this.S.form, keys = f.kind === "webapp" ? ["name", "url", "icon"] : ["name", "command", "icon", "style"], field = keys[f.focus];
    if (k === "esc") this.S.form = null;
    else if (k === "tab" || k === "down") f.focus = (f.focus + 1) % keys.length;
    else if (k === "backtab" || k === "up") f.focus = (f.focus + keys.length - 1) % keys.length;
    else if (field === "style" && (k === "left" || k === "right" || k === "h" || k === "l")) f.style = f.style === "float" ? "tile" : "float";
    else if (k === "enter") {
      if (!f.name.trim()) { f.error = "name is required"; }
      else if (f.kind === "webapp" && !/^https?:\/\/\S+\.\S+/.test(f.url)) { f.error = "url must start with http:// or https://"; }
      else if (f.kind === "tui" && !f.command.trim()) { f.error = "command is required"; }
      else {
        if (f.editing) window.PP.removeApp(f.editing.kind, f.editing.name);
        var app = f.kind === "webapp" ? { kind: "webapp", name: f.name.trim(), url: f.url.trim() } : { kind: "tui", name: f.name.trim(), command: f.command.trim(), style: f.style };
        var path = window.PP.addApp(app);
        this.S.form = null;
        var list = this.appList(); this.S.apps.cursor = Math.max(0, list.findIndex(function (a) { return a.name === app.name && a.kind === app.kind; }));
        this.flash((f.editing ? "saved " : "created ") + path);
        return true;
      }
    }
    else if (field !== "style" && k === "backspace") f[field] = f[field].slice(0, -1);
    else if (field !== "style" && k === "space") f[field] += " ";
    else if (field !== "style" && k.length === 1) f[field] += k;
    this.draw(); return true;
  };

  D.canEscape = function () {
    var S = this.S;
    return !!(S.modal || S.form || S.help || (S.run && S.run.status !== "running") || (S.tab === 1 && S.search.q));
  };

  D.click = function (e) {
    var S = this.S;
    if (S.screen === "splash") { S.screen = "main"; S.tabTick = S.tick; this.draw(); return; }
    if (S.screen !== "main" || S.modal || S.form || S.help || S.run) return;
    var rect = this.pre.getBoundingClientRect(), cw = rect.width / W, lh = rect.height / H;
    var col = Math.floor((e.clientX - rect.left) / cw), row = Math.floor((e.clientY - rect.top) / lh);
    if (row === 1 && this.hitTabs) {
      for (var i = 0; i < this.hitTabs.length; i++) if (col >= this.hitTabs[i][0] && col < this.hitTabs[i][1]) { this.setTab(this.hitTabs[i][2]); this.emit("onKey", { key: String(i + 1), auto: false }); return; }
    }
    if (S.tab === 0 && row === 3 && this.hitFilters) {
      for (var f = 0; f < this.hitFilters.length; f++) if (col >= this.hitFilters[f][0] && col < this.hitFilters[f][1]) { S.inst.filter = f; S.inst.cursor = 0; this.draw(); return; }
    }
    if ((S.tab === 0 || S.tab === 1 || S.tab === 3) && this.hitList && row >= this.hitList.y0 && col <= LIST) {
      var idx = this.hitList.top + row - this.hitList.y0;
      if (idx < this.hitList.n) {
        var bucket = S.tab === 0 ? S.inst : S.tab === 1 ? S.search : S.updates;
        bucket.cursor = idx; this.draw();
      }
    }
    if (S.tab === 2 && this.hitApps) this.hitApps.forEach(function (h) { if (h[0] === row && col <= LIST) { S.apps.cursor = h[1]; } });
    this.draw();
  };

  D.reset = function () {
    this.gen++;
    window.PP.reset();
    var keep = this.S.tick;
    this.S = freshState(); this.S.tick = keep;
    this.startSplash();
  };

  // ---------------------------------------------------------------- one-click scenarios + autoplay
  var SCENARIOS = {
    overlay: [
      ["/", 250], ["type", "fd", 90, 200], ["wait", 450],
      ["enter", 350], ["enter", 950],
      ["until", "password"], ["type", "********", 65], ["enter", 220],
      ["until", "yn"], ["enter", 650],
      ["wait", 550], ["l", 0], ["wait", 950], ["F2", 0],
      ["until", "end"], ["wait", 1600], ["any", 200]
    ],
    aur: [
      ["/", 250], ["type", "ghostty", 80, 200], ["wait", 850],
      ["enter", 450], ["enter", 950],
      ["until", "password"], ["type", "********", 65], ["enter", 220],
      ["until", "yn"], ["enter", 650],
      ["until", "end"], ["wait", 1500], ["any", 200]
    ],
    updates: [
      ["4", 300], ["wait", 900], ["j", 300], ["enter", 600],
      ["wait", 1600], ["esc", 200], ["u", 500], ["enter", 950],
      ["until", "end"], ["wait", 1600], ["any", 200]
    ],
    orphans: [
      ["1", 250], ["l", 260], ["l", 260], ["l", 260], ["wait", 650],
      ["O", 450], ["enter", 1000],
      ["until", "password"], ["type", "********", 65], ["enter", 220],
      ["until", "yn"], ["enter", 650],
      ["until", "end"], ["wait", 1500], ["any", 200]
    ],
    apps: [
      ["3", 300], ["wait", 750],
      ["a", 450], ["type", "Notion", 90, 220], ["tab", 260], ["type", "https://notion.so", 60, 180], ["enter", 600],
      ["wait", 1400], ["d", 500], ["wait", 950], ["esc", 200]
    ]
  };

  var SCRIPT = [
    ["wait", 900],
    ["4", 500], ["wait", 1100], ["j", 360], ["enter", 650], ["wait", 1700], ["esc", 200],
    ["u", 650], ["enter", 1100],
    ["until", "end"], ["wait", 1500], ["any", 300],
    ["1", 650], ["l", 350], ["l", 350], ["l", 350], ["wait", 750],
    ["O", 550], ["enter", 1200],
    ["until", "password"], ["type", "********", 75], ["enter", 260],
    ["until", "yn"], ["enter", 750],
    ["wait", 450], ["l", 0], ["wait", 850], ["F2", 0],
    ["until", "end"], ["wait", 1500], ["any", 300],
    ["/", 700], ["type", "ghostty", 100, 300], ["wait", 1100],
    ["enter", 700], ["enter", 1100],
    ["until", "password"], ["type", "********", 75], ["enter", 260],
    ["until", "yn"], ["enter", 750],
    ["until", "end"], ["wait", 1500], ["any", 300],
    ["3", 700], ["wait", 900], ["j", 380], ["j", 380], ["wait", 1100],
    ["a", 600], ["type", "Notion", 100, 300], ["tab", 350], ["type", "https://notion.so", 65, 220], ["enter", 700],
    ["wait", 1400]
  ];

  D.runSteps = async function (steps, alive) {
    var self = this;
    var sleep = function (ms) {
      return new Promise(function (res) {
        var left = ms;
        var t = function () {
          if (!alive()) return res(false);
          if (self.paused) return setTimeout(t, 180);
          left -= 45; if (left <= 0) res(true); else setTimeout(t, 45);
        };
        t();
      });
    };
    var until = function (what) {
      return new Promise(function (res) {
        var t = function () {
          if (!alive()) return res(false);
          var r = self.S.run;
          if (what === "end" ? (r && r.status !== "running") : (r && r.wait && r.wait.type === what)) return res(true);
          setTimeout(t, 70);
        };
        t();
      });
    };
    for (var i = 0; i < steps.length; i++) {
      var s = steps[i];
      if (s[0] === "wait") { if (!(await sleep(s[1]))) return false; continue; }
      if (s[0] === "until") { if (!(await until(s[1]))) return false; if (!(await sleep(360))) return false; continue; }
      if (s[0] === "type") {
        if (!(await sleep(s[3] || 220))) return false;
        var chars = Array.from(s[1]);
        for (var c = 0; c < chars.length; c++) { if (!(await sleep(s[2]))) return false; this.key(chars[c], true); }
        continue;
      }
      if (!(await sleep(s[1]))) return false;
      this.key(s[0] === "any" ? "enter" : s[0], true);
    }
    return true;
  };

  D.runScenario = function (name) {
    var steps = SCENARIOS[name];
    if (!steps) return;
    this.setAutoplay(false);
    var ag = ++this.autoGen, self = this;
    window.PP.reset();
    this.gen++;
    var keep = this.S.tick;
    this.S = freshState(); this.S.tick = keep; this.S.screen = "main"; this.S.tabTick = keep;
    this.draw();
    this.runSteps(steps, function () { return ag === self.autoGen; });
  };

  D.setAutoplay = function (on) {
    if (on === this.auto) return;
    this.auto = on;
    this.emit("onAutoplay", on);
    if (on) this.playLoop(++this.autoGen);
    else this.autoGen++;
  };
  D.autoGen = 0;

  D.playLoop = async function (ag) {
    var self = this;
    var alive = function () { return self.auto && ag === self.autoGen; };
    while (alive()) {
      this.reset();
      var ok = await this.runSteps([["wait", 1650]].concat(SCRIPT), alive);
      if (!ok) return;
    }
  };

  window.PPDemo = { mount: function (el, opts) { return new Demo(el, opts); }, W: W, H: H };
})();
