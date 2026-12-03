// Starts the movie named in the window's hash; only revival:// URLs, which
// the app serves for its own exports, are accepted.
(function () {
  "use strict";
  var ORIGIN = "revival://localhost/";
  function show(text) {
    var m = document.getElementById("message");
    m.textContent = text;
    m.hidden = false;
  }
  var match = /(?:^#|&)movie=([^&]*)/.exec(location.hash);
  var url = "";
  try { url = match ? decodeURIComponent(match[1]) : ""; } catch (e) { url = ""; }
  if (url.indexOf(ORIGIN) !== 0) {
    show("No movie to play.");
    return;
  }
  // the movie's own stage size (read by the app from the movie file); the
  // player needs a real size to start, so fall back to 800x600 if unknown
  var w = 800, h = 600;
  var size = /(?:^#|&)stage=(\d{1,4})x(\d{1,4})(?:&|$)/.exec(location.hash);
  if (size && parseInt(size[1], 10) > 0 && parseInt(size[2], 10) > 0) {
    w = parseInt(size[1], 10);
    h = parseInt(size[2], 10);
  }
  var embed = document.createElement("embed");
  embed.setAttribute("src", url);
  embed.setAttribute("type", "application/x-director");
  embed.setAttribute("width", String(w));
  embed.setAttribute("height", String(h));
  document.getElementById("stage").appendChild(embed);
  // Embedded PFR fonts: dirplayer's default glyph path garbles some of them
  // (Vigilance's "UniversalEight *" at 36 px drew DRUNKNNESS as LEFFPFILLP);
  // its outline mode draws them correctly. Set it as soon as the VM exists.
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
})();
