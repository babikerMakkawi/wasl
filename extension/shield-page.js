// The other half of the ad shield. It sees real clicks (a page cannot fake
// those), tells the extension which new tab was wanted, and takes away invisible
// sheets that lie over the page to catch the first click.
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

  function isSheet(el) {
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
  let waiting = false;
  let pause = 150;
  const soon = () => {
    if (waiting) return;
    waiting = true;
    setTimeout(() => {
      waiting = false;
      const from = performance.now();
      sweep();
      // Never more than a small part of the time, however heavy the page is.
      pause = Math.min(5000, Math.max(150, (performance.now() - from) * 40));
    }, pause);
  };
  new MutationObserver(soon).observe(document, { childList: true, subtree: true, attributes: true, attributeFilter: ["style", "class"] });
  soon();
})();
