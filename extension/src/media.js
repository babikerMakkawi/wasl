// What plays in a page, judged by what the page loads. No browser calls here, so
// this file can be tested with plain Node (see media.test.mjs).

/**
 * No file to fetch here: the video comes only into the player. What it gets can be
 * kept while it plays (keep.js). The last one is our own page for tests.
 */
export const PLAYED = ["youtube.com", "youtu.be", "youtube-nocookie.com", "googlevideo.com", "played.localhost"];

const hostOf = (u) => {
  try {
    return new URL(u).hostname;
  } catch {
    return "";
  }
};
export const playsOnly = (u) => PLAYED.some((h) => hostOf(u) === h || hostOf(u).endsWith(`.${h}`));

const SMALLEST = 200 * 1024;
const MEDIA = /^(mp4|m4v|mkv|webm|mov|avi|flv|wmv|mpg|mpeg|ogv|3gp|mp3|m4a|aac|ogg|oga|opus|flac|wav|wma)$/;
// Pieces of a stream are never offered one by one.
const PIECE = /^(ts|m4s|m2ts|cmfv|cmfa|cmft|m4f|vtt|webvtt|key|init)$/;
const PIECE_TYPE = /^(video\/(mp2t|iso\.segment)|audio\/iso\.segment)$/;

const ending = (u) => {
  const name = new URL(u).pathname.split("/").pop();
  const at = name.lastIndexOf(".");
  return at > 0 ? name.slice(at + 1).toLowerCase() : "";
};

const header = (r, name) => r.responseHeaders?.find((h) => h.name.toLowerCase() === name)?.value ?? "";

/** The name a server gives a file, if it does. */
function given(r) {
  const v = header(r, "content-disposition");
  const star = /filename\*\s*=\s*(?:utf-8|iso-8859-1)''([^;]+)/i.exec(v);
  if (star) {
    try {
      return decodeURIComponent(star[1].trim());
    } catch {
      /* then the plain one */
    }
  }
  return /filename\s*=\s*"?([^";]+)"?/i.exec(v)?.[1].trim() ?? "";
}

/**
 * Is this answer something to watch or to hear? Gives null, or
 * { kind: "stream" | "file" | "dash", url, type, size, name, part }.
 * `part`: a script fetched it, so it may be only the picture or only the sound.
 */
