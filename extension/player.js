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

  // ---- the button
  let box, button, video, hide, knows;

  function build() {
    box = document.createElement("div");
    box.style.cssText = "all:initial;position:fixed;z-index:2147483647;display:none";
    const root = box.attachShadow({ mode: "closed" });
    const style = document.createElement("style");
    style.textContent = `
      button { all: unset; display: flex; align-items: center; gap: 7px; height: 32px; padding: 0 13px;
        box-sizing: border-box; border-radius: 10px; cursor: pointer; background: #060908e0; color: #39ff88;
        border: 1px solid #39ff8855; font: 600 13px/1 "Segoe UI", system-ui, sans-serif; white-space: nowrap; }
      button:hover, button:focus-visible { background: #39ff88; color: #03140a; }
      svg { width: 15px; height: 15px; fill: none; stroke: currentColor; stroke-width: 2.4;
        stroke-linecap: round; stroke-linejoin: round; }`;
    button = document.createElement("button");
    const icon = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    icon.setAttribute("viewBox", "0 0 24 24");
    const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
    path.setAttribute("d", "M12 4v11m-5-5 5 5 5-5M5 20h14");
    icon.append(path);
    button.append(icon, document.createElement("span"));
    button.addEventListener("click", press, true);
    root.append(style, button);
    document.documentElement.append(box);
  }
  const say = (key) => (button.lastChild.textContent = chrome.i18n.getMessage(key));

  async function press(e) {
    e.preventDefault();
    e.stopPropagation();
    if (!e.isTrusted) return; // only a person presses it
    say("sending");
    const a = knows.yes === "played" ? await keepIt(video) : await ask({ do: "grab", ...film(video) });
    say(a?.say ?? "video_failed");
    clearTimeout(hide);
    hide = setTimeout(away, 3500);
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
      if (!e.isTrusted || now - last < 150 || globalThis.thrustKeeping) return;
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
      if (box.style.display === "none") say("saveVideo");
      const r = v.getBoundingClientRect();
      // In the corner where a page starts reading, away from close buttons.
      box.style.top = `${Math.max(r.top, 0) + 10}px`;
      const rtl = chrome.i18n.getMessage("@@bidi_dir") === "rtl";
      box.style.left = rtl ? "auto" : `${Math.max(r.left, 0) + 10}px`;
      box.style.right = rtl ? `${Math.max(innerWidth - r.right, 0) + 10}px` : "auto";
      box.style.display = "block";
      clearTimeout(hide);
      hide = setTimeout(away, 2500);
    },
    { passive: true, capture: true },
  );
})();
