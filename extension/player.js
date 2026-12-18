// A small button on videos, when the mouse is on one that Wasl can save. It
// lives in a closed box of its own, so the page cannot restyle or read it.
(() => {
  const SMALL = [200, 110];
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
    const a = await ask({ do: "grab", src: video?.currentSrc ?? "" });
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
      if (!e.isTrusted || now - last < 150) return;
      last = now;
      if (box && e.composedPath().includes(box)) return void clearTimeout(hide);
      const v = under(e.clientX, e.clientY);
      if (!v) return;
      if (v !== video || now - (knows?.at ?? 0) > 3000) {
        video = v;
        knows = { at: now, yes: await ask({ do: "has", src: v.currentSrc }) };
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