export function judge(r) {
  if (r.method !== "GET" || r.statusCode < 200 || r.statusCode > 206) return null;
  if (!/^https?:/.test(r.url) || playsOnly(r.url) || playsOnly(r.initiator ?? "")) return null;
  const type = header(r, "content-type").split(";")[0].trim().toLowerCase();
  const end = ending(r.url);
  const one = { url: r.url, type, size: -1, name: "", part: false };
  if (/mpegurl/.test(type) || end === "m3u8") return { ...one, kind: "stream" };
  if (type === "application/dash+xml" || end === "mpd") return { ...one, kind: "dash" };
  if (PIECE.test(end) || PIECE_TYPE.test(type)) return null;
  const typed = /^(video|audio)\//.test(type);
  const named = MEDIA.test(end) && (type === "" || /octet-stream|binary/.test(type));
  if (!typed && !named && r.type !== "media") return null;
  if (/^(text|image)\//.test(type)) return null;
  const whole = entire(r.url);
  const total = /\/(\d+)\s*$/.exec(header(r, "content-range"))?.[1];
  const length = r.statusCode === 206 ? total : header(r, "content-length");
  const part = r.type !== "media";
  // Of a part nobody knows the size of the whole.
  const size = length && whole === r.url ? Number(length) : -1;
  if (!part && size >= 0 && size < SMALLEST) return null;
  return { ...one, url: whole, kind: "file", size, name: given(r), part };
}

/** Some players ask for parts of a file in its address. This is all of it. */
export function entire(u) {
  const a = new URL(u);
  if (!a.searchParams.has("bytestart") && !a.searchParams.has("byteend")) return u;
  a.searchParams.delete("bytestart");
  a.searchParams.delete("byteend");
  return a.href;
}

/** Players ask for the same file many times, for other parts of it. */
const same = (u) => {
  const a = new URL(u);
  a.hash = "";
  for (const k of ["range", "bytestart", "byteend", "start", "end", "rn", "rbuf", "_"]) a.searchParams.delete(k);
  return a.href;
};

/** A stream within this time of another one in the same frame belongs to it. */
const TOGETHER = 8_000;
const MOST = 60;

/**
 * Put something new into the list of a tab. Gives true if the list changed.
 * The first list a player loads names the others: sizes, sound, subtitles.
 */
export function add(list, found, where, now) {
  const key = same(found.url);
  const before = list.find((m) => same(m.url) === key);
  if (before) {
    before.at = now;
    if (found.size > before.size) before.size = found.size;
    return false;
  }
  if (found.kind === "stream") {
    const parent = list.find((m) => m.kind === "stream" && m.frame === where.frame && now - m.last < TOGETHER);
    if (parent) {
      parent.last = now;
      return false;
    }
  }
  // Beside a stream, what a script fetches are its pieces.
  const streams = list.some((m) => m.kind !== "file" && m.frame === where.frame);
  if (found.part && streams) return false;
  if (found.kind !== "file") {
    const pieces = (m) => m.part && m.frame === where.frame;
    for (let i = list.length; i--; ) if (pieces(list[i])) list.splice(i, 1);
  }
  list.push({ ...found, ...where, at: now, last: now });
  if (list.length > MOST) list.shift();
  return true;
}

/**
 * What to show: newest first, and what cannot be used at the end. Loose parts of a
 * player are one entry; Thrust finds out which of them belong together.
 */
export function shown(list) {
  const worth = { stream: 3, file: 2, parts: 1, dash: 0 };
  const out = list.filter((m) => !m.part);
  for (const frame of new Set(list.filter((m) => m.part).map((m) => m.frame))) {
    const parts = list.filter((m) => m.part && m.frame === frame).sort((a, b) => a.at - b.at);
    const last = parts.at(-1);
    out.push({ ...last, kind: "parts", part: false, size: -1, name: "", files: parts.map((p) => p.url) });
  }
  return out.sort((a, b) => worth[b.kind] - worth[a.kind] || b.at - a.at);
}

/** What the button on a video means: the file it plays, or its stream. */
export function meant(list, src, frame) {
  const usable = shown(list);
  if (/^https?:/.test(src ?? "")) {
    const exact = usable.find((m) => same(m.url) === same(src));
    return exact ?? { kind: "file", url: src, type: "", size: -1, name: "", part: false, frame };
  }
  return usable.find((m) => m.frame === frame) ?? usable[0] ?? null;
}

/** "(3) Old Film - FilmSite" -> "Old Film" */
export function title(text, host) {
  let t = (text ?? "").replace(/\s+/g, " ").replace(/^\(\d+\+?\)\s*/, "").trim();
  const plain = (s) => s.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");
  const site = plain((host ?? "").replace(/^www\./, "").split(".").slice(0, -1).join(""));
  const cut = /^(.*\S)\s*[|\-–—·•:»]\s*([^|\-–—·•:»]+)$/u.exec(t);
  if (cut && site && (site.includes(plain(cut[2])) || plain(cut[2]).includes(site))) t = cut[1];
  return t.slice(0, 150).trim();
}

const EMPTY = /^(index|master|playlist|manifest|video|videoplayback|media|file|stream|play|download|source|output|default|\d+p?|[0-9a-f-]{16,})$/i;

/** The name to save under, without an ending for streams. */
export function nameOf(m, page) {
  const host = hostOf(page.url);
  let name = title(page.title, host) || host;
  // "Facebook" is the name of the site, not of the film.
  const plain = name.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");
  if (host.split(".").includes(plain)) name += ` ${new Date(page.now ?? Date.now()).toISOString().slice(0, 16).replace("T", " ").replace(":", ".")}`;
  if (m.kind !== "file") return name;
  if (m.name) return m.name;
  let own = new URL(m.url).pathname.split("/").pop();
  try {
    own = decodeURIComponent(own).split("/").pop();
  } catch {
    /* as it is */
  }
  const end = ending(m.url);
  const stem = end ? own.slice(0, -end.length - 1) : own;
  if (stem && !EMPTY.test(stem)) return own;
  return MEDIA.test(end) ? `${name}.${end}` : name;
}

/** The site whose player asked, as browsers tell it to other sites. */
export const asker = (m, page) => (m.from && m.from !== new URL(page.url).origin ? `${m.from}/` : page.url);
