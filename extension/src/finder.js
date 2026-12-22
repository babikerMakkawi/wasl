// Which links of a page are the real downloads, which only pretend, and where
// wrapped links really lead. Pure thinking: no browser calls and no network, so
// it can be tested with plain Node (see finder.test.mjs).

const KINDS = {
  video: "mp4 mkv avi mov webm wmv flv m4v mpg mpeg ts",
  music: "mp3 flac wav ogg opus m4a aac wma",
  archive: "zip rar 7z tar gz xz bz2 zst tgz cab",
  program: "exe msi msix appx apk deb rpm dmg pkg appimage jar",
  disc: "iso img vhd vhdx vmdk bin",
  document: "pdf doc docx xls xlsx ppt pptx odt epub mobi azw3 cbz cbr djvu txt rtf csv srt ass vtt",
  torrent: "torrent",
  image: "jpg jpeg png gif webp bmp tif tiff heic avif psd",
};
const KIND = new Map(Object.entries(KINDS).flatMap(([k, v]) => v.split(" ").map((e) => [e, k])));

/** Companies that only serve ads. The other signs matter more than this list. */
const AD_SITES = new Set(
  (
    "doubleclick.net googlesyndication.com googleadservices.com adnxs.com taboola.com outbrain.com criteo.com " +
    "popads.net popcash.net propellerads.com adsterra.com exoclick.com trafficjunky.com mgid.com revcontent.com " +
    "adcash.com hilltopads.com clickadu.com onclickads.net juicyads.com zedo.com media.net adroll.com"
  ).split(" "),
);
const SHARE = /(^|[./])(facebook|twitter|x|linkedin|pinterest|reddit|t|telegram|whatsapp|tumblr|vk)\.(com|me|it)$/i;
const ACCOUNT = /(log|sign)[-_]?(in|out|up|off)|logout|register|oauth|password|unsubscribe|delete|remove/i;
const DOWNLOAD = /down\s?load|descargar|télécharger|herunterladen|baixar|скачать|ダウンロード|下载|تحميل|تنزيل/i;
const ONWARD = /continue|get\s?link|go to|proceed|next|skip|click here|متابعة|الرابط/i;
const SIZE = /\d+(?:[.,]\d+)?\s?(?:[KMGT]i?B|كيلوبايت|ميجابايت|جيجابايت)\b/i;

const parse = (s, base) => {
  try {
    return new URL(s, base);
  } catch {
    return null;
  }
};
const isWeb = (u) => u && (u.protocol === "http:" || u.protocol === "https:");

/** "cdn.a.co.uk" -> "a.co.uk": near enough to tell one owner from another. */
export function siteOf(host) {
  const p = host.toLowerCase().replace(/\.$/, "").split(".");
  if (p.at(-1) === "localhost" || /^\d+$/.test(p.at(-1))) return host.toLowerCase();
  const two = p.length > 2 && p.at(-1).length === 2 && p.at(-2).length <= 3;
  return p.slice(two ? -3 : -2).join(".");
}

/** "x.tar.gz" -> "gz"; only endings of files people download. */
export function endingOf(name) {
  const e = /\.([a-z0-9]{2,8})$/i.exec(name.trim())?.[1].toLowerCase();
  return e && KIND.has(e) ? e : null;
}

const lastOf = (u) => {
  const s = u.pathname.split("/").filter(Boolean).at(-1) ?? "";
  try {
    return decodeURIComponent(s);
  } catch {
    return s;
  }
};

// ------------------------------------------------------- wrapped addresses

const target = (s) => {
  if (/^magnet:\?xt=urn:btih:/i.test(s)) return s;
  const u = /^https?:\/\/[^\s/]+/i.test(s) ? parse(s) : null;
  return isWeb(u) && (u.hostname.includes(".") || u.hostname === "localhost") ? u.href : null;
};

