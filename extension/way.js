// The way through pages that make people wait: countdowns, "continue" buttons, one
// site after another. Given what can be seen on a page, what comes next? Pure
// thinking, like finder.js (see way.test.mjs). No rules for single sites, no click on
// an ad, and a captcha or a sign-in is always left to the person.
import { siteOf, sort, unwrap } from "./finder.js";

/** Words on the button that leads out. */
const OUT =
  /\bget\s*(the\s*|your\s*)?link|\b(go|continue|proceed) to (the\s*|your\s*)?(link|site|page|destination|download)|\bopen (the\s*)?link|\bvisit link|down\s?load|(الحصول على|احصل على|فتح|افتح|انتقل إلى|الذهاب إلى|اذهب إلى) ?(ال)?رابط|تحميل|تنزيل/i;
/** Words on those in between. */
const ON =
  /\bcontinue\b|\bproceed\b|\bnext( step)?\b|\bskip\b|\bclick here\b|\bgenerate\b|\bunlock\b|\bstart\b|\bstep \d|متابعة|استمرار|أكمل|التالي|تخطي|اضغط هنا|انقر هنا/i;
/** The same words, meaning something else. */
const NOT =
  /cookie|accept|agree|subscri|notif|\ballow\b|sign|log\s?in|regist|comment|share|reply|search|read|article|post\b|\bpage \d|human|robot|captcha|app\b|install|extension|vpn|اشترك|تسجيل|قراءة|موافق|إشعار|تعليق|مشاركة|روبوت|إنسان|تثبيت/i;
const WAITS = /\bwait|\bloading|\bseconds?\b|\bsecs?\b|\b\d+\s*s\b|انتظر|ثانية|ثوان/i;

/** Somebody is asked to wait, and not only told how long something took. */
const ASKS = /please wait|\bwait(ing)?\b[^.]{0,20}\d|\b(in|after) \d+ (seconds?|secs?)\b|الرجاء الانتظار|يرجى الانتظار|انتظر[^.]{0,20}\d|(بعد|خلال) \d+ (ثانية|ثوان)/i;

/** "Your link is almost ready." */
const SOON = /link (is|will be) (almost |nearly )?(ready|generated|shown|available)|(الرابط|رابطك) (جاهز|سيظهر|قيد)/i;

/** The same from the names that the makers of such pages give to their buttons. */
const NAMED_OUT = /(get|got|go|show|final|generate)[-_]?(my|new|your|the)?[-_]?link/i;
const NAMED_ON = /^(start|begin|continue|next|verify|proceed|unlock)[-_]?(btn|button|link|step|timer)?\d*$|^(btn|button)[-_]?(start|continue|next|proceed)\d*$|^\w{2,4}(continue|safelink)/i;

