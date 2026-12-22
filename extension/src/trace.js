// "Leave no trace": which cookies may go after somebody was led through waiting pages.
// Pure thinking, like way.js (see trace.test.mjs). When in doubt a cookie stays: losing a
// sign-in is worse than keeping a cookie of an ad company.
import { siteOf } from "./finder.js";

const bare = (domain) => String(domain).replace(/^\./, "").toLowerCase();
/** A cookie is the same one if these three are. */
export const keyOf = (c) => `${c.name}|${bare(c.domain)}|${c.path || "/"}`;

/** Only a number is kept of the cookies that were there before, not their names. */
export function mark(key) {
  let h = 0x811c9dc5;
  for (let i = 0; i < key.length; i++) h = Math.imul(h ^ key.charCodeAt(i), 0x01000193) >>> 0;
  return h;
}

/** The key of what a "Set-Cookie" line from this address makes, or null. */
export function keySet(line, url) {
  const [pair, ...rest] = String(line).split(";");
  const at = pair.indexOf("=");
  const name = (at < 0 ? "" : pair.slice(0, at)).trim();
  let from;
  try {
    from = new URL(url);
  } catch {
    return null;
  }
  const has = (n) => {
    const a = rest.map((r) => r.trim()).findLast((r) => r.toLowerCase().startsWith(`${n}=`));
    return a ? a.slice(n.length + 1).trim() : "";
  };
  const path = has("path");
  const own = from.pathname.slice(0, from.pathname.lastIndexOf("/")) || "/";
  return name ? keyOf({ name, domain: has("domain") || from.hostname, path: path.startsWith("/") ? path : own }) : null;
}

/** Does a page of this host get and make such a cookie? */
export function belongs(cookie, host) {
  const d = bare(cookie.domain);
  return d === host || host.endsWith(`.${d}`);
}

/**
 * Would a browser surely send this cookie when it asks for this page, wherever the person
 * comes from? Not for strict ones: they are held back from links of other sites.
 */
export function wouldBeSent(c, url) {
  const u = new URL(url);
  const path = c.path || "/";
  const at = path.endsWith("/") ? u.pathname.startsWith(path) : `${u.pathname}/`.startsWith(`${path}/`);
  const host = c.hostOnly ? bare(c.domain) === u.hostname : belongs(c, u.hostname);
  return host && at && !c.partitionKey && c.sameSite !== "strict" && (!c.secure || u.protocol === "https:");
}

/**
 * Which of all cookies go?
 * trace: { before: Set of marks, seen: Set of keys, hosts: [the pages that were walked] }
 *   before: what was there when it began    seen: what servers have set in that tab
 * keep: sites that are none of our business: where the way has ended, where somebody has
 *   signed in, and what is open in other tabs.
 */
export function doomed(cookies, trace, keep) {
  return cookies.filter((c) => {
    const key = keyOf(c);
    if (trace.before.has(mark(key)) || keep.has(siteOf(bare(c.domain)))) return false;
    // Pages set cookies by script too, and those of the walked pages are known for that.
    return trace.seen.has(key) || trace.hosts.some((h) => belongs(c, h));
  });
}

/** How to ask the browser to remove it. */
export const removal = (c) => ({
  url: `${c.secure ? "https" : "http"}://${bare(c.domain)}${c.path || "/"}`,
  name: c.name,
  storeId: c.storeId,
  ...(c.partitionKey && { partitionKey: c.partitionKey }),
});
