// QuickTime video and linked sounds for the player: dirplayer keeps each
// video sprite's playhead (movieRate/movieTime); this script decodes the
// exported .mp4 with a hidden <video> element and hands the frames back to
// the VM.
//  - links.json next to the movie maps recorded file paths to exported files;
//    it is given to the VM with set_link_map().
//  - every link of kind "sound" (an exported WAV) is fetched, a few at a
//    time, and its bytes are given to the VM with set_linked_sound().
//  - every animation frame: get_video_sprites() lists the sprites showing a
//    video, each video element is kept near the sprite's time, and its
//    current frame is pushed with update_video_frame().
// Inserts nothing as HTML; fetches only files inside the movie's folder.
(function () {
  "use strict";
  var match = /(?:^#|&)movie=([^&]*)/.exec(location.hash);
  var movieUrl = "";
  try { movieUrl = match ? decodeURIComponent(match[1]) : ""; } catch (e) { movieUrl = ""; }
  // a static site gives the movie relative to the page; make it absolute
  try { movieUrl = movieUrl ? new URL(movieUrl, location.href).href : ""; } catch (e) { movieUrl = ""; }
  var slash = movieUrl.lastIndexOf("/");
  if (slash < 0) { return; }
  var folder = movieUrl.slice(0, slash + 1);

  var TOLERANCE = 0.15; // seconds of drift allowed while playing
  var linkText = null;  // links.json text, until the VM has it
  var blobs = {};       // exported url -> Promise of a blob: URL
  var players = {};     // sprite number -> { video, url, lastTime, dirty }
  var holder = null;
  var canvas = null, ctx = null;

  function vmReady() {
    var vm = window.__vm;
    return vm && typeof vm.get_video_sprites === "function" ? vm : null;
  }

  // a link-map url is relative to the movie's folder; encode each segment
  // and refuse anything that resolves outside the folder
  function resolve(rel) {
    if (typeof rel !== "string" || !rel) { return null; }
    var parts = rel.split("/");
    for (var i = 0; i < parts.length; i++) {
      if (parts[i] === ".." || parts[i] === ".") { return null; }
      parts[i] = encodeURIComponent(parts[i]);
    }
    var abs;
    try { abs = new URL(parts.join("/"), folder).href; } catch (e) { return null; }
    return abs.indexOf(folder) === 0 ? abs : null;
  }

  fetch(folder + "links.json").then(function (r) {
    if (!r.ok) { throw new Error("HTTP " + r.status); }
    return r.text();
  }).then(function (text) {
    linkText = text;
    giveLinks();
    queueSounds(text);
  }).catch(function (e) {
    console.warn("player-media: no links.json next to the movie (" + e.message + "); videos will not play");
  });

  // set_link_map is safe at any time; retry until the VM exists
  var linkTries = 0;
  function giveLinks() {
    if (linkText === null) { return; }
    var vm = window.__vm;
    if (vm && typeof vm.set_link_map === "function") {
      var n = vm.set_link_map(linkText);
      if (n < 0) { console.warn("player-media: links.json was rejected by the player"); }
      linkText = null;
      return;
    }
    if (++linkTries < 2000) { setTimeout(giveLinks, 10); }
  }

  // linked sounds: fetch each exported file once, SOUND_FETCHES at a time,
  // and hand the bytes to the VM under the link's key once the VM exists
  var SOUND_FETCHES = 4;
  var soundQueue = [];   // [key, absolute url] still to fetch
  var soundReady = [];   // [key, Uint8Array] fetched, not yet given
  var soundActive = 0;
  var soundTries = 0;

  function queueSounds(text) {
    var doc;
    try { doc = JSON.parse(text); } catch (e) { return; } // reported by set_link_map
    var links = doc && typeof doc.links === "object" && doc.links ? doc.links : doc;
    if (!links || typeof links !== "object") { return; }
    for (var key in links) {
      if (!Object.prototype.hasOwnProperty.call(links, key)) { continue; }
      var entry = links[key];
      if (!entry || entry.kind !== "sound") { continue; }
      var url = resolve(entry.url);
      if (url) { soundQueue.push([key, url]); }
    }
    for (var i = 0; i < SOUND_FETCHES; i++) { nextSound(); }
  }

  function nextSound() {
    if (soundActive >= SOUND_FETCHES || soundQueue.length === 0) { return; }
    var item = soundQueue.shift();
    soundActive++;
    fetch(item[1]).then(function (r) {
      if (!r.ok) { throw new Error("HTTP " + r.status); }
      return r.arrayBuffer();
    }).then(function (buffer) {
      soundReady.push([item[0], new Uint8Array(buffer)]);
      giveSounds();
    }).catch(function (e) {
      console.warn("player-media: could not load " + item[1] + " (" + e.message + ")");
    }).then(function () {
      soundActive--;
      nextSound();
    });
  }

  // set_linked_sound is safe at any time once the VM exists; retry until then
  var soundTimer = null;
  function giveSounds() {
    var vm = window.__vm;
    if (!vm || typeof vm.set_linked_sound !== "function") {
      if (soundTimer === null && ++soundTries < 2000) {
        soundTimer = setTimeout(function () { soundTimer = null; giveSounds(); }, 10);
      }
      return;
    }
    while (soundReady.length) {
      var item = soundReady.shift();
      if (!vm.set_linked_sound(item[0], item[1])) {
        console.warn("player-media: the player refused the sound " + item[0]);
      }
    }
  }

  // one fetch per file: custom schemes and simple servers do not answer
  // byte-range requests, which <video> needs to seek a plain URL
  function blobFor(url) {
    if (!blobs[url]) {
      blobs[url] = fetch(url).then(function (r) {
        if (!r.ok) { throw new Error("HTTP " + r.status); }
        return r.blob();
      }).then(function (b) {
        // the exports are H.264 .mp4; a server may label them otherwise
        // (or not at all), and WebKit will not play an untyped blob
        if (!/^video\//.test(b.type)) { b = new Blob([b], { type: "video/mp4" }); }
        return URL.createObjectURL(b);
      });
      blobs[url].catch(function (e) {
        console.warn("player-media: could not load " + url + " (" + e.message + ")");
      });
    }
    return blobs[url];
  }

  function makePlayer(sprite, url) {
    if (!holder) {
      holder = document.createElement("div");
      holder.setAttribute("aria-hidden", "true");
      holder.style.position = "fixed";
      holder.style.left = "0";
      holder.style.top = "0";
      holder.style.width = "1px";
      holder.style.height = "1px";
      holder.style.overflow = "hidden";
      holder.style.opacity = "0";
      holder.style.pointerEvents = "none";
      document.body.appendChild(holder);
    }
    var video = document.createElement("video");
    video.muted = true;
    video.setAttribute("muted", "");
    video.setAttribute("playsinline", "");
    video.preload = "auto";
    holder.appendChild(video);
    var p = { video: video, url: url, lastTime: -1, dirty: true };
    video.addEventListener("seeked", function () { p.dirty = true; });
    video.addEventListener("loadeddata", function () { p.dirty = true; });
    blobFor(url).then(function (blobUrl) {
      if (players[sprite] === p) { video.src = blobUrl; }
    }, function () { /* reported in blobFor */ });
    return p;
  }

  function dropPlayer(sprite) {
    var p = players[sprite];
    delete players[sprite];
    if (!p) { return; }
    p.video.pause();
    p.video.removeAttribute("src");
    p.video.load();
    if (p.video.parentNode) { p.video.parentNode.removeChild(p.video); }
  }

  function sync(p, s) {
    var v = p.video;
    if (v.readyState < 1) { return; } // no metadata yet
    var target = Math.max(0, s.time_ticks / 60);
    if (isFinite(v.duration) && target > v.duration) { target = v.duration; }
    var drift = Math.abs(v.currentTime - target);
    if (s.rate > 0) {
      if (v.playbackRate !== s.rate) { v.playbackRate = s.rate; }
      if (!v.seeking && drift > TOLERANCE) { v.currentTime = target; }
      if (v.paused && !v.ended && target < (v.duration || Infinity)) {
        var played = v.play();
        if (played && played.catch) { played.catch(function () { /* retried next frame */ }); }
      }
    } else {
      // paused, or reverse (no reverse decoding: seek each frame for now)
      if (!v.paused) { v.pause(); }
      var limit = s.rate < 0 ? 1 / 60 : 0.02;
      if (!v.seeking && drift > limit) { v.currentTime = target; }
    }
  }

  function push(vm, sprite, p) {
    var v = p.video;
    if (v.readyState < 2 || v.seeking) { return; }
    if (!p.dirty && v.currentTime === p.lastTime) { return; }
    var w = v.videoWidth, h = v.videoHeight;
    if (!w || !h) { return; }
    if (!canvas) {
      canvas = document.createElement("canvas");
      ctx = canvas.getContext("2d", { willReadFrequently: true });
    }
    if (canvas.width !== w) { canvas.width = w; }
    if (canvas.height !== h) { canvas.height = h; }
    ctx.drawImage(v, 0, 0, w, h);
    var data = ctx.getImageData(0, 0, w, h).data;
    vm.update_video_frame(sprite, w, h, new Uint8Array(data.buffer, data.byteOffset, data.byteLength));
    p.lastTime = v.currentTime;
    p.dirty = false;
  }

  var warned = false;
  function tick() {
    requestAnimationFrame(tick);
    var vm = vmReady();
    if (!vm) { return; }
    var list;
    try {
      list = JSON.parse(vm.get_video_sprites());
    } catch (e) {
      if (!warned) { console.warn("player-media: " + e.message); warned = true; }
      return;
    }
    var seen = {};
    for (var i = 0; i < list.length; i++) {
      var s = list[i];
      var url = resolve(s.url);
      if (!url) { continue; }
      seen[s.sprite] = true;
      var p = players[s.sprite];
      if (p && p.url !== url) { dropPlayer(s.sprite); p = null; }
      if (!p) { p = players[s.sprite] = makePlayer(s.sprite, url); }
      sync(p, s);
      push(vm, s.sprite, p);
    }
    for (var key in players) {
      if (Object.prototype.hasOwnProperty.call(players, key) && !seen[key]) { dropPlayer(key); }
    }
  }
  requestAnimationFrame(tick);

  window.addEventListener("pagehide", function () {
    for (var url in blobs) {
      if (Object.prototype.hasOwnProperty.call(blobs, url)) {
        blobs[url].then(function (b) { URL.revokeObjectURL(b); }, function () { /* never loaded */ });
      }
    }
  });
})();
