// The other half of the ad shield. It sees real clicks (a page cannot fake
// those), tells the extension which new tab was wanted, and takes away what lies over
// the page: invisible sheets that catch the first click, and false boxes (boxes.js).
(() => {
  if (globalThis.thrustShieldPage) return;
  globalThis.thrustShieldPage = true;

  const send = (m) => chrome.runtime.sendMessage(m).catch(() => {});
  document.addEventListener("thrust-popup", (e) => send({ do: "popup", url: String(e.detail).slice(0, 2000) }));

  const linkAt = (e) => e.composedPath().find((n) => n instanceof HTMLAnchorElement && n.href);
  for (const type of ["click", "auxclick", "contextmenu"])
    window.addEventListener(
      type,
      (e) => {
        const a = e.isTrusted && linkAt(e);
        if (a && !isSheet(a)) send({ do: "wanted", url: a.href });
      },
      true,
    );

  /** What we have put over the page ourselves. */
  const isOurs = (el) => el === globalThis.thrustBar?.() || el === globalThis.thrustGallery?.box;
  function isSheet(el) {
    if (isOurs(el)) return false;
    const r = el.getBoundingClientRect();
    if (r.width * r.height < innerWidth * innerHeight * 0.4) return false;
    const s = getComputedStyle(el);
    if (s.position !== "fixed" && s.position !== "absolute") return false;
    const empty =
      !el.textContent.trim() && !el.querySelector("img,video,picture,canvas,iframe,input") && s.backgroundImage === "none";
    const clear = s.backgroundColor === "transparent" || /, 0\)$/.test(s.backgroundColor);
    return Number(s.opacity) < 0.1 || (empty && clear);
  }
  /** What lies on top at a few places of the window? */
  function sweep() {
    for (const [x, y] of [[0.5, 0.5], [0.2, 0.2], [0.8, 0.8]])
      for (let i = 0; i < 5; i++) {
        const el = document.elementFromPoint(innerWidth * x, innerHeight * y);
        if (!el || el === document.body || el === document.documentElement || !isSheet(el)) break;
        el.style.setProperty("pointer-events", "none", "important");
        send({ do: "popup", url: el.href ?? "" });
      }
  }
  // ---- boxes over the page
  const REAL = "recaptcha|hcaptcha\\.com|challenges\\.cloudflare\\.com|arkoselabs\\.com|funcaptcha\\.com|geetest\\.com";
  const isReal = (f) => new RegExp(REAL).test(f.src ?? "");
  const late = new WeakSet(); // what came after the page was there
  const asked = new WeakSet(); // what came because somebody clicked
  let touched = -Infinity;
  for (const type of ["pointerdown", "keydown"]) addEventListener(type, (e) => e.isTrusted && (touched = performance.now()), true);
  let ready = document.readyState !== "loading";
  // Where we came late ourselves, nobody knows; what lies beside the page was put there.
  const began = document.readyState;
  addEventListener("DOMContentLoaded", () => (ready = true), { once: true });

  /** What can be read in it, also in frames that a script has written. */
  function words(el) {
    let all = el.innerText ?? "";
    for (const f of [...(el.matches("iframe") ? [el] : []), ...el.querySelectorAll("iframe")].slice(0, 5))
      try {
        all += ` ${f.contentDocument?.body?.innerText ?? ""}`;
      } catch {
        // another site's
      }
    return all.slice(0, 3000);
  }
  function seen(el, needs) {
    const r = el.getBoundingClientRect();
    const s = getComputedStyle(el);
    if (s.display === "none" || s.visibility === "hidden" || r.width < 40 || r.height < 30) return null;
    const frames = [...(el.matches("iframe") ? [el] : []), ...el.querySelectorAll("iframe")];
    const kind = (f) => {
      if (f.hasAttribute("srcdoc") || !f.src || /^(about|javascript|data|blob):/.test(f.src)) return "empty";
      return new URL(f.src, location.href).hostname === location.hostname ? "own" : "foreign";
    };
    const kinds = frames.map(kind);
    const wide = Math.min(r.right, innerWidth) - Math.max(r.left, 0);
    const high = Math.min(r.bottom, innerHeight) - Math.max(r.top, 0);
    const crosses = (n) => {
      const q = n.getBoundingClientRect();
      return q.width > 0 && q.left < r.right && q.right > r.left && q.top < r.bottom && q.bottom > r.top;
    };
    return {
      fixed: s.position === "fixed" || s.position === "sticky",
      layer: Number(s.zIndex) || 0,
      late: late.has(el) || (began !== "loading" && el.parentElement === document.documentElement),
      asked: asked.has(el),
      outside: el.parentElement === document.documentElement,
      frame: ["empty", "foreign", "own"].find((k) => kinds.includes(k)) ?? "",
      shut: !el.innerText?.trim() && !frames.length && !el.querySelector("img,video,canvas,svg,input,button,a") && s.backgroundImage === "none",
      share: (Math.max(0, wide) * Math.max(0, high)) / (innerWidth * innerHeight),
      text: words(el),
      name: `${el.id} ${el.className?.toString() ?? ""} ${frames.map((f) => `${f.id} ${f.title} ${f.src.slice(0, 200)}`).join(" ")}`,
      fields: [...el.querySelectorAll("input:not([type=hidden]),textarea,select")].length,
      keeps: frames.some(isReal) || needs.some((n) => el.contains(n)),
      covers: s.position !== "static" && needs.some((n) => !n.contains(el) && crosses(n)),
    };
  }
  let taken = 0;
  /** Take away every false box. Gives how many there were. */
  function clear() {
    if (window.top !== window || !document.body || !globalThis.thrustBoxes) return 0;
    const needs = (globalThis.thrustNeeds?.() ?? []).filter((n) => n?.isConnected);
    const all = new Set();
    for (const el of document.documentElement.children) if (el !== document.body && el !== document.head) all.add(el);
    for (const el of document.body.children) if (late.has(el)) all.add(el);
    // Those that were put deeper into the page: what is on top, and the highest of it
    // that does not hold the rest of the page too.
    const spots = [0.1, 0.5, 0.9].flatMap((x) => [0.1, 0.5, 0.9].map((y) => [innerWidth * x, innerHeight * y]));
    for (const n of needs) {
      const r = n.getBoundingClientRect();
      for (const [x, y] of [[0.5, 0.5], [0.1, 0.2], [0.9, 0.8]]) spots.push([r.left + r.width * x, r.top + r.height * y]);
    }
    for (const [x, y] of spots)
      for (let el = document.elementFromPoint(x, y); el && el !== document.body && el !== document.documentElement; el = el.parentElement)
        if (/fixed|sticky|absolute/.test(getComputedStyle(el).position)) all.add(el);
    let n = 0;
    for (const el of all) {
      if (isOurs(el)) continue;
      if (!el.isConnected || /^(SCRIPT|STYLE|LINK|META|NOSCRIPT|TEMPLATE)$/.test(el.tagName)) continue;
      const box = seen(el, needs);
      if (!box || !globalThis.thrustBoxes.isFake(box)) continue;
      // Away with it, so that it cannot go on working unseen. A page that brings it back
      // again and again gets it hidden instead: no endless fight.
      if (taken++ < 8) el.remove();
      else el.style.setProperty("display", "none", "important");
      n++;
      send({ do: "popup", url: "" });
    }
    // Such boxes often lock the page behind them.
    if (n)
      for (const el of [document.documentElement, document.body])
        if (el.style.overflow === "hidden" || el.style.overflowY === "hidden") el.style.setProperty("overflow", "auto", "important");
    return n;
  }
  globalThis.thrustClear = clear;

  let waiting = false;
  let pause = 150;
  const soon = () => {
    if (waiting) return;
    waiting = true;
    setTimeout(() => {
      waiting = false;
      const from = performance.now();
      sweep();
      clear();
      // Never more than a small part of the time, however heavy the page is.
      pause = Math.min(5000, Math.max(150, (performance.now() - from) * 40));
    }, pause);
  };
  new MutationObserver((ms) => {
    if (ready) for (const m of ms) for (const n of m.addedNodes) if (n.nodeType === 1) {
      late.add(n);
      // Where somebody is led, a click has nothing to open.
      if (performance.now() - touched < 1500 && !globalThis.thrustLed?.()) asked.add(n);
    }
    soon();
  }).observe(document, { childList: true, subtree: true, attributes: true, attributeFilter: ["style", "class"] });
  soon();
})();
