// Director Revival viewer. All data comes from data.js (window.REVIVAL_DATA)
// and is inserted only as text or attributes, never as HTML.
(function () {
  "use strict";
  var DATA = window.REVIVAL_DATA;
  var PAGE = 300;
  var state = { movie: 0, tab: "members", lib: null, kind: null, query: "", shown: PAGE, selected: null, script: 0 };

  function $(id) { return document.getElementById(id); }
  function el(tag, attrs, text) {
    var e = document.createElement(tag);
    if (attrs) { for (var k in attrs) { if (attrs[k] !== null && attrs[k] !== undefined) { e.setAttribute(k, String(attrs[k])); } } }
    if (text !== undefined && text !== null) { e.textContent = String(text); }
    return e;
  }
  function clear(node) { while (node.firstChild) { node.removeChild(node.firstChild); } }
  // Percent-encode every path segment: names may contain '#', '%', '?', spaces.
  function href(movie, path) {
    var parts = (movie.dir ? movie.dir + "/" + path : path).split("/");
    return parts.map(encodeURIComponent).join("/");
  }
  function isImage(p) { return /\.(png|jpe?g|gif|bmp)$/i.test(p || ""); }
  function isAudio(p) { return /\.(wav|mp3|aiff?)$/i.test(p || ""); }
  function isVideo(p) { return /\.(mp4|m4v)$/i.test(p || ""); }
  function movie() { return DATA.movies[state.movie]; }

  function counts(list, key) {
    var c = {};
    list.forEach(function (m) { c[m[key]] = (c[m[key]] || 0) + 1; });
    return c;
  }
  function filtered() {
    var q = state.query.toLowerCase();
    return movie().members.filter(function (m) {
      if (state.lib !== null && m.lib !== state.lib) { return false; }
      if (state.kind !== null && m.kind !== state.kind) { return false; }
      if (q && (m.name || "").toLowerCase().indexOf(q) < 0 && String(m.num) !== q) { return false; }
      return true;
    });
  }

  function renderTabs() {
    var tabs = $("tabs");
    clear(tabs);
    [["members", "Members"], ["lingo", "Lingo (" + movie().lingo.length + ")"], ["controls", "Controls"], ["about", "About"]].forEach(function (t) {
      var b = el("button", { role: "tab", "aria-selected": state.tab === t[0] ? "true" : "false" }, t[1]);
      b.addEventListener("click", function () { state.tab = t[0]; render(); });
      tabs.appendChild(b);
    });
  }

  function option(label, count, pressed, onClick) {
    var b = el("button", { "class": "opt", "aria-pressed": pressed ? "true" : "false" });
    b.appendChild(el("span", null, label));
    b.appendChild(el("span", { "class": "count" }, count));
    b.addEventListener("click", onClick);
    return b;
  }

  function renderFilters() {
    var f = $("filters");
    clear(f);
    if (state.tab !== "members") { f.hidden = true; return; }
    f.hidden = false;
    var search = el("input", { type: "search", "class": "search", placeholder: "Search name or number", "aria-label": "Search" });
    search.value = state.query;
    search.addEventListener("input", function () { state.query = search.value; state.shown = PAGE; renderContent(); });
    f.appendChild(search);
    var members = movie().members;
    var groups = [["Cast library", "lib", movie().libraries], ["Type", "kind", Object.keys(counts(members, "kind")).sort()]];
    groups.forEach(function (g) {
      var box = el("div", { "class": "group" });
      box.appendChild(el("h2", null, g[0]));
      var c = counts(members, g[1]);
      box.appendChild(option("All", members.length, state[g[1]] === null, function () { state[g[1]] = null; state.shown = PAGE; render(); }));
      g[2].forEach(function (v) {
        box.appendChild(option(v, c[v] || 0, state[g[1]] === v, function () { state[g[1]] = v; state.shown = PAGE; render(); }));
      });
      f.appendChild(box);
    });
  }

  function thumb(m) {
    var t = el("div", { "class": "thumb" });
    if (m.file && isImage(m.file)) {
      t.appendChild(el("img", { src: href(movie(), m.file), alt: "", decoding: "async" }));
    } else {
      var glyph = m.file && isVideo(m.file) ? "video" :
        ({ field: "T", text: "T", button: "T", sound: "♪", script: "{ }", palette: "▦", filmloop: "▶", shape: "▲" }[m.kind] || "?");
      t.appendChild(el("span", { "class": "glyph" }, glyph));
    }
    return t;
  }

  function renderMembers(c) {
    var list = filtered();
    c.appendChild(el("p", { "class": "summary" }, list.length + " of " + movie().members.length + " members"));
    var grid = el("div", { "class": "grid" });
    list.slice(0, state.shown).forEach(function (m) {
      var card = el("button", { "class": "card", "aria-current": state.selected === m ? "true" : "false", title: m.lib + " #" + m.num + (m.name ? " " + m.name : "") });
      card.appendChild(thumb(m));
      var label = el("div", { "class": "label" });
      label.appendChild(el("span", { "class": "num" }, "#" + m.num));
      label.appendChild(document.createTextNode(m.name || m.kind));
      card.appendChild(label);
      card.appendChild(el("div", { "class": "status " + m.status }, m.kind + " · " + m.status));
      card.addEventListener("click", function () { state.selected = m; renderDetail(); renderContent(); });
      grid.appendChild(card);
    });
    c.appendChild(grid);
    if (list.length > state.shown) {
      var more = el("button", { "class": "btn more" }, "Show more (" + (list.length - state.shown) + " left)");
      more.addEventListener("click", function () { state.shown += PAGE; renderContent(); });
      c.appendChild(more);
    }
  }

  function renderLingo(c) {
    var scripts = movie().lingo;
    if (!scripts.length) {
      c.appendChild(el("p", { "class": "hint" }, "No Lingo was restored for this movie (ProjectorRays was not available, or the movie has no scripts)."));
      return;
    }
    var wrap = el("div", { "class": "lingo" });
    var listBox = el("div", { "class": "lingo-list" });
    scripts.forEach(function (s, i) {
      var name = s.path.split("/").pop().replace(/\.ls$/, "");
      listBox.appendChild(option(name, "", state.script === i, function () { state.script = i; renderContent(); }));
    });
    var code = el("div", { "class": "code" });
    var s = scripts[Math.min(state.script, scripts.length - 1)];
    code.appendChild(el("p", { "class": "summary" }, s.path));
    code.appendChild(el("pre", null, s.source));
    wrap.appendChild(listBox);
    wrap.appendChild(code);
    c.appendChild(wrap);
  }

  // what the viewer can do: mouse, keyboard, pointer and timer inputs read
  // from the restored Lingo (controls.json, embedded as a string)
  function renderControls(c) {
    var m = movie();
    var box = el("div", { "class": "about controls" });
    box.appendChild(el("h2", null, "Controls"));
    var data = null;
    if (typeof m.controls === "string") {
      try { data = JSON.parse(m.controls); } catch (e) { data = null; }
    }
    if (!data || !data.controls) {
      box.appendChild(el("p", { "class": "summary" }, "No controls were found. They are read from the restored Lingo; without ProjectorRays there is none."));
      c.appendChild(box);
      return;
    }
    box.appendChild(el("p", { "class": "summary" }, String(data.summary || "")));
    if (data.lines && data.lines.length) {
      var ul = el("ul");
      data.lines.forEach(function (l) { ul.appendChild(el("li", null, String(l))); });
      box.appendChild(ul);
    }
    var labels = { mouse: "Mouse", keyboard: "Keyboard", pointer: "Pointer", timer: "Timer" };
    var table = el("table", { "class": "controls-table" });
    var head = el("tr");
    ["Input", "Event", "Keys", "What it does", "Script"].forEach(function (h) { head.appendChild(el("th", null, h)); });
    table.appendChild(head);
    data.controls.forEach(function (k) {
      var tr = el("tr");
      tr.appendChild(el("td", null, labels[k.device] || String(k.device)));
      tr.appendChild(el("td", null, String(k.event || "")));
      tr.appendChild(el("td", null, (k.keys || []).join(", ")));
      tr.appendChild(el("td", null, (k.actions || []).join("; ") || "-"));
      tr.appendChild(el("td", null, String(k.script || "") + (k.scope === "behavior" ? " (on sprites)" : "")));
      table.appendChild(tr);
    });
    box.appendChild(table);
    // compatibility: the Xtras and linked media the movie uses (compat.json)
    var compat = null;
    if (typeof m.compat === "string") {
      try { compat = JSON.parse(m.compat); } catch (e) { compat = null; }
    }
    if (compat) {
      box.appendChild(el("h2", null, "Compatibility"));
      box.appendChild(el("p", { "class": "summary" }, String(compat.summary || "")));
      if (compat.items && compat.items.length) {
        var ct = el("table", { "class": "controls-table" });
        var ch = el("tr");
        ["Status", "Name", "Kind", "Uses", "Note"].forEach(function (h) { ch.appendChild(el("th", null, h)); });
        ct.appendChild(ch);
        compat.items.forEach(function (it) {
          var tr = el("tr");
          [it.status, it.name, it.kind, it.uses, it.note].forEach(function (v) { tr.appendChild(el("td", null, String(v === undefined ? "" : v))); });
          ct.appendChild(tr);
        });
        box.appendChild(ct);
      }
    }
    c.appendChild(box);
  }

  function renderAbout(c) {
    var m = movie();
    var box = el("div", { "class": "about" });
    box.appendChild(el("h2", null, m.label));
    var dl = el("dl");
    var st = counts(m.members, "status");
    [["Members", m.members.length], ["Exported", st.exported || 0], ["Unsupported", st.unsupported || 0], ["Skipped", st.skipped || 0], ["Failed", st.failed || 0], ["Lingo scripts", m.lingo.length], ["Cast libraries", m.libraries.join(", ")], ["Generated by", DATA.generator]].forEach(function (r) {
      dl.appendChild(el("dt", null, r[0]));
      dl.appendChild(el("dd", null, r[1]));
    });
    box.appendChild(dl);
    var p = el("p");
    p.appendChild(el("a", { href: href(m, "manifest.csv") }, "manifest.csv"));
    p.appendChild(document.createTextNode(" lists every member with its file and status."));
    box.appendChild(p);
    c.appendChild(box);
  }

  function renderContent() {
    var c = $("content");
    clear(c);
    if (state.tab === "members") { renderMembers(c); }
    else if (state.tab === "lingo") { renderLingo(c); }
    else if (state.tab === "controls") { renderControls(c); }
    else { renderAbout(c); }
  }

  function renderDetail() {
    var d = $("detail");
    clear(d);
    d.hidden = state.tab !== "members";
    var m = state.selected;
    if (!m) { d.appendChild(el("p", { "class": "hint" }, "Select a member to see its details.")); return; }
    d.appendChild(el("h2", null, "#" + m.num + (m.name ? " " + m.name : "")));
    if (m.file && isImage(m.file)) {
      var pi = el("div", { "class": "preview image" });
      pi.appendChild(el("img", { src: href(movie(), m.file), alt: m.name || ("member " + m.num) }));
      d.appendChild(pi);
    } else if (m.file && isAudio(m.file)) {
      d.appendChild(el("audio", { controls: "", src: href(movie(), m.file) }));
    } else if (m.file && isVideo(m.file)) {
      var pv = el("div", { "class": "preview video" });
      pv.appendChild(el("video", { controls: "", preload: "metadata", src: href(movie(), m.file) }));
      d.appendChild(pv);
    } else if (m.text !== undefined) {
      var pt = el("div", { "class": "preview" });
      pt.appendChild(el("pre", null, m.text));
      d.appendChild(pt);
    }
    if (m.original && isAudio(m.original) && !(m.file && isAudio(m.file))) {
      d.appendChild(el("audio", { controls: "", src: href(movie(), m.original) }));
    }
    var dl = el("dl");
    var rows = [["Cast", m.lib], ["Type", m.kind], ["Status", m.status]];
    if (m.w !== null) { rows.push(["Size", m.w + " × " + m.h]); }
    if (m.bpp !== null) { rows.push(["Depth", m.bpp + "-bit"]); }
    if (m.regX !== null) { rows.push(["Reg. point", m.regX + ", " + m.regY]); }
    if (m.note) { rows.push(["Note", m.note]); }
    rows.forEach(function (r) { dl.appendChild(el("dt", null, r[0])); dl.appendChild(el("dd", null, r[1])); });
    d.appendChild(dl);
    [["file", "Open exported file"], ["original", "Open original media"]].forEach(function (k) {
      if (m[k[0]]) {
        var p = el("p");
        p.appendChild(el("a", { href: href(movie(), m[k[0]]) }, k[1]));
        d.appendChild(p);
      }
    });
  }

  function render() {
    // the side panels exist only on the Members tab; other tabs use one column
    $("main").className = state.tab === "members" ? "" : "single";
    renderTabs();
    renderFilters();
    renderContent();
    renderDetail();
  }

  function init() {
    if (!DATA || !DATA.movies || !DATA.movies.length) {
      $("content").appendChild(el("p", { "class": "hint" }, "No data: data.js is missing or empty."));
      return;
    }
    document.title = DATA.title + " — Director Revival";
    $("title").textContent = DATA.title;
    var sel = $("movie");
    if (DATA.movies.length > 1) {
      sel.hidden = false;
      DATA.movies.forEach(function (m, i) { sel.appendChild(el("option", { value: i }, m.label)); });
      sel.addEventListener("change", function () {
        state = { movie: Number(sel.value), tab: state.tab, lib: null, kind: null, query: "", shown: PAGE, selected: null, script: 0 };
        render();
      });
    }
    applyHash();
    render();
  }

  // Deep links: #movie=2, #tab=lingo&script=3, #lib=homme&num=5, #q=name. Values are
  // only compared against the data, never inserted as markup.
  function applyHash() {
    var params = {};
    location.hash.replace(/^#/, "").split("&").forEach(function (pair) {
      var i = pair.indexOf("=");
      if (i > 0) {
        try { params[decodeURIComponent(pair.slice(0, i))] = decodeURIComponent(pair.slice(i + 1)); } catch (e) { /* ignore malformed */ }
      }
    });
    if (params.movie !== undefined) {
      var mi = parseInt(params.movie, 10);
      if (mi >= 0 && mi < DATA.movies.length) { state.movie = mi; $("movie").value = String(mi); }
    }
    if (params.tab === "members" || params.tab === "lingo" || params.tab === "controls" || params.tab === "about") { state.tab = params.tab; }
    if (params.script !== undefined) {
      var n = parseInt(params.script, 10);
      if (n >= 0 && n < movie().lingo.length) { state.script = n; }
    }
    if (params.q !== undefined) { state.query = params.q; }
    if (params.num !== undefined) {
      var num = parseInt(params.num, 10);
      var found = movie().members.filter(function (m) {
        return m.num === num && (params.lib === undefined || m.lib === params.lib);
      })[0];
      if (found) { state.selected = found; state.lib = found.lib; }
    }
  }

  init();
})();
