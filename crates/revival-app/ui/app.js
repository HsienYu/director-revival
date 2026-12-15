// Director Revival desktop UI. Talks to Rust commands only; inserts data as
// text, never as HTML.
(function () {
  "use strict";
  var T = window.__TAURI__;
  var invoke = T.core.invoke;
  var busy = false;

  function $(id) { return document.getElementById(id); }
  function el(tag, cls, text) {
    var e = document.createElement(tag);
    if (cls) { e.className = cls; }
    if (text !== undefined && text !== null) { e.textContent = String(text); }
    return e;
  }

  function setBusy(on, message) {
    busy = on;
    $("drop").classList.toggle("busy", on);
    $("choose").disabled = on;
    $("choose-folder").disabled = on;
    var s = $("status");
    while (s.firstChild) { s.removeChild(s.firstChild); }
    if (on) {
      s.appendChild(el("span", "spinner"));
      s.appendChild(el("span", null, message));
      s.hidden = false;
    } else {
      s.hidden = true;
    }
  }

  function name(path) { return path.split("/").pop(); }

  function movieLine(m) {
    if (m.error) { return el("li", "bad", m.label + ": not exported (" + m.error + ")"); }
    var text = m.label + ": " + m.exported + " exported, " + m.unsupported + " unsupported, " + m.skipped + " skipped, " + m.failed + " failed";
    if (m.lingo === "off") { text += "; Lingo not restored"; }
    else if (m.lingo.indexOf("failed") === 0) { text += "; Lingo restoration failed"; }
    else { text += "; " + m.lingo + " Lingo scripts"; }
    var li = el("li", m.failed || m.lingo.indexOf("failed") === 0 ? "bad" : null, text);
    // what a visitor can do, and whether the player supports what it uses
    var lines = m.controls_lines || [];
    var items = m.compat_items || [];
    if (lines.length || m.compat_summary || m.controls) {
      var box = el("div", "movie-info");
      if (lines.length) {
        box.appendChild(el("div", "info-title", "Controls"));
        var ul = el("ul", "info-list");
        lines.forEach(function (l) { ul.appendChild(el("li", null, l)); });
        box.appendChild(ul);
      } else if (m.controls) {
        box.appendChild(el("div", "info-title", "Controls: " + m.controls));
      }
      if (m.compat_summary) {
        box.appendChild(el("div", "info-title", "Compatibility: " + m.compat_summary));
        if (items.length) {
          var cl = el("ul", "info-list");
          items.forEach(function (it) {
            var row = el("li", null);
            var badge = el("span", "badge " + it.status.replace(/[^a-z]/g, "-"), it.status);
            row.appendChild(badge);
            row.appendChild(document.createTextNode(" " + it.name + (it.uses > 1 ? " (" + it.uses + ")" : "") + (it.note ? ": " + it.note : "")));
            cl.appendChild(row);
          });
          box.appendChild(cl);
        }
      }
      li.appendChild(box);
    }
    return li;
  }

  // one card per library entry, keyed by id
  var cards = {};

  // A button that asks once more before acting: the first click changes its
  // label, a second click within a few seconds runs `action`.
  function confirmButton(label, ask, action) {
    var b = el("button", "btn", label);
    b.type = "button";
    var armed = null;
    b.addEventListener("click", function () {
      if (busy) { return; }
      if (!armed) {
        b.textContent = ask;
        b.classList.add("armed");
        armed = setTimeout(function () { armed = null; b.textContent = label; b.classList.remove("armed"); }, 4000);
        return;
      }
      clearTimeout(armed);
      armed = null;
      b.textContent = label;
      b.classList.remove("armed");
      action();
    });
    return b;
  }

  function showResult(view, append) {
    var card = el("article", "card");
    card.appendChild(el("h2", null, view.title));
    card.appendChild(el("p", "path", view.out_dir));
    if (view.reused) {
      card.appendChild(el("p", "note", "Already in your library: this is its existing export. Use Re-export to export it again."));
    }
    var list = el("ul");
    view.movies.forEach(function (m) { list.appendChild(movieLine(m)); });
    card.appendChild(list);
    var actions = el("div", "actions");
    if (view.play_url) {
      // a project: the whole work from its start movie, as the projector did
      var playAll = el("button", "btn primary", "Play");
      playAll.type = "button";
      playAll.addEventListener("click", function () {
        invoke("open_player", { url: view.play_url, title: view.title }).catch(report);
      });
      actions.appendChild(playAll);
    }
    view.movies.forEach(function (m) {
      if (!m.play_url || view.play_url) { return; }
      var play = el("button", "btn primary", view.movies.length > 1 ? "Play " + m.label : "Play");
      play.type = "button";
      play.addEventListener("click", function () {
        invoke("open_player", { url: m.play_url, title: view.movies.length > 1 ? m.label : view.title }).catch(report);
      });
      actions.appendChild(play);
    });
    if (view.viewer) {
      var open = el("button", "btn", "Open Viewer");
      open.type = "button";
      open.addEventListener("click", function () { invoke("open_in_browser", { path: view.viewer }).catch(report); });
      actions.appendChild(open);
    }
    var reveal = el("button", "btn", "Show in Finder");
    reveal.type = "button";
    reveal.addEventListener("click", function () { invoke("reveal_in_finder", { path: view.out_dir }).catch(report); });
    actions.appendChild(reveal);
    var siteNote = el("p", "note");
    siteNote.hidden = true;
    var previewBtn = el("button", "btn", "Preview Site");
    previewBtn.type = "button";
    previewBtn.hidden = !view.site;
    previewBtn.addEventListener("click", function () { invoke("preview_site", { id: view.id }).catch(report); });
    var siteBtn = el("button", "btn", "Export Static Site");
    siteBtn.type = "button";
    siteBtn.addEventListener("click", function () {
      if (busy) { return; }
      setBusy(true, "Writing a static site for \u201c" + view.title + "\u201d\u2026");
      invoke("export_site", { id: view.id }).then(function (dir) {
        while (siteNote.firstChild) { siteNote.removeChild(siteNote.firstChild); }
        siteNote.appendChild(document.createTextNode("Static site written to " + dir + ". Use Preview Site to play it in your browser; opening its index.html from disk does not play. To publish it, upload the folder to a web host (see README.txt inside). "));
        previewBtn.hidden = false;
        var show = el("button", "btn", "Show Site in Finder");
        show.type = "button";
        show.addEventListener("click", function () { invoke("reveal_in_finder", { path: dir }).catch(report); });
        siteNote.appendChild(show);
        siteNote.hidden = false;
      }, report).then(function () { setBusy(false); });
    });
    if (view.movies.some(function (m) { return m.play_url; })) { actions.appendChild(siteBtn); actions.appendChild(previewBtn); }
    if (!view.source_missing) {
      actions.appendChild(confirmButton("Re-export", "Replace this export?", function () {
        setBusy(true, "Exporting “" + view.title + "” again…");
        invoke("reexport", { id: view.id })
          .then(function (v) { showResult(v); }, report)
          .then(function () { setBusy(false); });
      }));
    }
    actions.appendChild(confirmButton("Remove from Library", "Move export to Trash?", function () {
      invoke("remove_from_library", { id: view.id }).then(function () {
        if (cards[view.id]) { cards[view.id].remove(); delete cards[view.id]; }
      }, report);
    }));
    card.appendChild(actions);
    card.appendChild(siteNote);
    if (view.source_missing) {
      card.appendChild(el("p", "note", "The original file is no longer at " + view.source + ", so it cannot be exported again. The export still plays."));
    }
    if (view.outdated && !view.source_missing) {
      card.appendChild(el("p", "note bad", "This export was made without the video or Lingo tools, so it may not play. Use Re-export to repair it."));
    }
    if (!view.lingo_available) {
      card.appendChild(el("p", "note", "ProjectorRays was not found, so Lingo was not restored and compressed Shockwave movies cannot be exported."));
    }
    card.appendChild(el("p", view.incomplete ? "note bad" : "note ok",
      view.incomplete ? view.incomplete + " movie(s) not fully exported; see manifest.csv." : "Done."));
    var results = $("results");
    var old = cards[view.id];
    cards[view.id] = card;
    if (old) { old.remove(); }
    if (append) { results.appendChild(card); }
    else { results.insertBefore(card, results.firstChild); }
  }

  function report(err) {
    var card = el("article", "card");
    card.appendChild(el("h2", "bad", "Could not export"));
    card.appendChild(el("p", "path", String(err)));
    $("results").insertBefore(card, $("results").firstChild);
  }

  function run(path) {
    if (busy || !path) { return; }
    setBusy(true, "Exporting \u201c" + name(path) + "\u201d\u2026");
    invoke("export_file", { path: path, encoding: $("encoding").value })
      .then(showResult, report)
      .then(function () { setBusy(false); });
  }

  // the library: everything added before, newest first
  invoke("library_list").then(function (lib) {
    if (lib.note) {
      var c = el("article", "card");
      c.appendChild(el("p", "note bad", "The saved library could not be read: " + lib.note));
      $("results").appendChild(c);
    }
    lib.entries.forEach(function (v) { showResult(v, true); });
  }, report);

  $("choose").addEventListener("click", function () {
    if (busy) { return; }
    invoke("choose_file").then(function (p) { if (p) { run(p); } }, report);
  });
  $("choose-folder").addEventListener("click", function () {
    if (busy) { return; }
    invoke("choose_folder").then(function (p) { if (p) { run(p); } }, report);
  });

  var drop = $("drop");
  T.webview.getCurrentWebview().onDragDropEvent(function (e) {
    var t = e.payload.type;
    if (t === "enter" || t === "over") { drop.classList.add("over"); }
    else if (t === "leave") { drop.classList.remove("over"); }
    else if (t === "drop") {
      drop.classList.remove("over");
      if (e.payload.paths && e.payload.paths.length) { run(e.payload.paths[0]); }
    }
  });
})();
