// Beside every page: notices when one makes people wait, and offers to go through it.
// While somebody is being led, it looks, asks way.js (in background.js) for the next
// step, and does that: press, scroll, go on. Only a person starts this, or a site that
// a person has been led through before.
(() => {
  if (globalThis.thrustWay || window.top !== window) return;
  globalThis.thrustWay = true;
  const t = (k, ...a) => chrome.i18n.getMessage(k, a.map(String));
  const ask = (m) => chrome.runtime.sendMessage(m).catch(() => null);
  const nap = (ms) => new Promise((r) => setTimeout(r, ms));
  const AD = /(^|[-_\s])(ads?|adv|advert(isement)?s?|adsbygoogle|sponsor(ed)?|banner-?ads?|promo(ted)?|taboola|outbrain)([-_\s\d]|$)/i;

  // ---- looking
  let list = []; // the buttons of the last look
  let numbers = new Map();
  let counted = 0;
  let scrolled = false;
  let checked = false; // there was a captcha here
  const blocked = [];
  let listening = false;
  document.addEventListener("thrust-popup", (e) => listening && blocked.push(String(e.detail).slice(0, 2000)));

  const visible = (el) => {
    const r = el.getBoundingClientRect();
    if (r.width < 6 || r.height < 6) return false;
    const s = getComputedStyle(el);
    return s.visibility !== "hidden" && s.display !== "none" && Number(s.opacity) > 0.1;
  };
  const inAd = (el) => {
    for (let e = el, i = 0; e && i < 7; e = e.parentElement, i++)
      if (AD.test(e.id ?? "") || AD.test(typeof e.className === "string" ? e.className : "")) return true;
    return false;
  };
  const isOff = (el) =>
    el.disabled || el.getAttribute("aria-disabled") === "true" || /(^|[\s_-])disabled([\s_-]|$)/i.test(el.className?.toString() ?? "") || getComputedStyle(el).pointerEvents === "none";

  function buttons() {
    // Some are only boxes that look like a button; their names or the mouse tell.
    const plain = "a,button,input[type=submit],input[type=button],input[type=image],[role=button],[onclick]";
    const boxes = ["btn", "button", "link", "continue"].map((w) => `:is(div,span,p,h1,h2,h3,h4,b,strong,center):is([id*="${w}" i],[class*="${w}" i])`).join();
    const isButton = (el) => el.matches(plain) || (!el.querySelector(plain) && !el.closest(plain) && getComputedStyle(el).cursor === "pointer");
    list = [...document.querySelectorAll(`${plain},${boxes}`)].slice(0, 2000).filter(isButton).slice(0, 1500);
    const out = [];
    list.forEach((el, i) => {
      const text = (el.value || el.textContent || el.getAttribute("aria-label") || el.title || el.alt || "").replace(/\s+/g, " ").trim();
      if (!text || text.length > 90) return;
      const href = el.closest("a[href]")?.getAttribute("href") ?? "";
      const asks = [...(el.form ?? el.closest("form"))?.elements ?? []].some((e) => /^(text|email|tel|textarea)$/.test(e.type) && visible(e));
      // The name its maker gave it, or the box around it: "startButton", "getmylink".
      const name = [el, el.parentElement, el.parentElement?.parentElement].map((e) => e?.id ?? "").find(Boolean) ?? "";
      out.push({ i, text, name: name.slice(0, 60), href, asks, ad: inAd(el) || /sponsored/i.test(el.getAttribute("rel") ?? ""), shown: visible(el), off: isOff(el) });
    });
    return out;
  }
  /** Is a number on the page going down? */
  function counts() {
    const seen = new Map();
    const walk = document.createTreeWalker(document.body ?? document, NodeFilter.SHOW_TEXT);
    for (let n = 0; n < 6000 && walk.nextNode(); n++) {
      const x = /^\D{0,40}(\d{1,3})\D{0,40}$/.exec(walk.currentNode.data.trim());
      if (!x) continue;
      const el = walk.currentNode.parentElement;
      const now = Number(x[1]);
      // One paragraph has many numbers: each is compared with itself, not with its neighbour.
      const all = seen.get(el) ?? [];
      const before = numbers.get(el)?.[all.length];
      if (before !== undefined && now < before && before - now <= 60) counted = Date.now();
      seen.set(el, [...all, now]);
    }
    numbers = seen;
    return Date.now() - counted < 2500;
  }
  const ANSWERS = '[name="g-recaptcha-response"],[name="h-captcha-response"],[name="cf-turnstile-response"]';
  /** The captcha that can be seen and is not solved yet. */
  function captcha() {
    const answers = [...document.querySelectorAll(ANSWERS)];
    if (answers.some((e) => e.value)) return null;
    const boxes = document.querySelectorAll(
      '.g-recaptcha,.h-captcha,.cf-turnstile,iframe[src*="recaptcha/api2/anchor"],iframe[src*="recaptcha/enterprise/anchor"],iframe[src*="hcaptcha.com"],iframe[src*="challenges.cloudflare.com"]',
    );
    // A badge in the corner asks nobody anything.
    const badge = (e) => e.closest(".grecaptcha-badge");
    const box = [...boxes].find((b) => !badge(b) && (visible(b) || b.childElementCount === 0));
    if (box) return box;
    // Some sit in a closed box. Then there is an empty answer, and around it a place
    // that is taken although nothing can be found in it.
    for (const a of answers)
      for (let e = a.parentElement, i = 0; e && i < 4 && !badge(e); e = e.parentElement, i++) {
        if (e.innerText.trim() || e.querySelector("a,button,img,input:not([type=hidden])")) break;
        const r = e.getBoundingClientRect();
        if (r.height >= 40 && r.width >= 100 && visible(e)) return e;
      }
    return null;
  }
  /** What only a person can do here: a captcha, or a sign-in. */
  function person() {
    if (captcha()) {
      checked = true;
      return "captcha";
    }
    return [...document.querySelectorAll("input[type=password]")].some(visible) ? "login" : null;
  }
  function look(links) {
    const counting = counts();
    return {
      url: location.href,
      title: document.title,
      person: person(),
      checked,
      counting,
      scrolled,
      words: (document.body?.innerText ?? "").slice(0, 4000),
      buttons: buttons(),
      links: links ? globalThis.thrustCollect(document, document.baseURI, true).items.slice(0, 1500) : null,
      blocked: blocked.slice(-6),
      pictures: [...document.querySelectorAll("a[href] img")]
        .map((e) => e.closest("a"))
        .filter((a) => /^https?:$/.test(a.protocol) && a.hostname !== location.hostname && !a.textContent.trim())
        .map((a) => a.href)
        .slice(0, 200),
    };
  }

  // ---- a green frame around what the person has to press, as there are often
  // three buttons that only look like it
  let framed = [];
  function frame(...all) {
    all = all.filter(Boolean);
    if (all.length === framed.length && all.every((e, i) => e === framed[i].el)) return;
    for (const f of framed) [f.el.style.outline, f.el.style.outlineOffset] = f.was;
    framed = all.map((el) => ({ el, was: [el.style.outline, el.style.outlineOffset] }));
    for (const el of all) [el.style.outline, el.style.outlineOffset] = ["3px solid #39ff88", "4px"];
    all[0]?.scrollIntoView({ block: "center" });
  }

  // ---- a small bar at the top, in a closed box of its own
  let box, words, go;
  globalThis.thrustBar = () => box;
  /** What shield-page.js has to leave alone, and to keep free. */
  globalThis.thrustNeeds = () => [captcha(), ...framed.map((f) => f.el)].filter(Boolean);
  function bar(text, button, press) {
    if (!box) {
      box = document.createElement("div");
      box.style.cssText = "all:initial;position:fixed;z-index:2147483647;top:12px;left:50%;transform:translateX(-50%)";
      const root = box.attachShadow({ mode: "closed" });
      const style = document.createElement("style");
      style.textContent = `
        div { display: flex; align-items: center; gap: 12px; padding: 9px 14px; border-radius: 12px; background: #060908f2;
          color: #d7ffe6; border: 1px solid #39ff8855; font: 600 13px/1.3 "Segoe UI", system-ui, sans-serif; white-space: nowrap; }
        button { all: unset; cursor: pointer; color: #03140a; background: #39ff88; padding: 5px 11px; border-radius: 8px; }
        button.quiet { color: #39ff88; background: none; padding: 5px 6px; }
        button:focus-visible { outline: 2px solid #fff; }`;
      const line = document.createElement("div");
      line.dir = t("@@bidi_dir");
      [words, go] = ["span", "button"].map((n) => document.createElement(n));
      const shut = document.createElement("button");
      shut.className = "quiet";
      shut.textContent = "✕";
      shut.setAttribute("aria-label", t("keep_close"));
      shut.addEventListener("click", (e) => e.isTrusted && stop());
      go.addEventListener("click", (e) => e.isTrusted && go.act?.());
      line.append(words, go, shut);
      root.append(style, line);
    }
    if (!box.isConnected) document.documentElement.append(box);
    words.textContent = text;
    go.hidden = !button;
    go.style.display = button ? "" : "none";
    go.textContent = button ?? "";
    go.act = press;
  }
  let walking = false;
  globalThis.thrustLed = () => walking;
  let closed = false;
  function stop() {
    closed = true;
    if (walking) ask({ do: "way-end" });
    walking = false;
    strict(false);
    speed(1);
    frame();
    box?.remove();
  }
  let fast = null; // since when, and what the numbers were
  function speed(n) {
    document.dispatchEvent(new CustomEvent("thrust-speed", { detail: String(n) }));
    if (n === 1) return void (fast = null);
    fast ??= { at: Date.now(), from: new Map(numbers) };
    const real = (Date.now() - fast.at) / 1000;
    if (real < 2 || fast.date) return;
    const fell = Math.max(0, ...[...numbers].map(([el, now]) => (fast.from.get(el) ?? now) - now));
    // It goes by the time of day, not by timers.
    if (fell < real * 2) {
      fast.date = true;
      document.dispatchEvent(new CustomEvent("thrust-date"));
    }
  }

  // ---- no new windows while we lead
  const strict = (on) => document.dispatchEvent(new CustomEvent("thrust-strict", { detail: on ? "on" : "off" }));
  let noted = 0; // until when a word about an ad stays in the bar
  function leave(url) {
    document.dispatchEvent(new CustomEvent("thrust-go", { detail: url }));
    location.assign(url);
  }
  /** The real button may want a new tab, by itself or by its form. Nobody would lead on there. */
  function stayHere(el) {
    const opens = (t) => t && !/^_(self|top|parent)$/i.test(t);
    const form = el.form ?? el.closest("form");
    for (const e of [el.closest("a"), form]) if (e && opens(e.target)) e.target = "_self";
    if (opens(el.formTarget)) el.formTarget = "_self";
  }
  /** A person clicks. Pictures that look like a button are ads, the real one has a frame. */
  window.addEventListener(
    "click",
    (e) => {
      if (!walking || !e.isTrusted || e.ctrlKey || e.metaKey || e.shiftKey) return;
      const real = framed.find((f) => f.el.contains(e.target))?.el;
      if (real && !real.closest("a[href]")) stayHere(real);
      const a = e.composedPath().find((n) => n instanceof HTMLAnchorElement && /^https?:$/.test(n.protocol));
      if (!a) return;
      const opens = a.target && !/^_(self|top|parent)$/i.test(a.target);
      if (framed.some((f) => f.el === a || f.el.contains(a))) {
        if (!opens) return;
        // The real one, but in a new tab, where nobody would lead on.
        e.preventDefault();
        return leave(a.href);
      }
      const foreign = a.hostname !== location.hostname;
      if (!foreign || (a.textContent.trim() && !inAd(a))) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      bar(t("way_ad"), t("keep_stop"), stop);
      noted = Date.now() + 3500;
    },
    true,
  );

  // ---- walking
  async function walk() {
    walking = true;
    strict(true);
    await walkOn();
    strict(false);
    speed(1);
  }
  async function walkOn() {
    for (let n = 0; walking; n++) {
      const from = performance.now();
      const see = look(n % 3 === 0);
      const took = performance.now() - from;
      const a = await ask({ do: "way-next", see });
      if (!a || !walking) return;
      if (a.do !== "ask") bar(t(a.slow ? "way_waits" : "way_goes", a.step), t("keep_stop"), stop);
      speed(!a.slow && a.do === "wait" && see.counting ? 20 : 1);
      if (a.do === "ask") frame(a.why === "captcha" && captcha(), list[a.i]);
      else frame();
      globalThis.thrustClear?.();
      if (a.do === "again") {
        location.reload();
        await nap(8000);
      }
      // "… 14 cookies removed"
      const also = a.cleaned > 0 ? ` ${t("way_clean", a.cleaned)}` : "";
      if (a.do === "done" && a.file) {
        walking = false;
        return bar(t("way_file", a.file) + also, t("save"), async () => {
          bar(t("sending"), null);
          const b = await ask({ do: "way-take" });
          bar(t(b?.say ?? "video_failed"), null);
          setTimeout(() => box?.remove(), 4000);
        });
      }
      if (a.do === "done") {
        walking = false;
        const known = { files: "way_files", stuck: "way_stuck" };
        bar(t(known[a.why] ?? "way_there") + also, null);
        setTimeout(() => box?.remove(), 6000);
        return;
      }
      if (a.do === "ask" && Date.now() > noted) bar(t(a.why === "captcha" ? "way_captcha" : a.why === "login" ? "way_login" : "way_press"), t("keep_stop"), stop);
      if (a.do === "go") {
        leave(a.url);
        await nap(8000); // the next page takes over
      }
      if (a.do === "press") {
        const el = list[a.i];
        el?.scrollIntoView({ block: "center" });
        listening = true;
        await nap(120);
        if (el) stayHere(el);
        el?.click();
        await nap(700);
      }
      if (a.do === "scroll") {
        for (let y = 0; y < Math.min(document.documentElement.scrollHeight, 30_000); y += innerHeight * 0.8) {
          scrollTo(0, y);
          await nap(40);
        }
        scrolled = true;
      }
      // A heavy page is looked at less often: never more than a twentieth of the time.
      await nap(Math.min(5000, Math.max(a.do === "ask" ? 1000 : 450, took * 20)));
    }
  }

  chrome.runtime.onMessage.addListener((m, from, reply) => {
    if (m.do !== "way-walk") return;
    reply(true);
    if (!walking) walk();
  });

  (async () => {
    if (document.readyState === "loading") await new Promise((r) => addEventListener("DOMContentLoaded", r, { once: true }));
    const there = !document.dispatchEvent(new CustomEvent("thrust-way-ask", { cancelable: true }));
    const now = await ask({ do: "way-hello", there });
    if (!now) return;
    if (now.again) return location.reload();
    if (now.walking) return walk();
    // Some quiet looks. Most pages are done after the first one.
    for (const wait of [700, 1100, 1500, 3000]) {
      await nap(wait);
      if (closed || !document.querySelector("a,button,input")) return;
      const see = look(false);
      if (see.person === "login") return;
      const a = await ask({ do: "way-look", see });
      if (a?.begin) return walk();
      if (a?.offer)
        return bar(t("way_offer"), t("way_skip"), async () => {
          const b = await ask({ do: "way-begin", url: location.href });
          if (b?.again) return location.reload();
          walk();
        });
      if (a?.quiet) return;
    }
  })();
})();
