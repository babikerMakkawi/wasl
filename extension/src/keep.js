// Inside the page, on sites whose videos have no file to fetch. It only says which
// sizes a video has, until somebody has pressed Thrust's button. Then the page is
// opened once more, in a small frame nobody sees (or, if a site does not allow that,
// in its own place), and this runs there.
// Then it copies what the site's own player gives to the browser, piece by piece,
// and moves the player on to what is still missing. Ads play as they are, and what
// is copy-protected is left alone. Its other half is `keep-page.js`.
(() => {
  const here = () => location.href.split("#")[0];
  // ---- "which sizes are there?", asked by player.js. The largest come only in formats
  // that this computer may not play and Thrust cannot join.
  const SIZES = ["hd1080", "hd720", "large", "medium", "small", "tiny"];
  const levels = () => document.getElementById("movie_player")?.getAvailableQualityLevels?.() ?? [];
  document.addEventListener("thrust-sizes-ask", () => {
    const all = levels();
    const fit = SIZES.filter((s) => all.includes(s));
    document.dispatchEvent(new CustomEvent("thrust-sizes", { detail: JSON.stringify(fit) }));
  });

  let order = null;
  try {
    order = JSON.parse(sessionStorage.getItem("thrust-keep"));
  } catch {
    /* no order */
  }
  if (!order || order.page !== here() || Date.now() - order.at > 60_000) return;
  if (!!order.frame !== (window !== window.top)) return;
  if (window[Symbol.for("thrust-keep")]) return;
  Object.defineProperty(window, Symbol.for("thrust-keep"), { value: true });

  const say = (name, detail) => document.dispatchEvent(new CustomEvent(name, { detail }));
  const state = (s) => say("thrust-keep-state", JSON.stringify(s));

  // The site remembers the sound of its player. It must not hear that this one is
  // silent, or the next video would be, too.
  if (order.frame) {
    document.addEventListener("volumechange", (e) => e.stopImmediatePropagation(), true);
    // The same for the size: it is wished for this one film only.
    const put = Storage.prototype.setItem;
    Storage.prototype.setItem = function (k, v) {
      if (!/quality|volume/i.test(k)) put.call(this, k, v);
    };
  }

  // ---- ask for what plays everywhere: H.264 and AAC
  const other = (t) => /webm|vp0?[89]|av01|opus|hev1|hvc1|dvh/i.test(String(t));
  const can = MediaSource.isTypeSupported;
  MediaSource.isTypeSupported = (t) => !other(t) && can.call(MediaSource, t);
  const play = HTMLMediaElement.prototype.canPlayType;
  HTMLMediaElement.prototype.canPlayType = function (t) {
    return other(t) ? "" : play.call(this, t);
  };
  const able = navigator.mediaCapabilities;
  if (able) {
    const ask = able.decodingInfo.bind(able);
    able.decodingInfo = async (c) =>
      other(c?.video?.contentType ?? "") || other(c?.audio?.contentType ?? "")
        ? { supported: false, smooth: false, powerEfficient: false }
        : ask(c);
  }

  // ---- reading along
  const sources = new Map(); // the address or the source itself -> its buffers
  const buffers = new Map(); // buffer -> { group, kind, run, files, had, strange }
  let groups = 0;
  let sent = 0;
  let done = 0;

  const text = (b) => {
    if (b.toBase64) return b.toBase64();
    let s = "";
    for (let i = 0; i < b.length; i += 30_000) s += String.fromCharCode.apply(null, b.subarray(i, i + 30_000));
    return btoa(s);
  };
  const CUT = 480_000;
  function keep(i, data) {
    const b = ArrayBuffer.isView(data) ? new Uint8Array(data.buffer, data.byteOffset, data.byteLength) : new Uint8Array(data);
    const name = `${i.kind}-${i.group}-${i.run}`;
    if (!i.files.includes(name)) i.files.push(name);
    for (let at = 0; at < b.length; at += CUT) {
      const some = b.subarray(at, at + CUT);
      sent += some.length;
      say("thrust-kept", `${name} ${text(some)}`);
    }
  }
  /** Put a range into a list of ranges. */
  function join(had, from, to) {
    had.push([from, to]);
    had.sort((a, b) => a[0] - b[0]);
    for (let i = 1; i < had.length; )
      if (had[i][0] <= had[i - 1][1] + 0.05) had[i - 1][1] = Math.max(had[i - 1][1], had.splice(i, 1)[0][1]);
      else i++;
  }

  const address = URL.createObjectURL;
  URL.createObjectURL = function (o) {
    const u = address.call(URL, o);
    if (o instanceof MediaSource) sources.set(u, o);
    return u;
  };
  const addOne = MediaSource.prototype.addSourceBuffer;
  MediaSource.prototype.addSourceBuffer = function (type) {
    const s = addOne.call(this, type);
    const mine = [...buffers.values()].find((i) => i.source === this);
    const kind = /^audio/.test(type) ? "a" : "v";
    const i = { source: this, group: mine?.group ?? ++groups, kind: kind + buffers.size, run: 0, files: [], had: [], strange: other(type) };
    i.sound = kind === "a";
    buffers.set(s, i);
    s.addEventListener("updateend", () => {
      try {
        for (let n = 0; n < s.buffered.length; n++) join(i.had, s.buffered.start(n), s.buffered.end(n));
      } catch {
        /* it was taken out of its source */
      }
      step();
    });
    return s;
  };
  const append = SourceBuffer.prototype.appendBuffer;
  SourceBuffer.prototype.appendBuffer = function (data) {
    append.call(this, data); // first: it may refuse, and the player comes again
    const i = buffers.get(this);
    if (i && !over) keep(i, data);
  };
  // After these, a new file begins.
  for (const name of ["abort", "changeType"]) {
    const old = SourceBuffer.prototype[name];
    SourceBuffer.prototype[name] = function (...a) {
      const r = old.apply(this, a);
      const i = buffers.get(this);
      if (i) i.run++;
      if (i && name === "changeType") i.strange ||= other(a[0]);
      return r;
    };
  }

  // ---- moving on
  let over = false;
  let checking = false;
  let loud = null; // the video we have made silent
  let best = -1; // how far it has come
  let since = Date.now(); // when it last came further
  let moved = 0;
  let tries = 0;
  let sized = false;

  /** How long the film is, as the page says it. An ad has another length. */
  function length() {
    const t = /^PT(?:(\d+)H)?(?:(\d+)M)?(?:([\d.]+)S)?$/.exec(document.querySelector('meta[itemprop="duration"]')?.content ?? "");
    return t ? (t[1] ?? 0) * 3600 + (t[2] ?? 0) * 60 + Number(t[3] ?? 0) : order.seconds;
  }
  const of = (v) => {
    const source = sources.get(v.currentSrc || v.src) ?? v.srcObject;
    return source ? [...buffers].filter(([, i]) => i.source === source) : [];
  };
  function film() {
    const long = length();
    const fits = (v) => Math.abs(v.duration - long) < 1.6 && of(v).length;
    return [...document.querySelectorAll("video")].find(fits);
  }
  /** Until where everything is here, from the beginning on. */
  function reached(all, seconds) {
    const to = all.map(([, i]) => {
      const first = i.had[0];
      return first && first[0] < 1 ? first[1] : 0;
    });
    const at = Math.min(...to);
    return at >= seconds - 0.4 || (at >= seconds - 1.5 && all.every(([, i]) => i.source.readyState === "ended")) ? seconds : at;
  }
  function end(code) {
    if (over) return;
    over = true;
    document.querySelectorAll("video").forEach((v) => v.pause());
    if (loud) loud.muted = false;
    state({ end: code });
  }

  function step() {
    if (over || checking) return;
    const now = Date.now();
    const v = film();
    if (!v) {
      const some = [...document.querySelectorAll("video")];
      // Browsers load no video for a page that nobody has seen yet.
      if (document.hidden && !some.some((v) => v.readyState)) since = now;
      if (some.some((v) => v.duration === Infinity)) return end("video_live_stream");
      // An ad may take its time; a page without any video does not.
      if (now - since > (some.some((v) => v.readyState > 1) ? 240_000 : 30_000)) return end("keep_failed");
      if (some.some((v) => v.readyState > 1)) state({ waits: true });
      return;
    }
    const all = of(v);
    if (v.error) return end("keep_failed");
    if (all.some(([, i]) => i.strange)) return end("keep_format");
    // Films on big sites come in many sizes; this player takes wishes.
    if (!sized) {
      sized = true;
      const player = document.getElementById("movie_player");
      const there = SIZES.filter((s) => levels().includes(s));
      // The wished one, or the next smaller.
      const want = there.find((s) => SIZES.indexOf(s) >= SIZES.indexOf(order.size)) ?? there[0];
      if (want && player.getPlaybackQuality?.() !== want) {
        player.setPlaybackQualityRange?.(want, want);
        // What came before was another size. All of it again, from the beginning.
        for (const [s, i] of all) {
          if (i.sound) continue;
          i.had = [];
          try {
            s.remove(0, v.duration);
          } catch {
            /* busy: then those seconds stay as they came */
          }
        }
        moved = 0;
        return void (v.currentTime = 0);
      }
    }
    if (!v.muted) {
      loud = v;
      v.muted = true;
    }
    const at = reached(all, v.duration);
    if (at > best + 0.05 || at < best - 5) {
      best = at;
      since = now;
    }
    state({ at, of: v.duration });
    if (at >= v.duration) {
      checking = true;
      v.pause();
      const files = (sound) => all.filter(([, i]) => i.sound === sound).flatMap(([, i]) => i.files);
      return state({ whole: { seconds: v.duration, picture: files(false), sound: files(true) } });
    }
    if (now - since > 60_000) return end("keep_failed");
    // Thrust writes more slowly than it comes: wait.
    if (sent - done > 24_000_000) return void v.pause();
    if (v.paused) v.play().catch(() => {});
    const far = at - v.currentTime > 5 || v.currentTime > at + 0.3;
    if (now - moved > (far ? 800 : 8_000) && (far || now - since > 8_000)) {
      moved = now;
      v.currentTime = Math.max(0, at - 1.5);
    }
  }

  document.addEventListener("thrust-keep-do", (e) => {
    const m = JSON.parse(e.detail);
    if (m.done) done = m.done;
    if (m.end) end(m.end);
    if (m.again !== undefined && !over) {
      // Something there did not arrive whole. Forget it, so that it comes again.
      if (++tries > 12) return end("keep_failed");
      const v = film();
      for (const [s, i] of v ? of(v) : []) {
        const [from, to] = [Math.max(0, m.again - 0.2), m.again + 4];
        i.had = i.had.flatMap(([a, b]) => [[a, Math.min(b, from)], [Math.max(a, to), b]].filter(([a, b]) => b > a));
        try {
          s.remove(Math.max(0, m.again - 0.2), m.again + 4);
        } catch {
          /* busy; the player will see it later */
        }
      }
      checking = false;
      best = -1;
      moved = 0;
      since = Date.now();
    }
    step();
  });
  document.addEventListener("encrypted", () => end("video_protected"), true);
})();