const fromBase64 = (s) => {
  const t = s.replace(/-/g, "+").replace(/_/g, "/").replace(/\s/g, "+");
  if (t.length < 12 || !/^[A-Za-z0-9+/]+=*$/.test(t)) return null;
  try {
    return atob(t.replace(/=+$/, ""));
  } catch {
    return null;
  }
};
const fromHex = (s) =>
  s.length >= 20 && s.length % 2 === 0 && /^[0-9a-f]+$/i.test(s)
    ? s.replace(/../g, (h) => String.fromCharCode(parseInt(h, 16)))
    : null;
const flip = (s) => [...s].reverse().join("");

/** The address hidden in a text, however it was packed. */
export function hidden(s, deep = 0) {
  if (!s || s.length < 8 || s.length > 8000 || deep > 3) return null;
  const straight = target(s);
  if (straight) return straight;
  if (/%[0-9a-f]{2}/i.test(s)) {
    try {
      const t = decodeURIComponent(s);
      if (t !== s) return hidden(t, deep + 1);
    } catch {
      /* not that */
    }
  }
  for (const u of [fromBase64(s), fromHex(s), fromBase64(flip(s)), flip(s)]) {
    if (!u || /[^\x20-\x7e]/.test(u)) continue;
    const t = target(u) ?? (u !== flip(s) ? hidden(u, deep + 1) : null);
    if (t) return t;
  }
  return null;
}

/** Follow an address into the addresses it carries, without visiting any. */
export function unwrap(href) {
  let at = href;
  for (let i = 0; i < 5; i++) {
    const u = parse(at);
    // Share buttons and sign-in pages carry addresses too, but lead nowhere.
    if (!isWeb(u) || SHARE.test(u.hostname) || ACCOUNT.test(u.pathname)) break;
    if (endingOf(lastOf(u))) break; // it is a file already
    const parts = [...u.searchParams.values(), ...new URLSearchParams(u.hash.slice(1)).values()];
    parts.push(u.search.slice(1), u.hash.slice(1), lastOf(u));
    const next = parts.map((p) => hidden(p)).find((t) => t && t !== at);
    if (!next) break;
    at = next;
  }
  return at;
}

// ---------------------------------------------------------------- judging

const words = (s) => new Set(s.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter((w) => w.length > 2 && !DOWNLOAD.test(w)));

/**
 * One link of a page. `raw` comes from collect.js:
 * { url, text, how, download, near, ad, sponsored, overlay, frame }
 * Gives null for what is no link at all. `said`: the size the page claims.
 */
