// Player window controls: scale mode (page zoom, set by the app) and restart.
// Inserts nothing as HTML; the only command it may call is set_scale_mode.
(function () {
  "use strict";
  var KEY = "revival.scaleMode";
  var MODES = ["fit", "fill", "none"];
  var mode = "fit";
  try { mode = localStorage.getItem(KEY) || "fit"; } catch (e) { /* storage unavailable */ }
  if (MODES.indexOf(mode) < 0) { mode = "fit"; }

  function invoke(cmd, args) {
    var t = window.__TAURI__;
    return t && t.core ? t.core.invoke(cmd, args) : Promise.resolve();
  }

  // --- error capture (runs before the dirplayer polyfill loads) ---
  // dirplayer stops the whole movie on a Lingo script error and reports it
  // with alert(), which the app window does not show. Capture it, tell the
  // viewer, and keep a log the app can read (player_log, player window only).
  var pending = [], dropped = 0, flushTimer = null;
  function flush() {
    flushTimer = null;
    var batch = pending.splice(0, 49); // room for the "dropped" note (50 per call)
    if (dropped) { batch.push("(" + dropped + " more lines dropped)"); dropped = 0; }
    if (batch.length) { invoke("player_log", { lines: batch }).catch(function () { /* outside the app */ }); }
    if (pending.length) { flushTimer = setTimeout(flush, 1000); }
  }
  function record(line) {
    if (pending.length >= 200) { dropped++; return; }
    pending.push(String(line).slice(0, 4000));
    if (!flushTimer) { flushTimer = setTimeout(flush, 500); }
  }
  function showStopped(msg) {
    var m = document.getElementById("message");
    if (!m) { return; }
    // the error text comes from the movie: no control or format characters,
    // bounded, and shown apart from the app's own wording
    var detail = msg.replace(/^Script error:\s*/, "").replace(/[\p{Cc}\p{Cf}\u2028\u2029]/gu, " ").slice(0, 200);
    while (m.firstChild) { m.removeChild(m.firstChild); }
    m.appendChild(document.createTextNode("The movie stopped because of a Lingo error. Restart plays it again; details are in the player log. Error: "));
    var code = document.createElement("code");
    code.textContent = detail;
    m.appendChild(code);
    m.hidden = false;
  }
  var consoleError = console.error;
  console.error = function () {
    try { record(Array.prototype.map.call(arguments, String).join(" ")); } catch (e) { /* ignore */ }
    return consoleError.apply(console, arguments);
  };
  window.alert = function (msg) {
    var text = String(msg);
    record("alert: " + text);
    if (/^Script error/.test(text)) { showStopped(text); }
  };
  window.addEventListener("error", function (e) {
    record("page error: " + e.message + " (" + e.filename + ":" + e.lineno + ")");
  });
  window.addEventListener("unhandledrejection", function (e) {
    var r = e.reason;
    record("unhandled rejection: " + (r && r.stack ? r.stack : String(r)));
  });
  record("start " + location.hash.replace(/^#/, "").slice(0, 300));
  function mark() {
    var buttons = document.querySelectorAll("#toolbar [data-mode]");
    for (var i = 0; i < buttons.length; i++) {
      buttons[i].setAttribute("aria-pressed", buttons[i].getAttribute("data-mode") === mode ? "true" : "false");
    }
  }
  function setMode(m) {
    if (MODES.indexOf(m) < 0) { return; }
    mode = m;
    try { localStorage.setItem(KEY, m); } catch (e) { /* storage unavailable */ }
    mark();
    invoke("set_scale_mode", { mode: m }).catch(function () { /* outside the app */ });
  }

  document.addEventListener("DOMContentLoaded", function () {
    var bar = document.getElementById("toolbar");
    var buttons = bar.querySelectorAll("[data-mode]");
    for (var i = 0; i < buttons.length; i++) {
      buttons[i].addEventListener("click", function (e) { setMode(e.currentTarget.getAttribute("data-mode")); e.currentTarget.blur(); });
    }
    document.getElementById("restart").addEventListener("click", function () { location.reload(); });
    setMode(mode);
    // show the toolbar while the pointer is near the top edge
    var timer = null;
    document.addEventListener("mousemove", function (e) {
      if (e.clientY < 60) {
        bar.classList.add("visible");
        clearTimeout(timer);
        timer = setTimeout(function () { bar.classList.remove("visible"); }, 2000);
      }
    }, true);
  });
})();
