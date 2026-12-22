// Reads every address out of a page, with what finder.js needs to judge it. It
// only looks: nothing is clicked, changed or loaded. Runs inside the page (and
// its frames), and in links.js on pages that were fetched.
globalThis.thrustCollect = (doc, base, live) => {
  const MOST = 5000;
  const out = [];
  const seen = new Set();
  const win = live ? doc.defaultView : null;
  const AD = /(^|[-_\s])(ads?|adv|advert(isement)?s?|adsbygoogle|sponsor(ed)?|banner-?ads?|promo(ted)?|taboola|outbrain)([-_\s\d]|$)/i;

  const add = (url, how, el, more = {}) => {
    if (!url || out.length >= MOST || /^(javascript|data|blob|mailto|tel|about):/i.test(url)) return;
    const item = { url: String(url).slice(0, 8000), how, ...more };
    if (el) {
      item.text ??= textOf(el);
      item.near = around(el);
      if (inAd(el)) item.ad = true;
      if (/sponsored/i.test(el.getAttribute("rel") ?? "")) item.sponsored = true;
      if (live && isSheet(el)) item.overlay = true;
    }
    if (live && win.top !== win) item.frame = doc.location.href;
    const key = `${item.url}\n${item.text ?? ""}`;
    if (!seen.has(key)) out.push(item);
    seen.add(key);
  };
  const textOf = (el) =>
    (
      el.textContent?.trim() ||
      el.getAttribute("aria-label") ||
      el.getAttribute("title") ||
      el.querySelector?.("img[alt]")?.getAttribute("alt") ||
      ""
    ).slice(0, 300);
  /** The words right after a link: often the size. */
  const around = (el) => {
    const next = el.nextSibling;
    return next?.nodeType === 3 ? next.textContent.trim().slice(0, 60) : "";
  };
  const inAd = (el) => {
    for (let e = el, i = 0; e && i < 7; e = e.parentElement, i++)
      if (AD.test(e.id ?? "") || AD.test(typeof e.className === "string" ? e.className : "")) return true;
    return false;
  };
  /** Covers much of the window, and cannot be seen. */
  const isSheet = (el) => {
    const r = el.getBoundingClientRect();
    if (r.width * r.height < win.innerWidth * win.innerHeight * 0.4) return false;
    const s = win.getComputedStyle(el);
    const empty = !el.textContent.trim() && !el.querySelector("img,video,picture") && s.backgroundImage === "none";
    return Number(s.opacity) < 0.1 || empty;
  };
  const ADDRESS = /\b(?:https?:\/\/|magnet:\?xt=urn:btih:)[^\s"'`<>\\)]+/gi;
  const packed = (s) => s.match(/[A-Za-z0-9+/_-]{20,}={0,2}/g) ?? [];

  const read = (root) => {
    for (const el of root.querySelectorAll("a[href],area[href]"))
      add(el.getAttribute("href"), "link", el, el.hasAttribute("download") ? { download: el.getAttribute("download") } : {});
    for (const el of root.querySelectorAll("video[src],audio[src],source[src]")) add(el.getAttribute("src"), "media", el);
    // Buttons that keep their address in an attribute.
    for (const el of root.querySelectorAll("button,[onclick],[role=button],input[type=button],[data-href],[data-url],[data-link],[data-clipboard-text]"))
      for (const a of el.attributes) {
        if (a.name === "href" || a.name === "class" || a.name === "style" || a.value.length < 10) continue;
        const direct = a.value.match(ADDRESS);
        if (direct) for (const u of direct) add(u, "button", el);
        else if (a.name.startsWith("data-") && packed(a.value).length === 1) {
          const u = unpack(a.value.trim());
          if (u) add(u, "button", el);
        }
      }
    for (const el of root.querySelectorAll("form[action]"))
      if ((el.getAttribute("method") ?? "get").toLowerCase() === "get" && DOWN.test(el.textContent)) add(el.getAttribute("action"), "button", el);
    for (const el of root.querySelectorAll("*")) if (el.shadowRoot) read(el.shadowRoot);
  };
  const DOWN = /down\s?load|تحميل|تنزيل/i;
  const unpack = (s) => {
    for (const t of [s, [...s].reverse().join("")])
      try {
        const u = atob(t.replace(/-/g, "+").replace(/_/g, "/"));
        if (/^(https?:\/\/|magnet:\?)[\x21-\x7e]+$/.test(u)) return u;
      } catch {
        /* not packed like this */
      }
    return null;
  };

  read(doc);
  // "This page moves on in 3 seconds."
  const jump = doc.querySelector('meta[http-equiv="refresh" i]')?.getAttribute("content");
  const to = /url\s*=\s*['"]?([^'"]+)/i.exec(jump ?? "")?.[1];
  if (to) add(to.trim(), "jump", null, { text: "" });
  // Pages that wait before they show a link have it in their own script.
  const FILE = /\.(mp4|mkv|avi|mov|webm|mp3|flac|m4a|zip|rar|7z|gz|xz|iso|pdf|epub|apk|dmg|msi|torrent|srt)(\?|#|$)/i;
  for (const s of doc.querySelectorAll("script:not([src])")) {
    const code = s.textContent.slice(0, 400_000);
    for (const m of code.matchAll(/location(?:\.href)?\s*=\s*["'](https?:\/\/[^"']+)["']|location\.(?:assign|replace)\(\s*["'](https?:\/\/[^"']+)["']/g))
      add(m[1] ?? m[2], "jump", null, { text: "" });
    for (const m of code.match(ADDRESS) ?? []) if (FILE.test(m) || m.startsWith("magnet:")) add(m, "script", null, { text: "" });
    for (const p of packed(code).slice(0, 400)) {
      const u = unpack(p);
      if (u) add(u, "script", null, { text: "" });
    }
  }
  // Addresses that are only written down.
  const text = (live ? doc.body?.innerText : doc.body?.textContent) ?? "";
  const known = new Set(out.map((i) => i.url));
  for (const u of text.slice(0, 1_000_000).match(ADDRESS) ?? []) {
    const clean = u.replace(/[.,;:!?]+$/, "");
    if (!known.has(clean)) add(clean, "text", null, { text: "" });
  }
  // Addresses without a site are meant as seen from this page.
  for (const i of out)
    try {
      i.url = new URL(i.url, base).href;
    } catch {
      /* finder.js throws it away */
    }
  return { url: live ? doc.location.href : base, title: doc.title, items: out };
};
