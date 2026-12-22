// The other half of `keep.js`, outside the page's own scripts: carries the pieces to
// Thrust and shows how far it is. The page cannot start it: `background.js` knows
// whether a person has asked for it in this very tab, and closes the line if not.
(() => {
  let order = null;
  try {
    order = JSON.parse(sessionStorage.getItem("thrust-keep"));
  } catch {
    /* no order */
  }
  if (!order) return;
  addEventListener("DOMContentLoaded", () => sessionStorage.removeItem("thrust-keep"));
  if (order.page !== location.href.split("#")[0] || Date.now() - order.at > 60_000) return;
  const inside = window !== window.top;
  if (!!order.frame !== inside) return;

  globalThis.thrustKeeping = true;
  const t = (k, ...a) => chrome.i18n.getMessage(k, a.map(String));
  const tell = (m) => document.dispatchEvent(new CustomEvent("thrust-keep-do", { detail: JSON.stringify(m) }));
  const port = chrome.runtime.connect({ name: "keep" });
  let over = false;

  // In a frame that nobody sees, player.js in the page around it shows how far it is.
  const above = inside ? window.top.document : null;
  const tellAbove = (m) => above.dispatchEvent(new CustomEvent("thrust-keep-news", { detail: JSON.stringify(m) }));
  const show = inside ? tellAbove : ownBar();
  if (inside) document.addEventListener("thrust-keep-stop", () => finish("keep_stopped"));
  show({ key: "keep_start" });

  /** A small bar at the top, in a closed box of its own. */
  function ownBar() {
    const box = document.createElement("div");
    box.style.cssText = "all:initial;position:fixed;z-index:2147483647;top:12px;left:50%;transform:translateX(-50%)";
    const root = box.attachShadow({ mode: "closed" });
    const style = document.createElement("style");
    style.textContent = `
      div { display: flex; align-items: center; gap: 12px; padding: 9px 14px; border-radius: 12px; overflow: hidden;
        position: relative; background: #060908f2; color: #d7ffe6; border: 1px solid #39ff8855;
        font: 600 13px/1.3 "Segoe UI", system-ui, sans-serif; white-space: nowrap; }
      i { position: absolute; inset-inline-start: 0; bottom: 0; height: 3px; width: 0; background: #39ff88; transition: width .4s; }
      button { all: unset; cursor: pointer; color: #39ff88; padding: 2px 6px; border-radius: 6px; }
      button:hover, button:focus-visible { background: #39ff88; color: #03140a; }`;
    const bar = document.createElement("div");
    bar.dir = t("@@bidi_dir");
    const [words, stop, line] = ["span", "button", "i"].map((n) => document.createElement(n));
    stop.textContent = t("keep_stop");
    stop.addEventListener("click", (e) => e.isTrusted && (over ? box.remove() : finish("keep_stopped")));
    bar.append(words, stop, line);
    root.append(style, bar);
    const put = () => document.documentElement.append(box);
    document.documentElement ? put() : addEventListener("DOMContentLoaded", put);
    return ({ key, n, end }) => {
      words.textContent = t(key, n ?? "") || t("keep_failed");
      if (n !== undefined) line.style.width = `${n}%`;
      if (end) stop.textContent = t("keep_close");
      if (end && key !== "video_accepted") line.style.width = "0";
    };
  }

  function finish(key) {
    if (over) return;
    over = true;
    globalThis.thrustKeeping = false;
    tell({ end: key });
    show({ key, end: true });
    port.disconnect();
  }

  document.addEventListener("thrust-kept", (e) => {
    if (over) return;
    const at = e.detail.indexOf(" ");
    port.postMessage({ part: e.detail.slice(0, at), data: e.detail.slice(at + 1) });
  });
  document.addEventListener("thrust-keep-state", (e) => {
    if (over) return;
    const s = JSON.parse(e.detail);
    if (s.end) return finish(s.end);
    if (s.waits) show({ key: "keep_waits" });
    if (s.whole) {
      show({ key: "keep_checks", n: 99 });
      port.postMessage({ whole: s.whole });
    } else if (s.of > 0) {
      const n = Math.min(99, Math.floor((s.at / s.of) * 100));
      show({ key: "keep_saving", n });
    }
  });
  port.onMessage.addListener((m) => {
    if (m.say) return finish(m.say);
    tell(m); // how much is written, what is missing, or only the clock
  });
  port.onDisconnect.addListener(() => finish("video_missing"));
})();