export function judge(raw, page) {
  const first = parse(raw.url, page.url);
  const isMagnet = /^magnet:\?xt=urn:btih:/i.test(raw.url);
  if (!isMagnet && !isWeb(first)) return null;
  const url = isMagnet ? raw.url : unwrap(first.href);
  const magnet = url.startsWith("magnet:");
  const u = parse(url);
  const here = parse(page.url);
  const text = (raw.text ?? "").replace(/\s+/g, " ").trim();
  const near = `${text} ${raw.near ?? ""}`;
  const last = magnet ? "" : lastOf(u);
  const inText = /[^\s/\\]+\.[a-z0-9]{2,8}(?=\s|$)/i.exec(text)?.[0] ?? "";
  const name =
    raw.download || (endingOf(last) && last) || (endingOf(inText) && inText) || (magnet && u.searchParams.get("dn")) || text || last || u.hostname;
  const ending = endingOf(raw.download ?? "") ?? endingOf(last) ?? (magnet ? "torrent" : null);
  const kind = magnet ? "torrent" : (KIND.get(ending) ?? "page");
  const foreign = !magnet && siteOf(u.hostname) !== siteOf(here.hostname);
  const why = [];
  let score = 0;
  const add = (n, reason) => {
    score += n;
    why.push(reason);
  };

  if (magnet) add(60, "magnet");
  else if (kind === "image") add(5, "picture");
  else if (ending) add(50, "file");
  if (raw.download) add(25, "marked");
  if (SIZE.test(near)) add(15, "size");
  if (endingOf(inText)) add(20, "named");
  if (!isMagnet && url !== first.href) add(10, "unwrapped");
  const says = DOWNLOAD.test(`${text} ${last}`);
  if (says) add(10, "says");
  else if (ONWARD.test(text)) add(5, "onward");
  const title = words(page.title ?? "");
  const common = [...words(`${text} ${last}`)].some((w) => title.has(w));
  if (common) add(10, "title");
  if (raw.how === "given") add(50, "given"); // the site calls it a download
  if (raw.how === "jump") add(30, "jump"); // the page itself goes there

  if (!magnet && (AD_SITES.has(siteOf(u.hostname)) || AD_SITES.has(siteOf(first?.hostname ?? "")))) add(-80, "adsite");
  if (raw.overlay) add(-90, "overlay");
  if (raw.frame && parse(raw.frame) && siteOf(parse(raw.frame).hostname) !== siteOf(here.hostname)) add(-60, "frame");
  if (raw.ad) add(-40, "adplace");
  if (raw.sponsored) add(-40, "sponsored");
  // "Download film" that is a program from somebody else: the classic trap.
  const own = endingOf(inText) === ending && inText === last;
  if (kind === "program" && foreign && !own && !words(page.title ?? "").has("software")) add(-75, "program");
  if (!ending && !magnet) {
    if (foreign && says && raw.how === "link" && url === first.href) add(-5, "elsewhere");
    if (SHARE.test(u.hostname) || ACCOUNT.test(u.pathname)) add(-60, "account");
    else if (!foreign && !says && raw.how !== "jump") add(-15, "menu");
    if (!foreign && u.pathname === here.pathname) add(-20, "same");
  }

  const ad = why.some((w) => ["adsite", "overlay", "frame", "adplace", "sponsored", "program"].includes(w));
  let group = "rest";
  if (ad && score < 45) group = "ads";
  else if (score >= 45) group = "files";
  else if (score >= 5 && kind !== "image") group = "maybe";
  else if (kind === "image") group = "images";
  return { url, first: isMagnet ? url : first.href, name: name.slice(0, 200), text: text.slice(0, 200), kind, group, score, why, said: SIZE.exec(near)?.[0] };
}

/** Everything on a page: judged, each address once, the best first. */
export function sort(raws, page) {
  const best = new Map();
  for (const r of raws) {
    const j = judge(r, page);
    if (!j) continue;
    const key = j.url.replace(/#.*$/, "");
    const old = best.get(key);
    if (!old || j.score > old.score) best.set(key, j);
  }
  // A host that only serves ad buttons is suspicious for all its links.
  const all = [...best.values()];
  const host = (j) => parse(j.first)?.hostname ?? "";
  const bad = new Set(all.filter((j) => j.group === "ads" && j.why.some((w) => w !== "adplace")).map(host));
  const good = new Set(all.filter((j) => j.group === "files").map((j) => parse(j.url)?.hostname ?? ""));
  for (const j of all)
    if (j.group === "maybe" && bad.has(host(j)) && !good.has(host(j)) && host(j) !== parse(page.url).hostname) {
      j.group = "ads";
      j.why.push("company");
    }
  return all.sort((a, b) => b.score - a.score);
}

/** A page stands in between: which of its links goes on? null: a person must look. */
export function onward(links) {
  const open = links.filter((l) => l.group === "files" || l.group === "maybe");
  if (open.length === 0) return null;
  const [a, b] = open;
  return !b || a.score - b.score >= 15 ? a : null;
}

/** Signs that a page wants a person: a captcha, or a sign-in. */
export function wantsPerson(html) {
  if (/g-recaptcha|h-captcha|hcaptcha\.com|cf-turnstile|challenges\.cloudflare|recaptcha\/api/i.test(html)) return "captcha";
  if (/<input[^>]+type=["']?password/i.test(html)) return "login";
  return null;
}
