// All videos and pictures of the open page, to choose from. The popup opens it, never
// the page. It lies over the page in a closed box, so that the page can go on loading
// below: many show more only when somebody scrolls. What there is, `player.js` knows.
(() => {
  if (globalThis.thrustGallery) return globalThis.thrustGallery.open();
  const MOST = 2000;
  const t = (k, ...n) => chrome.i18n.getMessage(k, n.map(String));
  const nap = (ms) => new Promise((r) => setTimeout(r, ms));
  const items = new Map(); // key -> { kind, film, thumb, words, tile, on, done }
  const auto = { video: false, image: false }; // new ones are ticked, too
  let show = "all";
  let running = false;
  let clock = 0;
  let from = null; // where the page was
  let last = null; // the tile that was pressed before
  let lists = null; // a playlist, with its own ways to look and to save (playlist-page.js)
  let shown = "";

  // ---- how it looks
  const box = document.createElement("div");
  box.style.cssText = "all:initial;position:fixed;inset:0;z-index:2147483647";
  const root = box.attachShadow({ mode: "closed" });
  const style = document.createElement("style");
  style.textContent = `
    * { box-sizing: border-box; font: 500 14px/1.4 "Segoe UI", system-ui, sans-serif; }
    .back { position: absolute; inset: 0; background: #000a; }
    section { position: absolute; inset: 4vh 4vw; display: flex; flex-direction: column; border-radius: 18px; overflow: hidden;
      background: #060908; color: #eaf3ee; border: 1px solid #39ff8844; box-shadow: 0 12px 60px #000c; }
    header, footer { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; padding: 12px 16px; background: #0d1110; }
    h1 { font-size: 17px; font-weight: 650; margin: 0; flex: 1 1 100%; padding-inline-end: 44px; }
    button { min-height: 36px; padding: 0 14px; border-radius: 10px; border: 1px solid #2c3833; background: none; color: #eaf3ee; cursor: pointer; }
    button:hover { border-color: #39ff88; }
    button:focus-visible { outline: 2px solid #39ff88; outline-offset: 2px; }
    button:disabled { opacity: .45; cursor: default; }
    [role=group] { display: flex; border: 1px solid #2c3833; border-radius: 10px; overflow: hidden; }
    [role=group] button { border: 0; border-radius: 0; }
    [role=group] button[aria-pressed=true] { background: #22302a; color: #39ff88; }
    i { flex: 1; }
    .tick::before { content: ""; display: inline-block; width: 14px; height: 14px; margin-inline-end: 8px; vertical-align: -2px; border-radius: 4px;
      border: 1.5px solid #8f9c96; }
    .tick[aria-checked=true]::before { background: #39ff88; border-color: #39ff88; }
    .tick[aria-checked=mixed]::before { background: linear-gradient(#39ff88, #39ff88) center / 8px 2px no-repeat; }
    .go { background: #39ff88; color: #03140a; border-color: #39ff88; font-weight: 650; }
    .close { position: absolute; top: 10px; inset-inline-end: 12px; width: 36px; padding: 0; border: 0; font-size: 20px; }
    main { flex: 1; overflow-y: auto; overscroll-behavior: contain; padding: 14px 16px; }
    .grid { display: grid; gap: 10px; grid-template-columns: repeat(auto-fill, minmax(140px, 1fr)); }
    .tile { position: relative; aspect-ratio: 3 / 4; padding: 0; overflow: hidden; border: 2px solid #1b2420; border-radius: 12px; background: #111715;
      content-visibility: auto; contain-intrinsic-size: 140px 187px; }
    .tile img { width: 100%; height: 100%; object-fit: cover; display: block; }
    .tile b { position: absolute; top: 8px; inset-inline-start: 8px; width: 24px; height: 24px; border-radius: 50%; background: #0009; border: 2px solid #fff; }
    .tile[aria-pressed=true] { border-color: #39ff88; }
    .tile[aria-pressed=true] b { background: #39ff88; border-color: #39ff88; }
    .tile[aria-pressed=true] b::after { content: ""; position: absolute; left: 7px; top: 3px; width: 5px; height: 10px; border: solid #03140a; border-width: 0 2.5px 2.5px 0; transform: rotate(45deg); }
    .tile span { position: absolute; inset: auto 0 0 0; padding: 18px 8px 6px; text-align: start; font-size: 12px; color: #fff; background: linear-gradient(#0000, #000c); }
    .list .grid { grid-template-columns: repeat(auto-fill, minmax(190px, 1fr)); }
    .list .tile { aspect-ratio: 16 / 13; contain-intrinsic-size: 190px 154px; }
    .list .tile span { padding-top: 26px; background: linear-gradient(#0000, #000d 40%); }
    .tile strong { display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; font: inherit; font-weight: 650; unicode-bidi: plaintext; }
    .tile em { position: absolute; top: 8px; inset-inline-end: 8px; padding: 2px 8px; border-radius: 99px; background: #000b; color: #39ff88; font-style: normal; font-size: 12px; }
    .tile.had img, .tile.off img { opacity: .45; }
    .tile.off { cursor: default; }
    .tile.off b { display: none; }
    select, input { min-height: 36px; box-sizing: border-box; padding: 0 10px; border-radius: 10px; border: 1px solid #2c3833; background: #0d1110; color: #eaf3ee; }
    input { width: 180px; font: inherit; }
    select:focus-visible, input:focus-visible { outline: 2px solid #39ff88; outline-offset: 2px; }
    [hidden] { display: none !important; }
    .tile.done img { opacity: .35; }
    .tile.done b { display: none; }
    p { margin: 0; color: #8f9c96; font-size: 13px; }
    .none { padding: 40px 0; text-align: center; }`;
  const make = (tag, props = {}, ...inside) => {
    const e = Object.assign(document.createElement(tag), props);
    e.append(...inside);
    return e;
  };
  /** Only a person presses these, no script of the page. */
  const press = (words, act, props = {}) => {
    const b = make("button", { type: "button", textContent: words, ...props });
    b.addEventListener("click", (e) => e.isTrusted && act(e));
    return b;
  };
  const views = { all: "gallery_all", video: "gallery_videos", image: "gallery_pictures" };
  const view = Object.fromEntries(Object.keys(views).map((k) => [k, press("", () => ((show = k), draw()))]));
  const every = Object.fromEntries(["video", "image"].map((k) => [k, press("", () => tickAll(k), { className: "tick", role: "checkbox" })]));
  const more = press("", () => (running ? (running = false) : goOn()));
  const go = press("", () => save(), { className: "go" });
  // Playlists: one size for all of them.
  const size = make("select", { ariaLabel: t("keep_size") });
  for (const [k, n] of [["hd1080", 1080], ["hd720", 720], ["large", 480], ["medium", 360]]) size.append(make("option", { value: k, textContent: t("list_size", n) }));
  const find = make("input", { type: "search", placeholder: t("list_find"), ariaLabel: t("list_find"), dir: "auto" });
  find.addEventListener("input", () => draw());
  const sum = make("p");
  const head = make("h1");
  const note = make("p", { role: "status" });
  const none = make("p", { className: "none" });
  const grid = make("div", { className: "grid" });
  const choose = make("div", {}, ...Object.values(view));
  choose.setAttribute("role", "group");
  const panel = make(
    "section",
    { dir: t("@@bidi_dir") },
    make("header", {}, head, choose, size, find, make("i"), every.video, every.image),
    make("main", {}, none, grid),
    make("footer", {}, more, note, make("i"), sum, go),
    press("×", () => close(), { className: "close", ariaLabel: t("keep_close") }),
  );
  panel.setAttribute("role", "dialog");
  panel.setAttribute("aria-label", t("gallery"));
  root.append(style, make("div", { className: "back" }), panel);
  // The page has keys of its own.
  for (const k of ["keydown", "keyup", "keypress"])
    box.addEventListener(k, (e) => {
      e.stopPropagation();
      if (k === "keydown" && e.key === "Escape") close();
    });

  // ---- what is there
  const list = (kind) => [...items.values()].filter((i) => kind === "all" || i.kind === kind);
  const free = (kind) => list(kind).filter((i) => !i.done && !i.off);
  /** What "all" means: not what was saved before. That comes again only if it is ticked itself. */
  const fresh = (kind) => free(kind).filter((i) => (!i.had || i.on) && meant(i));
  /** Only some of a long list: every word that was typed is in the title. */
  const meant = (i) => !lists || find.value.toLowerCase().split(/\s+/).every((w) => (i.title ?? "").toLowerCase().includes(w));
  function tile(one) {
    const b = press("", (e) => {
      if (one.done || one.off) return;
      const on = !one.on;
      // With Shift: everything from the last one to this one.
      const all = free(show);
      const [a, z] = [all.indexOf(last), all.indexOf(one)];
      for (const i of e.shiftKey && a >= 0 ? all.slice(Math.min(a, z), Math.max(a, z) + 1) : [one]) i.on = on;
      if (!on) auto[one.kind] = false;
      last = one;
      draw();
    }, { className: "tile" });
    if (one.thumb) b.append(make("img", { src: one.thumb, alt: "", loading: "lazy", decoding: "async" }));
    b.append(make("b"), make("span", { dir: "ltr" }, ...(one.title ? [make("strong", { textContent: one.title })] : []), one.words));
    if (one.had) b.append(make("em", { textContent: t("list_had") }));
    b.classList.toggle("had", !!one.had);
    b.classList.toggle("off", !!one.off);
    b.setAttribute("aria-label", `${t(one.kind === "video" ? "gallery_video" : "gallery_picture")} ${one.title ?? one.film.name ?? one.words}`);
    return b;
  }
  async function look() {
    const { all, taken } = await (lists ?? globalThis.thrustPage).gather();
    // A picture that turns out to belong to a post is there already.
    for (const [key, i] of items) if (i.loose && !i.done && taken.has(i.path)) i.tile.remove(), items.delete(key);
    for (const one of all) {
      const old = items.get(one.key);
      if (old) old.film = one.film; // its address may be a newer one
      if (old?.off && !one.off) {
        // The page has written its length only now.
        Object.assign(old, one, { on: auto[one.kind] && !one.had && meant(one) });
        const now = tile(old);
        old.tile.replaceWith(now);
        old.tile = now;
      }
      if (old || items.size >= MOST) continue;
      items.set(one.key, one);
      one.on = auto[one.kind] && !one.off && !one.had && meant(one);
      one.tile = tile(one);
      grid.append(one.tile);
    }
    draw();
  }
  function draw() {
    for (const k in view) {
      view[k].textContent = t(views[k], list(k).length);
      view[k].setAttribute("aria-pressed", show === k);
    }
    for (const k in every) {
      const [all, on] = [fresh(k), free(k).filter((i) => i.on)];
      every[k].textContent = t(k === "video" ? "gallery_every_video" : "gallery_every_picture");
      every[k].disabled = !all.length;
      every[k].setAttribute("aria-checked", all.length && on.length === all.length ? "true" : on.length ? "mixed" : "false");
    }
    for (const i of items.values()) {
      i.tile.hidden = (show !== "all" && i.kind !== show) || !meant(i);
      i.tile.style.display = i.tile.hidden ? "none" : "";
      i.tile.setAttribute("aria-pressed", !!i.on);
      i.tile.classList.toggle("done", !!i.done);
    }
    none.textContent = t("gallery_none");
    none.hidden = list(show).length > 0;
    const n = free("all").filter((i) => i.on).length;
    go.textContent = t("gallery_go", n);
    const long = lists ? free("all").reduce((a, i) => a + (i.on ? i.film.seconds : 0), 0) : 0;
    sum.textContent = long ? globalThis.thrustPlaylist.clock(long) : "";
    // A list is saved as a whole, so its end has to be there first.
    go.disabled = !n || busy || (!!lists && running);
    more.textContent = t(running ? "keep_stop" : "gallery_more");
  }
  function tickAll(kind) {
    const all = fresh(kind);
    const on = !all.every((i) => i.on);
    auto[kind] = on;
    for (const i of all) i.on = on;
    draw();
    // All of a long list, and not only what the page has shown until now.
    if (lists && on && !running) goOn();
  }

  // ---- more of the page: down, as slowly as it can follow, and only when somebody asks
  function scroller() {
    const page = document.scrollingElement;
    const held = [document.documentElement, document.body].some((e) => getComputedStyle(e).overflowY === "hidden");
    const long = (e) => e.scrollHeight > e.clientHeight + 50;
    if (page && !held && long(page)) return page;
    for (const e of document.elementsFromPoint(innerWidth / 2, innerHeight / 2))
      for (let p = e; p && p !== document.body; p = p.parentElement)
        if (p !== box && long(p) && /auto|scroll/.test(getComputedStyle(p).overflowY)) return p;
    return null; // a question lies over the page, or there is no more of it
  }
  async function goOn() {
    running = true;
    note.textContent = t("gallery_loading");
    draw();
    let still = 0;
    while (running && still < 5 && items.size < MOST) {
      const s = scroller();
      if (!s) break;
      from ??= [s, s.scrollTop];
      const [n, high] = [items.size, s.scrollHeight];
      s.scrollTo({ top: s.scrollTop + s.clientHeight * 0.9, behavior: "instant" });
      const end = s.scrollTop + s.clientHeight > s.scrollHeight - 60;
      await nap(end ? 1200 : 400);
      await look();
      still = !end || items.size > n || s.scrollHeight > high ? 0 : still + 1;
    }
    note.textContent = running && !lists ? t("gallery_end") : "";
    running = false;
    draw();
  }

  let busy = false;
  async function save() {
    const all = free("all").filter((i) => i.on);
    if (lists) {
      await lists.start(all.map((i) => i.film), size.value);
      return close();
    }
    busy = true;
    draw();
    let [n, say] = [0, "post_there"];
    // Several stay together in a folder; the time is part of its name if the page has none.
    const folder = all.length > 1 ? Date.now() : 0;
    for (let at = 0; at < all.length; at += 50) {
      const some = all.slice(at, at + 50);
      const a = await chrome.runtime.sendMessage({ do: "all", some: true, folder, all: some.map((i) => i.film) }).catch(() => null);
      if (a?.say !== "post_added" && a?.say !== "post_there") {
        say = a?.say ?? "video_missing";
        break;
      }
      n += a.n ?? 0;
      if (n) say = "post_added";
      for (const i of some) [i.on, i.done] = [false, true];
      note.textContent = t(say, n);
      draw();
    }
    busy = false;
    note.textContent = t(say, n);
    draw();
  }

  function open() {
    globalThis.thrustPage.busy = true; // the round button waits
    lists = globalThis.thrustPage.list?.id() ? globalThis.thrustPage.list : null;
    // Another list, or this one after something of it was saved: from the beginning.
    if (lists || shown) {
      items.clear();
      grid.replaceChildren();
      auto.video = auto.image = false;
      note.textContent = "";
      last = null;
    }
    shown = lists?.id() ?? "";
    panel.classList.toggle("list", !!lists);
    choose.hidden = every.image.hidden = !!lists;
    size.hidden = find.hidden = !lists;
    find.value = "";
    head.textContent = lists?.title() ?? t("gallery");
    document.documentElement.append(box);
    clearInterval(clock);
    clock = setInterval(() => (chrome.runtime?.id ? look() : close()), 2000);
    look();
    go.focus({ preventScroll: true });
  }
  function close() {
    running = false;
    clearInterval(clock);
    box.remove();
    globalThis.thrustPage.busy = false;
    from?.[0].scrollTo({ top: from[1], behavior: "instant" });
    from = null;
  }
  globalThis.thrustGallery = { open, close, root, box }; // seen by our own scripts only
  open();
})();
