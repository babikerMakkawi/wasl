// A small button on videos, when the mouse is on one that Thrust can save. It
// lives in a closed box of its own, so the page cannot restyle or read it.
(() => {
  const SMALL = [200, 110];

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
  document.addEventListener("thrust-list", (e) => globalThis.thrustLists(e.detail).forEach(keep));
  let read = 0;
  /** What was written into the page from the beginning. */
  function readPage() {
    const all = [...document.scripts].filter((s) => !s.src);
    for (const s of all.slice(read)) if (/u003[cC]MPD|<MPD/.test(s.textContent)) globalThis.thrustLists(s.textContent).forEach(keep);
    read = all.length;
  }
  /** Everything we know about this video. */
  function film(v) {
    readPage();
    const seconds = Number.isFinite(v?.duration) ? v.duration : 0;
    const fits = [...told].filter(([, m]) => seconds > 0 && Math.abs(m.seconds - seconds) < 0.8);
    const [manifest, m] = fits.at(-1) ?? [];
    return { seconds, manifest, files: m?.files ?? [], id: m?.id ?? "", src: v?.currentSrc ?? "" };
  }
  /** The one people are watching. */
  function main() {
    const area = (v) => {
      const r = v.getBoundingClientRect();
      const w = Math.min(r.right, innerWidth) - Math.max(r.left, 0);
      const h = Math.min(r.bottom, innerHeight) - Math.max(r.top, 0);
      return w > 0 && h > 0 ? w * h * (v.paused ? 1 : 10) : 0;
    };
    const all = [...document.querySelectorAll("video")].filter((v) => area(v) > 0);
    return all.sort((a, b) => area(b) - area(a))[0] ?? null;
  }
  chrome.runtime.onMessage.addListener((m, from, reply) => {
    const v = m.do === "film" || m.do === "keep" ? main() : null;
    if (!v) return; // other frames may have one
    if (m.do === "film") return void reply(film(v));
    keepIt(v).then(reply);
    return true;
  });
  /** Nothing to fetch: the page starts again, and is kept while it plays. */
  async function keepIt(v) {
    const page = location.href.split("#")[0];
    const a = await ask({ do: "keep", page, seconds: film(v).seconds });
    if (a?.say !== "keep_start") return a;
    sessionStorage.setItem("thrust-keep", JSON.stringify({ page, seconds: film(v).seconds, at: Date.now() }));
    setTimeout(() => location.reload(), 300);
    return a;
  }

  // ---- the button: round, and where people want it. They can drag it, and each site
  // remembers the place.
  const ROUND = 40;
  const EDGE = 12;
  const host = location.hostname;
  const rtl = chrome.i18n.getMessage("@@bidi_dir") === "rtl";
  let box, button, label, video, hide, knows;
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
      button.moving + span { display: none; }`;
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
    root.append(style, button, label);
    document.documentElement.append(box);
  }
  function say(key, told = true) {
    label.textContent = chrome.i18n.getMessage(key);
    label.classList.toggle("told", told);
    button.setAttribute("aria-label", label.textContent);
  }

  async function press(e) {
    e.preventDefault();
    e.stopPropagation();
    if (!e.isTrusted || moved) return; // only a person presses it, and moving is not pressing
    say("sending");
    const a = knows.yes === "played" ? await keepIt(video) : await ask({ do: "grab", ...film(video) });
    say(a?.say ?? "video_failed");
    clearTimeout(hide);
    hide = setTimeout(away, 3500);
  }

  /** The part of the video that can be seen. */
  function room(v) {
    const r = v.getBoundingClientRect();
    const [left, top] = [Math.max(r.left, 0), Math.max(r.top, 0)];
    return { left, top, width: Math.min(r.right, innerWidth) - left, height: Math.min(r.bottom, innerHeight) - top };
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
  const away = () => box && (box.style.display = "none");

  /** The video under the mouse, also when controls lie over it. */
  function under(x, y) {
    for (const v of document.querySelectorAll("video")) {
      const r = v.getBoundingClientRect();
      if (r.width >= SMALL[0] && r.height >= SMALL[1] && x >= r.left && x <= r.right && y >= r.top && y <= r.bottom) return v;
    }
    return null;
  }

  let last = 0;
  addEventListener(
    "mousemove",
    async (e) => {
      const now = Date.now();
      if (!e.isTrusted || now - last < 150 || moving || globalThis.thrustKeeping) return;
      last = now;
      if (box && e.composedPath().includes(box)) return void clearTimeout(hide);
      const v = under(e.clientX, e.clientY);
      if (!v) return;
      if (v !== video || now - (knows?.at ?? 0) > 3000) {
        video = v;
        knows = { at: now, yes: !!film(v).manifest || (await ask({ do: "has", src: v.currentSrc })) };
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
      hide = setTimeout(away, 2500);
    },
    { passive: true, capture: true },
  );
})();
