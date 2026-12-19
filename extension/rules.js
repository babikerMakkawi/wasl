// Which downloads may go to Thrust, and how they are handed over without ever
// being lost or downloaded twice. No browser calls are made directly, so this
// file can be tested with plain Node (see test.mjs).
import { siteOf } from "./finder.js";

export const DEFAULTS = { on: true, minSize: 1024 * 1024, button: true, wait: true, trace: true };

/** Why a download stays in the browser, or null if Thrust may have it. */
export function staysHere(item, settings, posted) {
  if (!settings.on) return "off";
  const url = item.finalUrl || item.url || "";
  // blob:, data: and file: exist only inside the browser.
  if (!/^https?:\/\//i.test(url)) return "not a web link";
  if (item.incognito) return "private window";
  if (item.byExtensionId) return "another extension";
  if (item.state && item.state !== "in_progress") return "already over";
  // Asking again for the answer to a form would send the form again.
  if (posted(url)) return "answer to a form";
  // Chrome found something wrong with it; its warning must stay in the way.
  if (item.danger && !["safe", "accepted", "file"].includes(item.danger)) return "dangerous";
  const size = item.totalBytes > 0 ? item.totalBytes : item.fileSize;
  // The list of a streamed video is small; the video is not.
  const list = /mpegurl/i.test(item.mime ?? "") || /\.m3u8$/i.test(new URL(url).pathname);
  if (!list && size > 0 && size < settings.minSize) return "small";
  return null;
}

/** The links to try: the one clicked first, because it can hand out a fresh
 *  address later, then the place it led to. */
export function linksOf(item, posted) {
  const all = [item.url, item.finalUrl].filter((u) => u && /^https?:\/\//i.test(u) && !posted(u));
  return [...new Set(all)];
}

// Here everybody has a site of their own under one name.
const SHARED = /^(github|gitlab|codeberg|web|pages|vercel|netlify|herokuapp|blogspot|wordpress|weebly|wixsite|neocities|glitch|onrender|firebaseapp|workers|cloudfront|amazonaws|azurewebsites|myshopify|tumblr|surge)\.[a-z]+$/;
/** Is a page of `from` at home at `url`, as a browser sees it? When in doubt: no. */
function sameSite(url, from) {
  const [a, b] = [hostOf(url), hostOf(from)];
  if (!a || !b || url.split(":")[0].toLowerCase() !== from.split(":")[0].toLowerCase()) return false;
  return a === b || (siteOf(a) === siteOf(b) && !SHARED.test(siteOf(a)));
}

/** Cookies as a header, for a download that began on the page `from`. Those bound to
 *  another top-level site are not sent, and neither are strict ones unless the page is of
 *  the same site: a browser holds them back too. If the site then says no, the browser goes
 *  on with its own download. */
export function cookieHeader(cookies, url, from) {
  const own = sameSite(url, from ?? "");
  return cookies
    .filter((c) => !c.partitionKey && (own || c.sameSite !== "strict"))
    .map((c) => `${c.name}=${c.value}`)
    .join("; ");
}

/**
 * Hand one download over.
 *  1. Pause it in the browser, so it cannot finish meanwhile.
 *  2. Thrust asks the site. It says "accepted" only when the file really comes.
 *  3. Only then is the browser's own download cancelled.
 * Whatever goes wrong, the browser continues its own.
 *
 * `api`: { pause, resume, cancel, erase, find, ask } - all return promises.
 * Returns true if Thrust has it now.
 */
export async function handOver(item, offers, api) {
  try {
    await api.pause(item.id);
  } catch {
    return false; // it finished or failed in the meantime
  }
  let accepted = false;
  for (const offer of offers) {
    try {
      const a = await api.ask({ do: "add", ...offer });
      accepted = a?.answer === "accepted";
    } catch {
      break; // Thrust cannot be reached at all
    }
    if (accepted) break;
  }
  if (!accepted) {
    await api.resume(item.id).catch(() => {});
    return false;
  }
  await api.cancel(item.id).catch(() => {});
  const now = await api.find(item.id).catch(() => null);
  // Only a cancelled entry leaves the browser's list, never a finished file.
  if (now && now.state === "interrupted") await api.erase(item.id).catch(() => {});
  return true;
}

/** Many links go in several messages: a message to Thrust has a longest size. */
export function batches(offers, most = 150_000) {
  const out = [];
  let size = Infinity;
  for (const o of offers) {
    const n = new TextEncoder().encode(JSON.stringify(o)).length;
    if (size + n > most) {
      out.push([]);
      size = 0;
    }
    out.at(-1).push(o);
    size += n;
  }
  return out;
}

const hostOf = (url) => {
  try {
    return new URL(url).hostname;
  } catch {
    return "";
  }
};

/** The entry that switches the ad shield on for this page, if there is one. */
export function shieldFor(url, hosts) {
  const h = hostOf(url);
  return hosts.find((s) => h === s || h.endsWith(`.${s}`)) ?? null;
}

/**
 * A new tab on a shielded site: did somebody want it? Yes if it is the link that
 * was really clicked a moment ago, or stays on the same site.
 */
export function isWanted(url, from, click, now) {
  if (!/^https?:/.test(url) && url !== "" && url !== "about:blank") return true; // settings, extensions
  if (url && hostOf(url) === hostOf(from)) return true;
  return !!click && click.url === url && now - click.at < 10_000;
}
