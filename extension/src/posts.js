// Posts of people: one or more videos and pictures that belong together. Large sites
// describe them in their pages' data, in a few usual shapes. This reads such shapes
// wherever they come from; it knows no site. No browser calls, so Node can test it.
//
// A post: { id, code, by, text, at, items: [{ kind, ids, paths, thumb, src, files, manifest }] }
//   picture: `src` is the largest one
//   video:   `files` [{ src, height, common }], the best first, and perhaps a `manifest`
globalThis.thrustPosts = (() => {
  const MOST = 400;
  const web = (u) => typeof u === "string" && /^https?:\/\/[^/]/.test(u);
  /** The same file has other addresses for every size, server and hour, but one path. */
  const path = (u) => {
    try {
      return new URL(u).pathname;
    } catch {
      return "";
    }
  };
  const number = (id) => /\d{6,}/.exec(String(id ?? ""))?.[0];
  const lines = (w, h) => (w > 0 && h > 0 ? Math.min(w, h) : 0);
  /** Without the line that some write before it. */
  const plain = (list) => (typeof list === "string" && list.includes("<MPD") ? list.slice(list.indexOf("<MPD")).trim() : undefined);
  const words = (t) => (typeof t === "string" ? t : typeof t?.text === "string" ? t.text : "");

  /** One file for each size: the one that plays everywhere, and of those the largest. */
  function best(files) {
    const all = new Map();
    for (const f of files) {
      const old = all.get(f.height);
      if (!old || f.common > old.common || (f.common === old.common && f.size > old.size)) all.set(f.height, f);
    }
    return [...all.values()].sort((a, b) => b.height - a.height).map(({ src, height, common }) => ({ src, height, common }));
  }

  // ---- the first shape: versions of pictures and videos, several in "carousel_media"
  function versions(o) {
    const several = Array.isArray(o.carousel_media) ? o.carousel_media : [];
    // Only the first picture is told of a post with more, or of a video its cover.
    if (!several.length && (o.media_type === 8 || o.carousel_media_count > 1)) return null;
    const items = (several.length ? several : [o]).map(version);
    if (items.includes(null)) return null;
    return { id: number(o.pk ?? o.id), code: words(o.code), by: words(o.user?.username ?? o.owner?.username), text: words(o.caption), at: Number(o.taken_at) || 0, items };
  }
  function version(o) {
    const ids = [...new Set([number(o.pk), number(o.id)].filter(Boolean))];
    const all = (o.image_versions2?.candidates ?? []).filter((c) => web(c?.url));
    // Without numbers, the address says what it was made smaller to. No word: not at all.
    const size = (c) => c.width * c.height || (Number(/[_-][sp](\d+)x/.exec(new URL(c.url).searchParams.get("stp") ?? "")?.[1] ?? Infinity) ** 2);
    const small = all.filter((c) => size(c) >= 240 * 240).reduce((a, c) => (a && size(a) <= size(c) ? a : c), null);
    const thumb = (small ?? all[0])?.url;
    const videos = (Array.isArray(o.video_versions) ? o.video_versions : []).filter((v) => web(v?.url));
    const manifest = plain(o.video_dash_manifest);
    if (videos.length || manifest) {
      const files = best(videos.map((v) => ({ src: v.url, height: lines(v.width, v.height), common: true, size: v.width * v.height || 0 })));
      return { kind: "video", ids, thumb, seconds: Number(o.video_duration) || 0, paths: videos.map((v) => path(v.url)), files, manifest };
    }
    if (o.media_type === 2) return null;
    const top = all.reduce((a, c) => (a && size(a) >= size(c) ? a : c), null);
    return top && { kind: "image", ids, thumb, paths: [...new Set(all.map((c) => path(c.url)))], src: top.url };
  }

  // ---- the second shape: "video" with its rates, or "imagePost"
  function rates(o) {
    const items = [];
    for (const i of o.imagePost?.images ?? []) {
      const all = (i?.imageURL?.urlList ?? []).filter(web);
      if (!all.length) return null;
      items.push({ kind: "image", ids: [], thumb: all[0], paths: [...new Set(all.map(path))], src: all[0] });
    }
    if (!items.length) {
      const v = o.video;
      const files = [];
      for (const r of Array.isArray(v?.bitrateInfo) ? v.bitrateInfo : []) {
        const a = r?.PlayAddr;
        const src = (a?.UrlList ?? []).find(web);
        if (src) files.push({ src, height: lines(a.Width, a.Height), common: /h264|avc/i.test(r.CodecType ?? ""), size: Number(a.DataSize) || 0 });
      }
      const common = !/265|hevc|bytevc|vp9|av1/i.test(v?.codecType ?? "");
      if (web(v?.playAddr)) files.push({ src: v.playAddr, height: lines(v.width, v.height), common, size: 0 });
      if (!files.length) return null;
      items.push({ kind: "video", ids: [number(o.id)].filter(Boolean), thumb: [v.cover, v.originCover, v.dynamicCover].find(web), seconds: Number(v.duration) || 0, paths: [...new Set(files.map((f) => path(f.src)))], files: best(files) });
    }
    return { id: number(o.id), code: "", by: words(o.author?.uniqueId ?? o.author), text: words(o.desc), at: Number(o.createTime) || 0, items };
  }

  /** All posts in some data. */
  function read(data) {
    const out = [];
    let steps = 0;
    const walk = (o, deep) => {
      if (!o || typeof o !== "object" || deep > 60 || out.length >= MOST || ++steps > 400_000) return;
      if (Array.isArray(o)) return void o.forEach((x) => walk(x, deep + 1));
      const first = o.carousel_media || o.image_versions2 || o.video_versions;
      const post = first ? versions(o) : o.imagePost || o.video?.bitrateInfo || o.video?.playAddr ? rates(o) : null;
      if (post?.id && post.items.length) out.push(post);
      for (const [k, v] of Object.entries(o)) {
        if (first && /^(carousel_media|image_versions2|video_versions)$/.test(k)) continue;
        if (v && typeof v === "object") walk(v, deep + 1);
      }
    };
    walk(data, 0);
    return out;
  }
  /** The same for text: one piece of data, or one in each line, with what guards it before. */
  function inText(text) {
    if (typeof text !== "string" || text.length > 12_000_000) return [];
    const parse = (t) => {
      const at = t.search(/[{[]/);
      try {
        return at < 0 ? null : JSON.parse(t.slice(at));
      } catch {
        return null;
      }
    };
    const whole = parse(text);
    return whole ? read(whole) : text.split("\n").slice(0, 300).flatMap((l) => read(parse(l)));
  }

  /**
   * Which one is seen? `sign`: { kind, urls, manifest, ids, seconds } of what is on the
   * screen; the first `ids` are the nearest around it. Only what is really the same
   * counts: there is no guessing between neighbours, as the wrong film is worse than
   * none. The number of a whole post says nothing about its parts.
   * Gives { post, n } or null.
   */
  function pick(posts, sign) {
    const ids = [...new Set((sign.ids ?? []).map(number).filter(Boolean))];
    const near = (p) => (ids.includes(p.id) ? ids.indexOf(p.id) : ids.length);
    const all = [...posts].sort((a, b) => near(a) - near(b) || b.items.length - a.items.length);
    const first = (fits) => {
      for (const post of all) {
        const n = post.items.findIndex((i) => i.kind === sign.kind && fits(i, post));
        if (n >= 0) return { post, n };
      }
      return null;
    };
    const seen = new Set((sign.urls ?? []).filter(web).map(path).filter((p) => p.length > 1));
    const list = plain(sign.manifest);
    let hit = first((i) => i.paths.some((p) => seen.has(p))) ?? (list ? first((i) => i.manifest === list) : null);
    if (sign.kind !== "video") return hit;
    // Pages use the same place again for the next film; the length tells.
    const long = (i) => !(i.seconds > 0 && sign.seconds > 0 && Math.abs(i.seconds - sign.seconds) > 2);
    for (const id of ids) hit ??= first((i, p) => i.ids.includes(id) && long(i) && (p.items.length === 1 || id !== p.id));
    return hit;
  }

  /**
   * Which posts belong to the open page? Sites load others early, for later. `page`:
   * { path, links }, links being all parts of the addresses that can be pressed there.
   * On the page of a person, that person's posts count, and what is linked.
   */
  function belong(posts, page) {
    const parts = new Set(page.path.split("/").map((p) => p.replace(/^@/, "").toLowerCase()).filter(Boolean));
    const here = posts.filter((p) => p.where === page.path);
    const own = (p) => p.by && parts.has(p.by.toLowerCase());
    // The page of one single post is about more than its own.
    const one = (p) => parts.has(p.id) || (p.code && page.path.split("/").includes(p.code));
    const linked = (p) => page.links.has(p.id) || (p.code && page.links.has(p.code));
    // "@name" is a person even before anything of theirs has come: until then, nothing.
    const person = (posts.some(own) || /\/@[^/]/.test(page.path)) && !posts.some(one);
    const wanted = person ? new Set(posts.filter(own)) : posts.some(one) ? new Set(posts.filter(one)) : new Set(here);
    return posts.filter((p) => wanted.has(p) || linked(p));
  }
  /** The largest picture of a srcset, or nothing. */
  function largest(set) {
    let top = null;
    for (const [, src, n] of (set ?? "").matchAll(/(\S*[^\s,])(?:\s+([\d.]+)[wx])?\s*(?:,|$)/g)) if (!top || Number(n ?? 1) > top.n) top = { src, n: Number(n ?? 1) };
    return top?.src;
  }

  /** "nasa - What does a star sound like (2)", without an ending for lists. */
  function name(post, n) {
    let text = post.text.replace(/[\p{Cc}\s]+/gu, " ").trim();
    const all = [...text];
    if (all.length > 80) text = all.slice(0, 80).join("").replace(/\s\S*$/, "");
    if (!text && post.at > 0) text = new Date(post.at * 1000).toISOString().slice(0, 10);
    const it = post.items[n];
    const many = post.items.length > 1 ? ` (${n + 1})` : "";
    const stem = ([post.by, text].filter(Boolean).join(" - ") || post.id) + many;
    if (it.kind === "video") return it.manifest ? stem : `${stem}.mp4`;
    const u = new URL(it.src);
    // A server may turn it into another kind than its name says.
    const end = /^dst-([a-z]+)/.exec(u.searchParams.get("stp") ?? "")?.[1] ?? /\.(\w{3,4})$/.exec(u.pathname)?.[1] ?? "jpg";
    // "jpegr" is a JPEG with more light in it; no program knows that ending.
    return `${stem}.${/^(jpe?gr?|jfif)$/i.test(end) ? "jpg" : end.toLowerCase()}`;
  }
  /** What to take if nobody chose: the largest that plays everywhere. */
  const usual = (item) => item.files?.find((f) => f.common) ?? item.files?.[0];

  return { read, inText, pick, belong, largest, name, usual, plain, path };
})();
