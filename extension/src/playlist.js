// Playlists on sites whose videos come only into their player: what stands in a list,
// what is next, and what has been saved before. No browser calls, so Node can test it;
// `playlist-page.js` looks and acts.
globalThis.thrustPlaylist = (() => {
  const TIME = /^(?:(\d{1,3}):)?(\d{1,2}):(\d{2})$/;
  const seconds = (line) => {
    const t = TIME.exec(line);
    return t ? Number(t[1] ?? 0) * 3600 + Number(t[2]) * 60 + Number(t[3]) : 0;
  };
  /** 3661 -> "1:01:01" */
  function clock(s) {
    const two = (n) => String(n).padStart(2, "0");
    const [h, m] = [Math.floor(s / 3600), Math.floor((s % 3600) / 60)];
    return h ? `${h}:${two(m)}:${two(Math.floor(s % 60))}` : `${m}:${two(Math.floor(s % 60))}`;
  }
  /** Which list does this address open? Mixes ("RD..") are made up while they play. */
  function idOf(url) {
    try {
      const id = new URL(url).searchParams.get("list") ?? "";
      return /^[\w-]{2,99}$/.test(id) && !id.startsWith("RD") ? id : "";
    } catch {
      return "";
    }
  }

  /**
   * The videos of a list, from the links of its page: { href, text, title, thumb }. Each says
   * its place in the list; one link has the length, another one the name.
   * Gives [{ id, n, title, seconds, page, thumb }]; seconds 0: live, not yet out, or gone.
   */
  function read(links, list) {
    const all = [];
    for (const l of links) {
      if (idOf(l.href) !== list) continue;
      const u = new URL(l.href);
      const id = u.searchParams.get("v") ?? "";
      const n = Number(u.searchParams.get("index")) || 0;
      // Chapters have a time, and "Play all" has no place in the list.
      if (id && n > 0 && !u.searchParams.has("t")) all.push({ ...l, id, n, u });
    }
    const found = new Map();
    for (const l of all) {
      let v = found.get(l.id);
      if (!v) {
        for (const k of ["index", "list", "pp", "start_radio"]) l.u.searchParams.delete(k);
        l.u.hash = "";
        found.set(l.id, (v = { id: l.id, n: l.n, title: "", seconds: 0, page: l.u.href, thumb: "" }));
      }
      if (l.n !== v.n) continue; // the same video once more, further down
      const lines = (l.text ?? "").split("\n").map((x) => x.trim()).filter(Boolean);
      const long = Math.max(0, ...lines.map(seconds));
      v.seconds = Math.max(v.seconds, long);
      v.thumb ||= l.thumb ?? "";
      // The link with the length may also say "Now playing"; the one without it is the name.
      const name = l.title || (long ? "" : lines.sort((a, b) => b.length - a.length)[0]) || "";
      if (name.length > v.title.length) v.title = name;
    }
    return [...found.values()].sort((a, b) => a.n - b.n);
  }

  /** The number stays the place in the list, also if only some were chosen. */
  const name = (v) => `${String(v.n).padStart(3, "0")} - ${v.title || v.id}`;

  // ---- the queue of one list: { title, size, todo, failed, done, bad, of, at }
  /** The person has chosen. What was chosen before and is not done stays. */
  function begin(old, { title, size, items }, now) {
    const todo = new Map([...(old?.todo ?? []), ...items].map((v) => [v.id, v]));
    const done = { ...old?.done };
    for (const v of items) delete done[v.id]; // once more, if somebody wants it
    return {
      title,
      size,
      todo: [...todo.values()].sort((a, b) => a.n - b.n),
      failed: (old?.failed ?? []).filter((v) => !todo.has(v.id)),
      done,
      bad: 0,
      of: todo.size,
      at: now,
    };
  }
  /** These stop everything: the next one would end in the same way. */
  const HALT = ["keep_stopped", "keep_busy", "keep_front", "video_missing", "video_disk_full"];
  /**
   * The video `id` has ended with `key`. Gives [queue, why it has to rest or ""]. It need not be
   * the first one any more: somebody may have chosen more in the meantime.
   * Three in a row that the site has stopped: it wants us to stop, so we do.
   */
  function after(q, key, now, id) {
    if (HALT.includes(key)) return [{ ...q, at: now }, key];
    const v = q.todo.find((v) => v.id === id);
    if (!v) return [{ ...q, at: now }, ""];
    const todo = q.todo.filter((o) => o !== v);
    if (key === "video_accepted") return [{ ...q, todo, done: { ...q.done, [v.id]: 1 }, bad: 0, at: now }, ""];
    const failed = [...q.failed, { ...v, why: key }];
    const bad = key === "keep_failed" ? q.bad + 1 : 0;
    if (bad < 3) return [{ ...q, todo, failed, bad, at: now }, ""];
    const back = failed.slice(-3).map(({ why, ...one }) => one);
    return [{ ...q, todo: [...back, ...todo], failed: failed.slice(0, -3), bad: 0, at: now }, "list_stuck"];
  }
  /** Lists that nobody has touched for long are forgotten. */
  const recent = (lists) => Object.fromEntries(Object.entries(lists).sort((a, b) => b[1].at - a[1].at).slice(0, 40));

  return { read, idOf, clock, name, begin, after, recent };
})();
