// On the page of a playlist: says that Thrust can save it, gives gallery.js its videos to
// choose from, and saves the chosen ones, one after the other, each as it is done for a
// single video (keep.js). The queue is written down after each, so a closed tab or
// a sleeping computer loses nothing but the video that was on its way.
(() => {
  if (globalThis.thrustListPage || window.top !== window) return;
  globalThis.thrustListPage = true;
  const P = globalThis.thrustPlaylist;
  const shared = globalThis.thrustPage;
  const t = (k, ...n) => chrome.i18n.getMessage(k, n.map(String));
  const ask = (m) => chrome.runtime.sendMessage(m).catch(() => null);
  const asked = location.hash === "#thrust-list"; // Thrust or our menu has opened it

  const here = () => (location.pathname === "/playlist" ? P.idOf(location.href) : "");
  const saved = async () => (await chrome.storage.local.get({ lists: {} })).lists;
  /** One change after the other, also from two tabs, so that none gets lost. */
  const change = (id, by) =>
    navigator.locks.request("thrust-lists", async () => {
      const lists = await saved();
      const q = by(lists[id]);
      await chrome.storage.local.set({ lists: P.recent({ ...lists, [id]: q }) });
    });
  const links = () =>
    [...document.links]
      .filter((a) => a.search.includes("list="))
      .map((a) => ({
        href: a.href,
        text: a.innerText || a.textContent,
        title: a.querySelector("[title]")?.title || a.title,
        thumb: a.querySelector("img")?.currentSrc,
      }));
  const videos = () => P.read(links(), here());
  // The title follows when the site goes from one list to the next; what is written in the head does not.
  const title = () => document.title.replace(/^\(\d+\) /, "").replace(/ - YouTube$/, "").trim() || here();
  /** Pictures further down come only when somebody scrolls; their addresses are known. */
  const picture = (v) => v.thumb || (/(^|\.)youtube\.com$/.test(location.hostname) ? `https://i.ytimg.com/vi/${v.id}/mqdefault.jpg` : "");

  shared.list = {
    id: here,
    title,
    async gather() {
      const done = (await saved())[here()]?.done ?? {};
      const all = videos().map((v) => ({
        key: v.id,
        kind: "video",
        thumb: picture(v),
        words: `${v.n} · ${v.seconds ? P.clock(v.seconds) : t("list_off")}`,
        title: v.title,
        off: !v.seconds,
        had: !!done[v.id],
        film: v,
      }));
      return { all, taken: new Set() };
    },
    async start(items, size) {
      const id = here();
      const chosen = items.map(({ thumb, ...v }) => v);
      const [name, now] = [title(), Date.now()];
      await change(id, (q) => P.begin(q, { title: name, size, items: chosen }, now));
      run(id);
    },
  };

  // ---- one after the other
  let running = false;
  let stopped = false;
  async function run(id) {
    if (running) return;
    running = true;
    stopped = false;
    hide();
    // One queue at a time, however many tabs of the site are open.
    const free = await navigator.locks.request("thrust-list", { ifAvailable: true }, async (lock) => {
      if (!lock) return false;
      await work(id);
      return true;
    });
    running = false;
    if (!free) shared.news({ key: "list_busy", end: true });
    seen = "";
  }
  async function work(id) {
    let q = (await saved())[id];
    for (let why = ""; q?.todo.length; ) {
      const v = q.todo[0];
      const words = `${q.of - q.todo.length + 1}/${q.of}`;
      const key = stopped
        ? "keep_stopped"
        : await shared.keep({ page: v.page, seconds: v.seconds, size: q.size, title: v.title, name: P.name(v), folder: q.title }, words, () => (stopped = true));
      if (!chrome.runtime?.id) return; // the extension has renewed itself
      // Something may have been added in the meantime.
      await change(id, (now) => ([q, why] = P.after(now ?? q, key, Date.now(), v.id))[0]);
      if (!why) continue;
      const left = q.todo.length;
      return shared.news({ key: why === "keep_stopped" ? "list_paused" : why, args: [left], end: true, again: () => run(id), label: "list_on" });
    }
    if (!q) return;
    const lost = q.failed.length;
    shared.news({ key: lost ? "list_done_but" : "list_done", args: [q.of - lost, lost], n: 100, end: true });
  }

  // ---- the sign in the corner
  let chip = null;
  let seen = "";
  const closed = new Set(); // lists for which nobody wants it
  function hide() {
    chip?.remove();
    chip = null;
  }
  /** `n`: how many the page shows until now; more come by the hundred. */
  function show(id, n, q) {
    hide();
    chip = document.createElement("div");
    const rtl = t("@@bidi_dir") === "rtl";
    chip.style.cssText = `all:initial;position:fixed;z-index:2147483646;bottom:16px;${rtl ? "right" : "left"}:16px`;
    const root = chip.attachShadow({ mode: "closed" });
    const style = document.createElement("style");
    style.textContent = `
      div { display: flex; align-items: center; gap: 8px; padding: 7px 8px 7px 14px; border-radius: 99px; background: #060908ee; color: #d7ffe6;
        border: 1px solid #39ff8844; box-shadow: 0 2px 12px #0006; font: 600 13px/1.2 "Segoe UI", system-ui, sans-serif; }
      div[dir=rtl] { padding: 7px 14px 7px 8px; }
      button { all: unset; cursor: pointer; color: #39ff88; padding: 6px 12px; border-radius: 99px; }
      button.go { background: #39ff88; color: #03140a; }
      button:hover { background: #39ff8833; color: #d7ffe6; }
      button.go:hover { background: #8bffb9; color: #03140a; }
      button:focus-visible { outline: 2px solid #39ff88; outline-offset: 2px; }`;
    const line = document.createElement("div");
    line.dir = t("@@bidi_dir");
    const press = (words, act, go) => {
      const b = document.createElement("button");
      b.textContent = words;
      if (go) b.className = "go";
      b.addEventListener("click", (e) => e.isTrusted && act());
      return b;
    };
    const rest = q?.todo.length ?? 0;
    const words = document.createElement("span");
    words.textContent = rest ? t("list_rest", rest) : t("list_found", n % 100 ? n : `${n}+`);
    const choose = press(t("list_choose"), () => ask({ do: "gallery" }), !rest);
    const shut = press("×", () => (closed.add(id), hide()));
    shut.setAttribute("aria-label", t("keep_close"));
    line.append(words, ...(rest ? [press(t("list_on"), () => run(id), true)] : []), choose, shut);
    root.append(style, line);
    document.documentElement.append(chip);
  }
  // Such sites change their pages without loading them again.
  async function look() {
    if (!chrome.runtime?.id) return void (clearInterval(clock), hide());
    const id = here();
    if (!id || running || closed.has(id)) return void ((seen = ""), hide());
    const n = videos().length;
    if (!n) return hide();
    const q = (await saved())[id];
    const now = `${id} ${n} ${q?.todo.length ?? 0}`;
    if (now === seen && chip?.isConnected) return;
    seen = now;
    show(id, n, q);
  }
  const clock = setInterval(look, 1500);

  if (asked && here())
    (async () => {
      for (let i = 0; i < 60 && !videos().length; i++) await new Promise((r) => setTimeout(r, 500));
      if (location.hash === "#thrust-list") history.replaceState(history.state, "", location.href.split("#")[0]);
      if (videos().length) ask({ do: "gallery" });
    })();
})();
