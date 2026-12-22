// A small button on videos and on the pictures of posts, when the mouse is on one that
// Thrust can save. It
// lives in a closed box of its own, so the page cannot restyle or read it.
(() => {
  const SMALL = [200, 110];
  const rtl = chrome.i18n.getMessage("@@bidi_dir") === "rtl";

  // ---- lists of films that the page has told us, see tap.js
  const told = new Map(); // text -> { seconds, id, files }
  function keep({ list: text, files }) {
    if (typeof text !== "string" || text.length > 500_000 || told.has(text)) return;
    const root = new DOMParser().parseFromString(text, "text/xml").documentElement;
    if (root?.localName !== "MPD") return;
    const t = /^PT(?:(\d+)H)?(?:(\d+)M)?(?:([\d.]+)S)?$/.exec(root.getAttribute("mediaPresentationDuration") ?? "");
    const seconds = t ? (t[1] ?? 0) * 3600 + (t[2] ?? 0) * 60 + Number(t[3] ?? 0) : 0;
    const id = root.querySelector("Representation")?.getAttribute("id") ?? "";
    told.set(text, { seconds, id, files });
    if (told.size > 60) told.delete(told.keys().next().value);
  }
  // ---- posts: videos and pictures that belong together, see posts.js
  const Posts = globalThis.thrustPosts;
  const posts = new Map(); // id -> post
  const unread = []; // texts with posts; nobody may ever want them, so they are read when idle
  function keepPosts(all) {
    for (const p of all) {
      const old = posts.get(p.id);
      posts.delete(p.id); // the newest at the end
      posts.set(p.id, old?.items.length > p.items.length ? old : p);
      if (posts.size > 200) posts.delete(posts.keys().next().value);
    }
  }
  const readPosts = () => unread.splice(0).forEach((t) => keepPosts(Posts.inText(t)));
  function hear(text) {
    if (/u003[cC]MPD|<MPD/.test(text)) globalThis.thrustLists(text).forEach(keep);
    if (!/"(carousel_media|video_versions|image_versions2|imagePost|bitrateInfo)"/.test(text)) return;
    if (!unread.length) requestIdleCallback(readPosts, { timeout: 5000 });
    unread.push(text);
  }
  document.addEventListener("thrust-list", (e) => typeof e.detail === "string" && hear(e.detail));
  const read = new WeakSet();
  /** What was written into the page from the beginning. */
  function readPage() {
    for (const s of document.scripts) {
      if (s.src || read.has(s) || (document.readyState === "loading" && !s.nextSibling)) continue;
      read.add(s);
      hear(s.textContent);
    }
    readPosts();
  }
  /** What the page itself says about this element, see tap.js. */
  function whose(el) {
    let said = null;
    const listen = (e) => (said = e.detail);
    document.addEventListener("thrust-whose", listen, { once: true });
    el.dispatchEvent(new CustomEvent("thrust-who", { bubbles: true })); // it answers at once
    document.removeEventListener("thrust-whose", listen);
    try {
      const { ids, manifest, post } = JSON.parse(said) ?? {};
      const near = post ? Posts.inText(post) : [];
      keepPosts(near);
      return { ids: [...near.map((p) => p.id), ...(ids ?? [])], manifest: Posts.plain(manifest) };
    } catch {
      return { ids: [] };
    }
  }
  /** One video or picture of a post, as Thrust wants to hear it. */
  function part(post, n, seconds = 0) {
    const it = post.items[n];
    const one = { sure: true, seconds: seconds || it.seconds || 0, name: Posts.name(post, n), id: it.ids[0] ?? `${post.id}-${n + 1}`, files: [] };
    if (it.manifest) return { ...one, manifest: it.manifest, files: it.files.map((f) => f.src) };
    return { ...one, src: Posts.usual(it)?.src ?? it.src };
  }
  /** Everything we know about this video or picture. `sure`: it is this one, and no other. */
  function film(v) {
    readPage();
    const video = v?.localName === "video";
    const seconds = Number.isFinite(v?.duration) ? v.duration : 0;
    const src = v?.currentSrc ?? "";
    const sign = v ? whose(v) : { ids: [] };
    const hit = v && Posts.pick(posts.values(), { ...sign, kind: video ? "video" : "image", urls: [src, v.src], seconds });
    if (hit) {
      const { post, n } = hit;
      const files = post.items[n].manifest ? [] : (post.items[n].files ?? []);
      const all = post.items.length > 1 ? post.items.map((_, i) => part(post, i)) : [];
      return { ...part(post, n, seconds), sizes: files.length > 1 ? files : [], all, n };
    }
    if (!video) return { seconds, src, files: [], id: "" };
    // The list its player was given.
    if (sign.manifest && !told.has(sign.manifest)) keep({ list: sign.manifest, files: [] });
    const own = told.get(sign.manifest);
    if (own) {
      const same = own.files.length ? own : ([...told.values()].find((m) => m.id && m.id === own.id && m.files.length) ?? own);
      return { sure: true, seconds, manifest: sign.manifest, files: same.files, id: own.id, src };
    }
    // Only the length is left. If it fits to several, nobody knows.
    const fits = [...told].filter(([, m]) => seconds > 0 && Math.abs(m.seconds - seconds) < 0.8);
    const [manifest, m] = new Set(fits.map(([, m]) => m.id)).size === 1 ? fits.at(-1) : [];
    return { seconds, manifest, files: m?.files ?? [], id: m?.id ?? "", src };
  }
  /** The part of it that can be seen: pages cut off what lies beside, as in rows to swipe. */
  function room(v) {
    const r = v.getBoundingClientRect();
    let [left, top, right, bottom] = [Math.max(r.left, 0), Math.max(r.top, 0), Math.min(r.right, innerWidth), Math.min(r.bottom, innerHeight)];
    let how = getComputedStyle(v).position;
    for (let p = v.parentElement; p && p !== document.body && how !== "fixed"; p = p.parentElement) {
      const s = getComputedStyle(p);
      if (how === "absolute" && s.position === "static" && s.transform === "none") continue; // it is not held by this one
      how = s.position;
      if (s.overflowX === "visible" && s.overflowY === "visible") continue;
      const q = p.getBoundingClientRect();
      [left, top, right, bottom] = [Math.max(left, q.left), Math.max(top, q.top), Math.min(right, q.right), Math.min(bottom, q.bottom)];
    }
    return { left, top, width: Math.max(right - left, 0), height: Math.max(bottom - top, 0) };
  }
  /** The one people are watching. */
  function main() {
    const area = (v) => {
      const r = room(v);
      return r.width * r.height * (v.localName === "video" && !v.paused ? 10 : 1);
    };
    const large = (all) => {
      const sized = [...all].map((v) => [v, area(v)]).filter(([, a]) => a > 0);
      return sized.sort((a, b) => b[1] - a[1]);
    };
    const [v] = large(document.querySelectorAll("video"));
    readPage();
    if (!posts.size) return v?.[0] ?? null;
    const pictures = large([...document.images].filter((i) => i.width >= SMALL[0] && i.height >= SMALL[1])).slice(0, 4);
    const [i] = pictures.filter(([i, a]) => a > (v?.[1] ?? 0) && film(i).sure);
    return (i ?? v)?.[0] ?? null;
  }
  chrome.runtime.onMessage.addListener((m, from, reply) => {
    if (globalThis.thrustKeeping) return; // the frame where a film is kept
    const v = m.do === "film" || m.do === "keep" ? main() : null;
    if (!v) return; // other frames may have one
    if (m.do === "film") {
      const what = film(v);
      return void reply({ ...what, sizes: what.sizes ?? choices(v) });
    }
    if (v.localName !== "video") return;
    keepIt(v, m.size).then(reply);
    return true;
  });
  // ---- nothing to fetch: the film is kept while it plays, see keep.js
  const LINES = { hd1080: 1080, hd720: 720, large: 480, medium: 360, small: 240, tiny: 144 };
  /** The sizes this video has, the largest first. Only the page itself knows them. */
  function sizes() {
    let all = [];
    const hear = (e) => (all = JSON.parse(e.detail));
    document.addEventListener("thrust-sizes", hear, { once: true });
    document.dispatchEvent(new CustomEvent("thrust-sizes-ask")); // it answers at once
    document.removeEventListener("thrust-sizes", hear);
    return Array.isArray(all) ? all.filter((s) => s in LINES).map((s) => ({ height: LINES[s], common: true, size: s })) : [];
  }
  /** Files of other sizes that stand beside this one: <source src=".." size="720">. */
  function beside(v) {
    const all = new Map();
    for (const s of v.querySelectorAll("source")) {
      const says = ["size", "res", "label", "title", "data-res", "data-quality"].map((a) => s.getAttribute(a) ?? "");
      const height = Number(/(?:^|\D)(\d{3,4})(?:p|$|\D)/i.exec(says.find((t) => /\d{3}/.test(t)) ?? "")?.[1]);
      const common = !/webm|ogg|vp0?[89]|av01|hev1|hvc1/i.test(`${s.type} ${s.src.split("?")[0]}`);
      if (!height || !/^https?:/.test(s.src) || (all.get(height)?.common ?? false)) continue;
      all.set(height, { height, common, src: s.src });
    }
    return [...all.values()].sort((a, b) => b.height - a.height);
  }
  /** What can be said without asking Thrust. */
  const choices = (v) => [sizes, () => beside(v)].map((f) => f()).find((all) => all.length > 1) ?? [];

  let frame = null; // where it is kept, out of sight
  /** `front`: in this page itself, which loads again for it. */
  async function keepIt(v, size, front) {
    if (frame) return { say: "keep_busy" };
    const u = new URL(location.href.split("#")[0]);
    if (!front) u.searchParams.delete("t");
    const page = front ? location.href.split("#")[0] : u.href;
    const seconds = film(v).seconds;
    const a = await ask({ do: "keep", page, seconds, title: document.title });
    if (a?.say !== "keep_start") return a;
    sessionStorage.setItem("thrust-keep", JSON.stringify({ page, seconds, size, frame: !front, at: Date.now() }));
    if (front) {
      setTimeout(() => location.reload(), 300);
      return a;
    }
    frame = document.createElement("iframe");
    frame.allow = "autoplay";
    frame.tabIndex = -1;
    frame.setAttribute("aria-hidden", "true");
    // Small on purpose: a large second player made the browser's page process crash.
    frame.style.cssText =
      "all:initial;position:fixed;left:0;bottom:0;width:480px;height:270px;opacity:0.01;pointer-events:none;border:0;z-index:-1";
    frame.src = page;
    document.documentElement.append(frame);
    heard = Date.now();
    news({ key: "keep_start" });
    // Some sites do not let themselves be opened inside of a page.
    const mine = frame;
    const refused = () => {
      if (frame !== mine) return;
      close();
      sessionStorage.removeItem("thrust-keep");
      news({ key: "keep_front", end: true, again: () => keepIt(v, size, true) });
    };
    frame.addEventListener("load", () => frame === mine && !mine.contentDocument && refused());
    const watch = setInterval(() => {
      if (frame !== mine) return clearInterval(watch);
      if (heard && Date.now() - heard > 25_000) refused();
    }, 1000);
    return a;
  }
  let heard = 0; // 0: it has begun to collect, so silence is no bad sign any more
  function close() {
    const old = frame;
    frame = null;
    setTimeout(() => old?.remove(), 500); // it gives the sound back first
  }

  // A small sign in the corner: how far it is.
  let sign, ring, words2, stop2;
  function news({ key, n, end, again }) {
    if (!sign) {
      sign = document.createElement("div");
      sign.style.cssText = `all:initial;position:fixed;z-index:2147483647;bottom:16px;${rtl ? "right" : "left"}:16px`;
      const root = sign.attachShadow({ mode: "closed" });
      const style = document.createElement("style");
      style.textContent = `
        div { display: flex; align-items: center; gap: 10px; padding: 7px 12px 7px 8px; border-radius: 99px; background: #060908ee;
          color: #d7ffe6; border: 1px solid #39ff8844; box-shadow: 0 2px 12px #0006; font: 600 12.5px/1.2 "Segoe UI", system-ui, sans-serif; }
        i { width: 26px; height: 26px; border-radius: 50%; background: conic-gradient(#39ff88 calc(var(--n, 0) * 1%), #39ff8830 0);
          -webkit-mask: radial-gradient(circle 8.5px at center, #0000 98%, #000); flex: none; }
        button { all: unset; cursor: pointer; color: #39ff88; padding: 3px 7px; border-radius: 7px; }
        button:hover, button:focus-visible { background: #39ff88; color: #03140a; }`;
      const line = document.createElement("div");
      line.dir = rtl ? "rtl" : "ltr";
      [ring, words2, stop2] = ["i", "span", "button"].map((x) => document.createElement(x));
      stop2.addEventListener("click", (e) => e.isTrusted && stop2.act?.());
      line.append(ring, words2, stop2);
      root.append(style, line);
    }
    if (!sign.isConnected) document.documentElement.append(sign);
    const text = (k, ...a) => chrome.i18n.getMessage(k, a.map(String));
    words2.textContent = text(key, n ?? "") || text("keep_failed");
    if (n !== undefined) ring.style.setProperty("--n", n);
    if (key === "video_accepted") ring.style.setProperty("--n", 100);
    stop2.textContent = text(again ? "keep_again" : end ? "keep_close" : "keep_stop");
    stop2.act = () => {
      if (!end) return frame?.contentDocument?.dispatchEvent(new CustomEvent("thrust-keep-stop"));
      sign.remove();
      again?.();
    };
    if (end && !again) setTimeout(() => !frame && sign.remove(), 7000);
  }
  document.addEventListener("thrust-keep-news", (e) => {
    if (!frame) return;
    const m = JSON.parse(e.detail);
    if (m.n !== undefined || m.key === "keep_waits") heard = 0;
    if (m.end) close();
    news({ key: String(m.key), n: Number.isFinite(m.n) ? m.n : undefined, end: !!m.end });
  });

  // ---- the button: round, and where people want it. They can drag it, and each site
  // remembers the place.
  const ROUND = 40;
  const EDGE = 12;
  const host = location.hostname;
  let box, button, label, menu, video, hide, knows;
  let place = null; // 0..1 from the left and from the top of the video
  chrome.storage.local.get({ place: {} }).then((s) => (place = s.place[host] ?? null), () => {});

  function build() {
    box = document.createElement("div");
    box.style.cssText = `all:initial;position:fixed;z-index:2147483647;display:none;width:${ROUND}px;height:${ROUND}px`;
    const root = box.attachShadow({ mode: "closed" });
    const style = document.createElement("style");
    style.textContent = `
      button { all: unset; box-sizing: border-box; display: grid; place-items: center; width: ${ROUND}px; height: ${ROUND}px;
        border-radius: 50%; cursor: pointer; background: #060908d9; color: #39ff88; border: 1.5px solid #39ff8877;
        box-shadow: 0 2px 10px #0007; touch-action: none; user-select: none; transition: transform .12s; }
      button:hover, button:focus-visible { background: #39ff88; color: #03140a; }
      button.moving { cursor: grabbing; transform: scale(1.12); }
      svg { width: 19px; height: 19px; fill: none; stroke: currentColor; stroke-width: 2.4;
        stroke-linecap: round; stroke-linejoin: round; pointer-events: none; }
      span { position: absolute; top: 50%; left: calc(100% + 8px); transform: translateY(-50%); display: none; pointer-events: none;
        padding: 7px 11px; border-radius: 9px; background: #060908ee; color: #d7ffe6; white-space: nowrap;
        font: 600 12.5px/1 "Segoe UI", system-ui, sans-serif; }
      span.before { left: auto; right: calc(100% + 8px); }
      button:hover + span, button:focus-visible + span, span.told { display: block; }
      button.moving + span { display: none; }
      ul { position: absolute; top: calc(100% + 8px); left: 0; margin: 0; padding: 5px; list-style: none; display: none;
        border-radius: 12px; background: #060908f5; border: 1px solid #39ff8855; box-shadow: 0 4px 16px #0008; }
      ul.open { display: block; }
      ul.open ~ span, :has(ul.open) span { display: none; }
      ul.before { left: auto; right: 0; }
      ul.up { top: auto; bottom: calc(100% + 8px); }
      li { color: #8fb7a0; font: 600 11.5px/1 "Segoe UI", system-ui, sans-serif; padding: 7px 10px 6px; white-space: nowrap; }
      li button { display: block; width: 100%; height: auto; padding: 8px 12px; border: 0; border-radius: 8px; background: none;
        box-shadow: none; color: #d7ffe6; font: 600 13.5px/1 "Segoe UI", system-ui, sans-serif; text-align: start; }
      li:has(button) { padding: 0; }
      li small { font: 500 11px/1 "Segoe UI", system-ui, sans-serif; opacity: .65; margin-inline-start: 8px; }
      li button.last { color: #39ff88; }
      li button.last:hover { color: #03140a; }`;
    button = document.createElement("button");
    const icon = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    icon.setAttribute("viewBox", "0 0 24 24");
    const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
    path.setAttribute("d", "M12 4v11m-5-5 5 5 5-5M5 20h14");
    icon.append(path);
    button.append(icon);
    label = document.createElement("span");
    label.dir = rtl ? "rtl" : "ltr";
    button.addEventListener("click", press, true);
    button.addEventListener("pointerdown", grip, true);
    menu = document.createElement("ul");
    menu.dir = label.dir;
    root.append(style, button, label, menu);
    document.documentElement.append(box);
  }
  function say(key, told = true, n = "") {
    label.textContent = chrome.i18n.getMessage(key, [String(n)]);
    label.classList.toggle("told", told);
    button.setAttribute("aria-label", label.textContent);
  }

  async function press(e) {
    e.preventDefault();
    e.stopPropagation();
    if (!e.isTrusted || moved) return; // only a person presses it, and moving is not pressing
    if (menu.classList.contains("open")) return shut();
    const v = video;
    const { all: post = [], n, sizes: own, ...what } = film(v);
    if (post.length < 2 || knows.yes === "played") return start(v, what, own);
    options(chrome.i18n.getMessage("post_many"), [
      { text: chrome.i18n.getMessage("post_one", [String(n + 1), String(post.length)]), act: () => start(v, what, own) },
      { text: chrome.i18n.getMessage("post_all", [String(post.length)]), act: () => go(v, { all: post }, {}) },
    ]);
  }
  async function start(v, what, own) {
    let all = own ?? choices(v);
    if (!all.length && knows.yes !== "played" && !(what.sure && !what.manifest)) {
      // Lists of streams and of pages: Thrust reads them, before anything starts.
      say("keep_look", true);
      all = (await ask({ do: "sizes", ...what })) ?? [];
    }
    if (all.length > 1 && !frame) return choose(all, (one) => go(v, what, one));
    go(v, what, {});
  }
  function shut() {
    menu.classList.remove("open");
    clearTimeout(hide);
    hide = setTimeout(away, 2500);
  }
  /** Which size? The one from last time is marked. */
  async function choose(all, then) {
    const last = (await chrome.storage.local.get({ size: 0 }).catch(() => ({}))).size;
    const row = (s) => ({
      text: `${s.height}p`,
      last: s.height === last,
      more: s.common ? "" : chrome.i18n.getMessage("size_rare"),
      act: () => {
        chrome.storage.local.set({ size: s.height }).catch(() => {});
        then(s);
      },
    });
    options(chrome.i18n.getMessage("keep_size"), all.map(row));
  }
  /** A question with a few answers: { text, more, last, act }. */
  function options(question, all) {
    clearTimeout(hide);
    say("saveVideo", false);
    box.style.display = "block";
    const head = document.createElement("li");
    head.textContent = question;
    const rows = all.map((s) => {
      const b = document.createElement("button");
      b.textContent = s.text;
      if (s.last) b.className = "last";
      if (s.more) {
        const small = document.createElement("small");
        small.textContent = s.more;
        b.append(small);
      }
      b.addEventListener("click", (e) => {
        e.preventDefault();
        e.stopPropagation();
        if (!e.isTrusted) return;
        menu.classList.remove("open");
        s.act();
      });
      const li = document.createElement("li");
      li.append(b);
      return li;
    });
    menu.replaceChildren(head, ...rows);
    const at = box.getBoundingClientRect();
    menu.classList.toggle("before", label.classList.contains("before"));
    menu.classList.toggle("up", at.bottom + 40 + all.length * 31 > innerHeight);
    menu.classList.add("open");
    hide = setTimeout(away, 8000);
  }
  async function go(v, what, { size, height, src }) {
    say("sending");
    const order = what.all ? { do: "all", ...what } : { do: "grab", ...what, ...(src ? { src, manifest: undefined } : { quality: height }) };
    const a = knows.yes === "played" ? await keepIt(v, size) : await ask(order);
    say(a?.say ?? "video_failed", true, a?.n);
    clearTimeout(hide);
    hide = setTimeout(away, 3500);
  }

  function put(x, y) {
    const r = room(video);
    const hold = (n, most) => Math.min(Math.max(n, 0), Math.max(most, 0));
    const left = r.left + hold(x, r.width - ROUND);
    box.style.left = `${left}px`;
    box.style.top = `${r.top + hold(y, r.height - ROUND)}px`;
    label.classList.toggle("before", left + ROUND / 2 > r.left + r.width / 2);
  }
  /** Is a button or a slider of the page here? Layers over the whole video do not count. */
  function taken(x, y, r) {
    const spots = [[0.5, 0.5], [0.1, 0.1], [0.9, 0.1], [0.1, 0.9], [0.9, 0.9]];
    return spots.some(([a, b]) => {
      const el = document.elementFromPoint(r.left + x + a * ROUND, r.top + y + b * ROUND);
      const c = el?.closest('button,input,select,a[href],[role="button"],[role="slider"],[role="menuitem"],[aria-label]');
      if (!c || c.querySelector("video")) return false;
      const q = c.getBoundingClientRect();
      return q.width * q.height < r.width * r.height * 0.4;
    });
  }
  /** Where people have put it, or else the first free place at the edges. */
  function settle() {
    const r = room(video);
    const [w, h] = [r.width - ROUND, r.height - ROUND];
    if (place) return put(place.x * w, place.y * h);
    const [near, far] = rtl ? [w - EDGE, EDGE] : [EDGE, w - EDGE];
    const spots = [[near, EDGE], [far, EDGE], [near, h * 0.28], [far, h * 0.28], [near, h / 2], [far, h / 2]];
    put(...(spots.find(([x, y]) => !taken(x, y, r)) ?? spots[4]));
  }

  let moved = false;
  let moving = false;
  function grip(e) {
    if (!e.isTrusted || e.button !== 0) return;
    e.stopPropagation();
    moved = false;
    const at = box.getBoundingClientRect();
    const [dx, dy] = [e.clientX - at.left, e.clientY - at.top];
    button.setPointerCapture(e.pointerId);
    const move = (m) => {
      if (!moving && Math.hypot(m.clientX - e.clientX, m.clientY - e.clientY) < 5) return;
      moving = moved = true;
      clearTimeout(hide);
      button.classList.add("moving");
      const r = room(video);
      put(m.clientX - dx - r.left, m.clientY - dy - r.top);
    };
    const drop = async () => {
      button.removeEventListener("pointermove", move);
      for (const end of ["pointerup", "pointercancel"]) button.removeEventListener(end, drop);
      if (!moving) return;
      moving = false;
      button.classList.remove("moving");
      const [r, b] = [room(video), box.getBoundingClientRect()];
      const part = (n, all) => (all > 0 ? Math.min(Math.max(n / all, 0), 1) : 0);
      place = { x: part(b.left - r.left, r.width - ROUND), y: part(b.top - r.top, r.height - ROUND) };
      const all = (await chrome.storage.local.get({ place: {} }).catch(() => ({ place: {} }))).place;
      delete all[host]; // the newest at the end
      all[host] = place;
      chrome.storage.local.set({ place: Object.fromEntries(Object.entries(all).slice(-300)) }).catch(() => {});
      hide = setTimeout(away, 2500);
    };
    button.addEventListener("pointermove", move);
    for (const end of ["pointerup", "pointercancel"]) button.addEventListener(end, drop);
  }
  // After an update of the extension this old script cannot reach it any more.
  const ask = (m) => chrome.runtime.sendMessage(m).catch(() => null);
  const away = () => {
    if (!box) return;
    menu.classList.remove("open");
    box.style.display = "none";
  };

  /** The video under the mouse, also when controls lie over it, or else a large picture. */
  function under(x, y) {
    const here = (v) => {
      const all = v.getBoundingClientRect();
      if (all.width < SMALL[0] || all.height < SMALL[1] || x < all.left || x > all.right || y < all.top || y > all.bottom) return false;
      const r = room(v);
      return x >= r.left && x <= r.left + r.width && y >= r.top && y <= r.top + r.height;
    };
    // Of several in one place, the one that plays.
    const videos = [...document.querySelectorAll("video")].filter(here);
    return videos.find((v) => !v.paused) ?? videos[0] ?? document.elementsFromPoint(x, y).find((e) => e.localName === "img" && here(e)) ?? null;
  }

  let last = 0;
  addEventListener(
    "mousemove",
    async (e) => {
      const now = Date.now();
      if (!e.isTrusted || now - last < 150 || moving || globalThis.thrustKeeping) return;
      if (!chrome.runtime?.id) return away(); // the extension was renewed since this page opened
      last = now;
      if (box && e.composedPath().includes(box)) return void clearTimeout(hide);
      const v = under(e.clientX, e.clientY);
      if (!v) return;
      if (v !== video || now - (knows?.at ?? 0) > 3000) {
        video = v;
        const what = film(v);
        // Other pictures are none of our business: the browser saves them itself.
        const yes = !!what.sure || !!what.manifest || (v.localName === "video" && (await ask({ do: "has", src: v.currentSrc })));
        knows = { at: now, yes };
      }
      if (!knows.yes) return;
      if (!box) build();
      if (box.style.display === "none" || box.video !== v) {
        say("saveVideo", false);
        settle(); // while it cannot be seen, so that it is not in its own way
        box.video = v;
      }
      box.style.display = "block";
      clearTimeout(hide);
      hide = setTimeout(away, menu.classList.contains("open") ? 8000 : 2500);
    },
    { passive: true, capture: true },
  );
})();
