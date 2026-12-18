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

  globalThis.thrustKeeping = true;
  const t = (k, ...a) => chrome.i18n.getMessage(k, a.map(String));
  const tell = (m) => document.dispatchEvent(new CustomEvent("thrust-keep-do", { detail: JSON.stringify(m) }));
  const port = chrome.runtime.connect({ name: "keep" });
  let over = false;

  // ---- a small bar at the top, in a closed box of its own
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
  words.textContent = t("keep_start");
  stop.textContent = t("keep_stop");
  stop.addEventListener("click", (e) => e.isTrusted && finish(over ? "" : "keep_stopped"));
  bar.append(words, stop, line);
  root.append(style, bar);
  const show = () => document.documentElement.append(box);
  document.documentElement ? show() : addEventListener("DOMContentLoaded", show);

  function finish(key) {
    if (!key) return box.remove();
    if (over) return;
    over = true;
    globalThis.thrustKeeping = false;
    tell({ end: key });
    words.textContent = t(key) || t("keep_failed");
    stop.textContent = t("keep_close");
    if (key !== "video_accepted") line.style.width = "0";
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
    if (s.waits) words.textContent = t("keep_waits");
    if (s.whole) {
      words.textContent = t("keep_checks");
      port.postMessage({ whole: s.whole });
    } else if (s.of > 0) {
      const n = Math.min(99, Math.floor((s.at / s.of) * 100));
      words.textContent = t("keep_saving", n);
      line.style.width = `${n}%`;
    }
  });
  port.onMessage.addListener((m) => {
    if (m.say) return finish(m.say);
    tell(m); // how much is written, what is missing, or only the clock
  });
  port.onDisconnect.addListener(() => finish("video_missing"));
})();