/** A place with a name like that is the page's own, even between ads. */
const isAd = (b) => b.ad && !(!/^https?:/i.test(b.href ?? "") && (NAMED_OUT.test(b.name ?? "") || NAMED_ON.test(b.name ?? "")));
/** Button of an ad company, or one that cannot be pressed now. */
const fine = (b) => !isAd(b) && b.shown && !b.off && !WAITS.test(b.text);
const says = (b) => {
  const t = b.text.replace(/\s+/g, " ").trim();
  if (!t || t.length > 60 || NOT.test(t)) return 0;
  if (OUT.test(t)) return 2;
  // An arrow without words belongs to a gallery.
  const name = /\p{L}{2}/u.test(t) ? (b.name ?? "") : "";
  return NAMED_OUT.test(name) ? 2 : ON.test(t) || NAMED_ON.test(name) ? 1 : 0;
};
const local = (h) => /(^|\.)localhost$|\.local$|^(127|10|192\.168|169\.254|172\.(1[6-9]|2\d|3[01]))\.|^\[|^[^.]+$/.test(h);
const parse = (u, base) => {
  try {
    return new URL(u, base);
  } catch {
    return null;
  }
};
/** May we send the tab there? Not into the home network of somebody. */
function open(to, here) {
  const u = parse(to, here.href);
  return u && /^https?:$/.test(u.protocol) && (!local(u.hostname) || local(here.hostname)) ? u.href : null;
}

/**
 * Does this look like a page that makes people wait? `see` comes from way-page.js.
 * Both signs are needed: something counts down, and a button leads on.
 */
export function makesWait(see) {
  const leads = see.buttons.some((b) => !isAd(b) && says(b) > 0);
  // Programs in the browser are full of hidden buttons, and "2m 45s" stands anywhere. So a
  // hidden one counts only if it is named or begins like the way out, and the words only
  // if they ask somebody to wait.
  const out = (b) => !isAd(b) && (b.off || !b.shown) && says(b) === 2 && (NAMED_OUT.test(b.name ?? "") || OUT.exec(b.text.trim())?.index < 6);
  const named = see.buttons.some((b) => out(b) && NAMED_OUT.test(b.name ?? ""));
  const waits = see.counting || named || ASKS.test(see.words ?? "") || SOON.test(see.words ?? "");
  const holds = see.buttons.some((b) => !isAd(b) && b.text.length < 40 && WAITS.test(b.text));
  // A captcha that holds the way on, and nothing to fill in: no sign-up, no letter.
  if (see.person === "captcha" && see.buttons.some((b) => !isAd(b) && !b.asks && (b.off || !b.shown) && says(b) > 0)) return true;
  if (see.counting && (holds || SOON.test(see.words ?? ""))) return true;
  return (leads && see.counting) || (waits && see.buttons.some(out));
}

/**
 * see: { url, title, person, checked, posted, counting, scrolled, buttons, links, blocked, pictures }
 *   buttons: [{ i, text, name, href, ad, shown, off, asks }]    links: from collect.js, or none yet
 *     asks: its form wants something typed
 *   checked: there was a captcha on this page    posted: this page is the answer to a form
 *   blocked: [addresses of pop-ups that were stopped after our last presses]
 *   pictures: [addresses behind pictures without words that lead to other sites]
 * past: { steps, idle, pressed: { key: times }, went: [addresses], raced }
 *   raced: the countdown of this page was made to run faster
 * Gives { do, ... }: "ask" (a person is needed; i: the button that is the real one), "go" (url), "press" (i, key),
 * "scroll", "wait", "again" (slowly, the server has its own clock), "done" (why).
 */
export function nextStep(see, past) {
  const here = parse(see.url);
  if (!here) return { do: "done", why: "lost" };
  // One address behind several pictures, or behind a picture and a pop-up: an ad.
  const pictures = see.pictures ?? [];
  const bait = (u) => pictures.includes(u) && (pictures.indexOf(u) !== pictures.lastIndexOf(u) || !!see.blocked?.includes(u));
  const baited = (b) => !!b.href && bait(parse(b.href, here.href)?.href);
  if (see.person) {
    const real = see.buttons.filter((b) => !isAd(b) && b.shown && !b.asks && says(b) > 0 && !baited(b)).sort((a, b) => b.off - a.off || says(b) - says(a))[0];
    return { do: "ask", why: see.person, ...(see.person === "captcha" && real && { i: real.i }) };
  }
  if (past.steps >= 40) return { do: "done", why: "stuck" };
  const page = { url: see.url, title: see.title };
  const judged = see.links ? sort(see.links, page) : [];
  // There it is: something to download, on this very page.
  if (judged.some((l) => l.group === "files")) return { do: "done", why: "files" };

  // The address of the page carries the one it leads to. Not in the answer to a form:
  // there it is something the site told itself, often an ad.
  const inside = see.posted ? here.href : unwrap(here.href);
  if (inside !== here.href && !past.went.includes(inside)) {
    if (inside.startsWith("magnet:")) return { do: "done", why: "files" };
    const to = open(inside, here);
    if (to && siteOf(new URL(to).hostname) !== siteOf(here.hostname)) return { do: "go", url: to, why: "carried" };
  }

  const bad = new Set(judged.filter((l) => l.group === "ads").map((l) => l.first));
  const key = (b) => `${here.pathname} ${b.text.trim().slice(0, 40)}`;
  const tries = (b) => past.pressed[key(b)] ?? 0;
  const ready = see.buttons.filter((b) => fine(b) && says(b) > 0 && !bad.has(b.href) && !baited(b));
  // Beside a captcha, many buttons take the click of a person only. That is for them to
  // decide: one try, then the person presses.
  const most = see.checked ? 1 : 3;
  // A button without an address may get one later ("Skip ad"): that is no new try.
  const address = (b) => {
    const to = b.href ? parse(b.href, here.href) : null;
    const out = to && /^https?:$/.test(to.protocol) && to.href.split("#")[0] !== here.href.split("#")[0];
    return out && !past.went.includes(to.href) ? to.href : null;
  };
  const best = ready.filter((b) => tries(b) < most || address(b)).sort((a, b) => says(b) - says(a) || tries(a) - tries(b) || b.i - a.i)[0];
  // Pressed twice, and both times the same address wanted to open elsewhere: ads
  // change, or stand behind the pictures of the page too.
  const last = see.blocked?.at(-1);
  if (last && see.blocked.filter((u) => u === last).length > 1 && !past.went.includes(last) && !bait(last)) {
    const to = open(last, here);
    if (to && !bad.has(to)) return { do: "go", url: to, why: "window" };
  }
  if (best) {
    const to = address(best);
    const url = to && open(to, here);
    if (url) return { do: "go", url: unwrapped(url, here), why: "link" };
    return { do: "press", i: best.i, key: key(best) };
  }
  if (ready.length) return { do: "ask", why: "press", i: ready.sort((a, b) => says(b) - says(a) || b.i - a.i)[0].i };

  // "This page moves on in 5 seconds." The address can also be that of an ad in some
  // script, so it is only taken when the page itself does nothing for a while.
  const jumps = judged.filter((l) => l.why.includes("jump") && l.group !== "ads" && !past.went.includes(l.url));
  if (jumps.length === 1 && !see.counting && past.idle >= 6) {
    const to = open(jumps[0].url, here);
    if (to && to.split("#")[0] !== here.href.split("#")[0]) return { do: "go", url: to, why: "jump" };
  }
  const holds = (b) => b.text.length < 40 && WAITS.test(b.text);
  const later = see.buttons.some((b) => !isAd(b) && ((says(b) > 0 && !fine(b)) || holds(b)));
  if (!see.scrolled && !see.checked) return { do: "scroll" };
  if (past.raced && !see.counting && past.idle >= 9) return { do: "again" };
  if (see.counting || (later && past.idle < 90)) return { do: "wait" };
  if (later) return { do: "done", why: "stuck" };
  return past.idle < 10 ? { do: "wait" } : { do: "done", why: "nothing" };
}

/** Nothing here that leads on or counts: no need to look again. */
export function quiet(see) {
  return !see.counting && !WAITS.test(see.words ?? "") && !see.buttons.some((b) => says(b) > 0);
}

/** Steps that only pass an address on can be left out. */
function unwrapped(url, here) {
  const to = unwrap(url);
  return to !== url && !to.startsWith("magnet:") ? (open(to, here) ?? url) : url;
}
