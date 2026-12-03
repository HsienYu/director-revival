// Static-site player. Loaded twice: once before the dirplayer polyfill (error
// capture, controls) and once after it (data-start: puts the movie on the
// page). Accepts only a relative path inside this site's movie/ folder.
// Inserts nothing as HTML.
(function () {
  "use strict";
  var me = document.currentScript;
  if (me && me.hasAttribute("data-start")) { start(); return; }

  function showMessage(prefix, detail) {
    var m = document.getElementById("message");
    if (!m) { return; }
    while (m.firstChild) { m.removeChild(m.firstChild); }
    m.appendChild(document.createTextNode(prefix));
    if (detail) {
      var code = document.createElement("code");
      code.textContent = String(detail).replace(/[\p{Cc}\p{Cf}\u2028\u2029]/gu, " ").slice(0, 200);
      m.appendChild(code);
    }
    m.hidden = false;
  }

  // dirplayer stops the movie on a Lingo script error and reports it with alert()
  window.alert = function (msg) {
    var text = String(msg);
    if (/^Script error/.test(text)) {
      showMessage("The movie stopped because of a Lingo error. Restart plays it again. Error: ",
        text.replace(/^Script error:\s*/, ""));
    }
  };

  // scale mode, read by dirplayer (patched) before it mounts: fit, fill, none
  var MODES = ["fit", "fill", "none"];
  var mode = "fit";
  try { mode = localStorage.getItem("revival.scaleMode") || "fit"; } catch (e) { /* storage unavailable */ }
  if (MODES.indexOf(mode) < 0) { mode = "fit"; }
  window.__dirplayerScaleMode = mode;
  var size = /(?:^#|&)stage=(\d{1,4})x(\d{1,4})(?:&|$)/.exec(location.hash);
  if (size && parseInt(size[1], 10) > 0 && parseInt(size[2], 10) > 0) {
    window.__dirplayerStageSize = [parseInt(size[1], 10), parseInt(size[2], 10)];
  } else {
    window.__dirplayerStageSize = [800, 600];
  }

  function mark() {
    var buttons = document.querySelectorAll("#toolbar [data-mode]");
    for (var i = 0; i < buttons.length; i++) {
      buttons[i].setAttribute("aria-pressed", buttons[i].getAttribute("data-mode") === mode ? "true" : "false");
    }
  }
  function setMode(m) {
    if (MODES.indexOf(m) < 0) { return; }
    mode = m;
    window.__dirplayerScaleMode = m;
    try { localStorage.setItem("revival.scaleMode", m); } catch (e) { /* storage unavailable */ }
    mark();
    window.dispatchEvent(new Event("dirplayer-scale-mode"));
  }
  function toggleFullscreen() {
    var d = document, el = d.documentElement;
    if (d.fullscreenElement || d.webkitFullscreenElement) {
      (d.exitFullscreen || d.webkitExitFullscreen).call(d);
    } else if (el.requestFullscreen) {
      el.requestFullscreen().catch(function () { /* refused */ });
    } else if (el.webkitRequestFullscreen) {
      el.webkitRequestFullscreen();
    }
  }

  document.addEventListener("DOMContentLoaded", function () {
    var bar = document.getElementById("toolbar");
    var buttons = bar.querySelectorAll("[data-mode]");
    for (var i = 0; i < buttons.length; i++) {
      buttons[i].addEventListener("click", function (e) { setMode(e.currentTarget.getAttribute("data-mode")); e.currentTarget.blur(); });
    }
    document.getElementById("restart").addEventListener("click", function () { location.reload(); });
    var fs = document.getElementById("fullscreen");
    if (!(document.documentElement.requestFullscreen || document.documentElement.webkitRequestFullscreen)) {
      fs.hidden = true;
    }
    fs.addEventListener("click", function () { fs.blur(); toggleFullscreen(); });
    mark();
    // the controls stay hidden until the pointer comes near the top edge
    var timer = null;
    document.addEventListener("mousemove", function (e) {
      if (e.clientY < 60) {
        bar.classList.add("visible");
        clearTimeout(timer);
        timer = setTimeout(function () { bar.classList.remove("visible"); }, 2000);
      }
    }, true);
  });

  function start() {
    var hash = location.hash.replace(/^#/, "");
    var movie = /(?:^|&)movie=([^&]*)/.exec(hash);
    var rel = movie ? decodeURIComponent(movie[1]) : "";
    // movie/<file> (one movie) or play/<path> (the playable layout of a
    // project); relative to this page, no "..", no backslashes
    if (!/^(movie|play)\/([^\/\\\u0000-\u001f]+\/)*[^\/\\\u0000-\u001f]+\.(dir|dxr|dcr|cst|cxt|cct)$/i.test(rel) || /(^|\/)\.\.?(\/|$)/.test(rel)) {
      showMessage("No movie to play. Choose one under All movies.", null);
      return;
    }
    var url = new URL(rel, location.href);
    if (url.origin !== location.origin) { return; }
    if (location.protocol === "file:") {
      showMessage("This page must be served by a web server; see README.txt. Opening it as a file does not play the movie.", null);
      return;
    }
    // the stage fills the window; dirplayer fits the movie inside it
    var embed = document.createElement("embed");
    embed.setAttribute("src", url.href);
    embed.setAttribute("type", "application/x-director");
    embed.setAttribute("width", "100%");
    embed.setAttribute("height", "100%");
    document.getElementById("stage").appendChild(embed);
    // embedded PFR fonts draw correctly only in dirplayer's outline mode
    var tries = 0;
    (function useOutlineGlyphs() {
      var vm = window.__vm;
      if (vm && typeof vm.set_glyph_preference === "function") {
        vm.set_glyph_preference("outline");
        if (typeof vm.clear_font_cache === "function") { vm.clear_font_cache(); }
        return;
      }
      if (++tries < 400) { setTimeout(useOutlineGlyphs, 25); }
    })();
  }
})();
