import { PLAYED, add, asker, judge, playsOnly, meant, nameOf, shown } from "./media.js";
import { ADDRESSES, linksIn, packageOf } from "./cnl.js";
import { siteOf, sort } from "./finder.js";
import "./playlist.js";
import { DEFAULTS, batches, cookieHeader, handOver, isWanted, linksOf, shieldFor, staysHere } from "./rules.js";
import { doomed, keyOf, keySet, mark, removal, wouldBeSent } from "./trace.js";
import { makesWait, nextStep, quiet } from "./way.js";

const HOST = "com.thrust.host";

// ---- answers to forms: remember where forms were sent, for five minutes
// The browser stops this worker after 30 quiet seconds, so it is written down.
const forms = new Map();
const remembered = chrome.storage.session.get({ forms: [] }).then((s) => {
  for (const [u, at] of s.forms) if (!forms.has(u)) forms.set(u, at);
});
const writeForms = () => chrome.storage.session.set({ forms: [...forms] });
const posted = (url) => {
  const t = forms.get(url);
  return t !== undefined && Date.now() - t < 5 * 60 * 1000;
};
chrome.webRequest.onBeforeRequest.addListener(
  (r) => {
    if (r.method === "GET") {
      if (forms.delete(r.url)) writeForms(); // asked for normally since then
      return;
    }
    if (forms.size > 200) forms.clear();
    forms.set(r.url, Date.now());
    writeForms();
  },
  { urls: ["http://*/*", "https://*/*"], types: ["main_frame", "sub_frame"] },
);

const settings = async () => ({ ...DEFAULTS, ...(await chrome.storage.local.get(DEFAULTS)) });

/** One question to Thrust. The open port also keeps this worker alive. */
let talking = 0;
function ask(message) {
  talking++;
  return new Promise((done, failed) => {
    const port = chrome.runtime.connectNative(HOST);
    // Thrust itself decides within 20 seconds; this is only for a hung one.
    const late = setTimeout(() => {
      port.disconnect();
      failed(new Error("no answer"));
    }, 60_000);
    port.onMessage.addListener((m) => {
      clearTimeout(late);
      port.disconnect();
      done(m);
    });
    port.onDisconnect.addListener(() => {
      clearTimeout(late);
      failed(new Error(chrome.runtime.lastError?.message ?? "closed"));
    });
    port.postMessage(message);
  }).finally(() => talking--);
}

async function offer(url, referrer, name) {
  const cookies = await chrome.cookies.getAll({ url }).catch(() => []);
  return {
    url,
    referrer: referrer ?? "",
    user_agent: navigator.userAgent,
    cookies: cookieHeader(cookies, url, referrer),
    name: name ?? "",
  };
}

const api = {
  ask,
  pause: (id) => chrome.downloads.pause(id),
  resume: (id) => chrome.downloads.resume(id),
  cancel: (id) => chrome.downloads.cancel(id),
  erase: (id) => chrome.downloads.erase({ id }),
  find: async (id) => (await chrome.downloads.search({ id }))[0],
};

const deciding = new Map(); // download -> Thrust's answer, still on its way
async function decide(item) {
  await remembered;
  if (staysHere(item, await settings(), posted)) return;
  const offers = await Promise.all(linksOf(item, posted).map((u) => offer(u, item.referrer)));
  await handOver(item, offers, api);
}
chrome.downloads.onCreated.addListener((item) => {
  const answer = decide(item).catch(() => {});
  deciding.set(item.id, answer);
  answer.then(() => deciding.delete(item.id));
});
// The browser's own "where to save" waits until then, so nobody is asked twice.
// Firefox does not have this one.
chrome.downloads.onDeterminingFilename?.addListener((item, suggest) => {
  const answer = deciding.get(item.id);
  if (!answer) return;
  answer.then(() => suggest());
  return true; // the name comes later
});

// ---- right click on a link
chrome.runtime.onInstalled.addListener(() => {
  chrome.contextMenus.create({
    id: "thrust",
    title: chrome.i18n.getMessage("menu"),
    contexts: ["link", "image", "video", "audio"],
    targetUrlPatterns: ["http://*/*", "https://*/*"],
  });
  chrome.contextMenus.create({
    id: "links",
    title: chrome.i18n.getMessage("menuLinks"),
    contexts: ["page", "selection"],
    documentUrlPatterns: ["http://*/*", "https://*/*"],
  });
  useShield(); // an update of the extension forgets them
  useButton();
  useWay();
});
chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  if (info.menuItemId === "links") return void scan(tab.id);
  const url = info.linkUrl ?? info.srcUrl;
  if (!url) return;
  const answer = await ask({ do: "add", ...(await offer(url, info.pageUrl)) }).catch(() => null);
  // Thrust could not get it: the browser, which is signed in, tries itself.
  if (answer?.answer !== "accepted") await chrome.downloads.download({ url });
});


// ---- all links of a page
async function scan(tabId) {
  const target = { tabId, allFrames: true };
  await chrome.scripting.executeScript({ target, files: ["collect.js"] });
  const all = await chrome.scripting.executeScript({
    target,
    func: () => globalThis.thrustCollect(document, document.baseURI, true),
  });
  const top = all.find((f) => f.frameId === 0)?.result;
  if (!top) throw new Error("no page");
  const page = { url: top.url, title: top.title };
  const items = all.flatMap((f) => f.result?.items ?? []).slice(0, 8000);
  return showList(page, items, (await chrome.tabs.get(tabId)).index);
}

/** Our own page with all the links, to choose from. */
async function showList(page, items, beside) {
  // The last few lists stay; they live in memory only.
  const old = Object.keys(await chrome.storage.session.get(null)).filter((k) => k.startsWith("scan-"));
  if (old.length > 4) await chrome.storage.session.remove(old);
  const id = crypto.randomUUID();
  await chrome.storage.session.set({ [`scan-${id}`]: { page, items } });
  return chrome.tabs.create({ url: chrome.runtime.getURL(`links.html#${id}`), ...(beside === undefined ? {} : { index: beside + 1 }) });
}

/** `page`: where they were chosen. Thrust shows them together under that name. */
async function sendAll(items, page) {
  const all = await Promise.all(items.map((i) => offer(i.url, i.referrer)));
  for (const o of all) o.group = String(page ?? "");
  return sendOffers(all);
}
async function sendOffers(offers) {
  let added = 0;
  for (const some of batches(offers)) {
    const a = await ask({ do: "add_many", items: some });
    if (a?.answer !== "added") throw new Error(a?.code ?? "refused");
    added += a.count;
  }
  return { added };
}

// ---- the ad shield: only on sites where it was switched on
const shielded = async () => (await chrome.storage.local.get({ shield: [] })).shield;

async function useShield() {
  const ids = ["shield", "shield-page"];
  await chrome.scripting.unregisterContentScripts({ ids }).catch(() => {});
  const matches = (await shielded()).flatMap((h) => [`*://${h}/*`, `*://*.${h}/*`]);
  if (!matches.length) return;
  const always = { matches, runAt: "document_start", allFrames: true, matchOriginAsFallback: true };
  await chrome.scripting.registerContentScripts([
    { ...always, id: "shield", js: ["shield.js"], world: "MAIN" },
    { ...always, id: "shield-page", js: ["boxes.js", "shield-page.js"] },
  ]);
}

async function setShield(host, on) {
  const all = new Set(await shielded());
  on ? all.add(host) : all.delete(host);
  await chrome.storage.local.set({ shield: [...all] });
  await useShield();
}

const wanted = new Map(); // tab -> the link somebody really clicked there
let counting = Promise.resolve();
async function caught(tabId) {
  const k = `caught-${tabId}`;
  // One after the other: several come at the same moment.
  counting = counting.then(async () => {
    const n = ((await chrome.storage.session.get({ [k]: 0 }))[k] ?? 0) + 1;
    await chrome.storage.session.set({ [k]: n });
  });
  await counting;
  await badge(tabId);
}

/** Videos of the page first, else the ads that were caught. */
async function badge(tabId) {
  const k = `caught-${tabId}`;
  const videos = shown(media.get(tabId) ?? []).length;
  const n = videos || (await chrome.storage.session.get({ [k]: 0 }))[k];
  await chrome.action.setBadgeBackgroundColor({ color: videos ? "#39ff88" : "#17803d", tabId }).catch(() => {});
  await chrome.action.setBadgeText({ text: n ? String(n) : "", tabId }).catch(() => {});
}

// ---- what plays in a page. The browser stops this worker now and then, so the
// lists are written down, in memory only.
const media = new Map(); // tab -> list
const recalled = chrome.storage.session.get({ media: [] }).then((s) => {
  for (const [t, l] of s.media) if (!media.has(t)) media.set(t, l);
});
const writeMedia = () => chrome.storage.session.set({ media: [...media] });

/** Requests of a worker of the page come without a tab. */
async function tabFor(r) {
  if (r.tabId >= 0) return r.tabId;
  if (!r.initiator) return -1;
  const tabs = await chrome.tabs.query({ url: `${r.initiator}/*` }).catch(() => []);
  return (tabs.find((t) => t.active) ?? tabs[0])?.id ?? -1;
}

chrome.webRequest.onResponseStarted.addListener(
  async (r) => {
    const found = judge(r);
    if (!found) return;
    const now = Date.now();
    await recalled;
    const tab = await tabFor(r);
    if (tab < 0) return;
    const list = media.get(tab) ?? [];
    if (!add(list, found, { frame: r.frameId, from: r.initiator ?? "" }, now)) return;
    media.set(tab, list);
    writeMedia();
    await badge(tab);
  },
  { urls: ["http://*/*", "https://*/*"], types: ["media", "xmlhttprequest", "other", "object"] },
  ["responseHeaders"],
);

async function forget(tab, before) {
  await recalled;
  const old = media.get(tab);
  if (!old) return;
  const left = old.filter((m) => m.at > before);
  left.length ? media.set(tab, left) : media.delete(tab);
  writeMedia();
  await badge(tab);
}
// A new page in this tab. A download leaves the page where it is.
chrome.webRequest.onResponseStarted.addListener(
  (r) => {
    const type = r.responseHeaders?.find((h) => h.name.toLowerCase() === "content-type")?.value ?? "";
    if (/html/.test(type)) forget(r.tabId, r.timeStamp);
  },
  { urls: ["http://*/*", "https://*/*"], types: ["main_frame"] },
  ["responseHeaders"],
);
// Some sites change the address without loading a new page.
chrome.tabs.onUpdated.addListener((tab, change) => {
  if (change.url) forget(tab, Date.now() - 4000);
});

/** What Thrust has to know about a video. `film`: what the page says about it. */
async function describe(m, tab, film) {
  const page = { title: tab.title, url: tab.url };
  // A stream can be asked for again later; a list from the page only once.
  const written = m?.kind !== "stream" && m?.kind !== "file" && film.manifest;
  if (!m && !written) return null;
  if (!written && m.kind !== "parts") return offer(m.url, asker(m, page), film.name || nameOf(m, page));
  // It has no link, so the page stands for it. No cookies: nobody asks the page.
  const key = film.id || Math.round((film.seconds ?? 0) * 1000);
  return {
    url: `${tab.url.split("#")[0]}#film-${encodeURIComponent(key)}`,
    referrer: page.url,
    user_agent: navigator.userAgent,
    name: film.name || nameOf({ kind: "parts" }, page),
    ...(written ? { manifest: film.manifest, files: film.files ?? [] } : { files: m.files }),
    seconds: film.seconds ?? 0,
  };
}
/** Which sizes does it have? An older Thrust does not know, and takes the best. */
/** The page said which one it is (posts.js), so nothing else that was loaded counts. */
const exactly = (film, frame) => (film.manifest || !/^https?:/.test(film.src ?? "") ? null : meant([], film.src, frame));
/** All videos and pictures of a post. They wait in the list, like links of a page. */
/** `few`: what cannot be had is left out; a post comes whole or not at all. */
/** Several go into one folder, named like the page or the post; Thrust numbers them there. */
async function grabAll(films, tab, from, few = false, now = 0) {
  const some = (Array.isArray(films) ? films : []).slice(0, 100);
  const all = await Promise.all(some.map((f) => describe(withAsker(exactly(f, 0), from), tab, f)));
  const offers = few ? all.filter(Boolean) : all;
  if (!offers.length || offers.includes(null)) return { say: "video_failed" };
  if (now || offers.length > 1) {
    const page = nameOf({ kind: "parts" }, { title: tab.title, url: tab.url, now: now || undefined });
    const name = (!now && some[0].name?.replace(/ \(\d+\)(\.\w+)?$/, "")) || page;
    for (const o of offers) o.folder = name;
  }
  const a = await sendOffers(offers).catch(() => null);
  if (!a) return { say: "video_missing" };
  return a.added ? { say: "post_added", n: a.added } : { say: "post_there" };
}
const withAsker = (one, from) => one && { from, ...one };
async function sizesOf(m, tab, film = {}) {
  if (m?.kind === "file") return [];
  const o = await describe(m, tab, film);
  const a = o && (await ask({ do: "sizes", ...o }).catch(() => null));
  return a?.answer === "sizes" ? a.all : [];
}
async function grab(m, tab, film = {}) {
  const o = await describe(m, tab, film);
  if (!o) return { say: "video_failed" };
  if (film.quality > 0) o.quality = film.quality;
  const a = await ask({ do: "add", ...o }).catch(() => null);
  if (!a) return { say: "video_missing" };
  const key = `video_${a.answer === "refused" ? a.code : a.answer}`;
  return { say: chrome.i18n.getMessage(key) ? key : "video_failed" };
}

/** What the page says about the video that people are watching there. */
const filmOf = (tab) => chrome.tabs.sendMessage(tab, { do: "film" }).catch(() => null);

/** The button on videos: scripts in every page, unless it is switched off. */
async function useButton() {
  const there = (await chrome.scripting.getRegisteredContentScripts()).map((s) => s.id);
  const ids = there.filter((i) => ["player", "player-list", "tap", "keep", "keep-page"].includes(i));
  if (ids.length) await chrome.scripting.unregisterContentScripts({ ids });
  if (!(await settings()).button) return;
  const played = PLAYED.flatMap((h) => [`*://${h}/*`, `*://*.${h}/*`]);
  const always = { allFrames: true, runAt: "document_start" };
  const everywhere = { ...always, matches: ["http://*/*", "https://*/*"] };
  await chrome.scripting.registerContentScripts([
    { ...everywhere, id: "player", js: ["lists.js", "posts.js", "player.js"], excludeMatches: played },
    { ...always, matches: played, id: "player-list", js: ["lists.js", "posts.js", "playlist.js", "player.js", "playlist-page.js"] },
    { ...everywhere, id: "tap", js: ["tap.js"], world: "MAIN", excludeMatches: played },
    { ...always, matches: played, id: "keep", js: ["keep.js"], world: "MAIN" },
    { ...always, matches: played, id: "keep-page", js: ["keep-page.js"] },
  ]);
}
// The browser should remember both scripts. Should it not, they come back.
chrome.runtime.onStartup.addListener(async () => {
  const there = (await chrome.scripting.getRegisteredContentScripts()).map((s) => s.id);
  if (!there.includes("player")) await useButton();
  if (!there.includes("shield")) await useShield();
  if (!there.includes("way-page")) await useWay();
});
chrome.storage.onChanged.addListener((c, where) => {
  if (where === "local" && c.button) useButton();
  if (where === "local" && c.wait) useWay();
});

// ---- the way through pages that make people wait, see way.js
// A walk belongs to one tab. It is written down, because the browser stops this
// worker now and then, but only in memory.
const walks = new Map();
const recalledWalks = chrome.storage.session.get({ walks: [] }).then((s) => {
  for (const [t, w] of s.walks) if (!walks.has(t)) walks.set(t, w);
});
const writeWalks = () => chrome.storage.session.set({ walks: [...walks] });
const LONGEST_WALK = 15 * 60_000;
const hostIn = (url) => {
  try {
    const u = new URL(url);
    return /^https?:$/.test(u.protocol) ? u.hostname : "";
  } catch {
    return "";
  }
};
const walkOf = (tab) => {
  const w = walks.get(tab);
  return w && Date.now() - w.since < LONGEST_WALK ? w : null;
};

// ---- leave no trace, see trace.js. What waiting pages and their ad companies put down on
// the way is taken up again at its end. In memory only, like the walks.
const traces = new Map(); // tab -> { before, seen, hosts, keep, led, over, rest }
const recalledTraces = chrome.storage.session.get({ traces: [] }).then((s) => {
  for (const [tab, t] of s.traces) {
    if (traces.has(tab)) continue;
    traces.set(tab, { ...t, before: new Set(t.before), seen: new Set(t.seen), keep: new Set(t.keep) });
    if (!t.over) watch(tab);
  }
});
let writing = 0;
function writeTraces() {
  clearTimeout(writing);
  const plain = ([tab, t]) => [tab, { ...t, before: [...t.before], seen: [...t.seen], keep: [...t.keep] }];
  writing = setTimeout(() => chrome.storage.session.set({ traces: [...traces].map(plain) }).catch(() => {}), 400);
}
const ears = new Map(); // tab -> what listens to its answers, and to nobody else's
function watch(tab) {
  if (ears.has(tab)) return;
  const early = []; // heard before what was there is written down
  const hear = (r) => {
    const t = traces.get(tab);
    if (!t) return void (early.length < 200 && early.push(r));
    for (const e of early.splice(0)) hear(e);
    for (const h of r.responseHeaders ?? []) {
      if (h.name.toLowerCase() !== "set-cookie") continue;
      for (const line of (h.value ?? "").split("\n")) {
        const key = keySet(line, r.url);
        if (key && t.seen.size < 3000) t.seen.add(key);
      }
    }
    writeTraces();
  };
  ears.set(tab, hear);
  chrome.webRequest.onHeadersReceived.addListener(hear, { urls: ["http://*/*", "https://*/*"], tabId: tab }, ["responseHeaders", "extraHeaders"]);
}
function unwatch(tab) {
  const hear = ears.get(tab);
  if (hear) chrome.webRequest.onHeadersReceived.removeListener(hear);
  ears.delete(tab);
}
const allCookies = () => chrome.cookies.getAll({ partitionKey: {} }).catch(() => []);

// Pages that were just asked for without any cookie.
const bare = new Map(); // tab -> address
chrome.webRequest.onSendHeaders.addListener(
  (r) => {
    const had = r.requestHeaders?.some((h) => h.name.toLowerCase() === "cookie");
    had || r.method !== "GET" ? bare.delete(r.tabId) : bare.set(r.tabId, r.url);
  },
  { urls: ["http://*/*", "https://*/*"], types: ["main_frame"] },
  ["requestHeaders", "extraHeaders"],
);

/** Write down what is there already. `led`: it has really begun. `there`: the cookies as
 *  they were looked up when the page was asked for, if it was that early. */
async function beginTrace(tab, led, there) {
  if (!(await settings()).trace) return;
  await recalledTraces;
  const old = traces.get(tab);
  if (old && !old.over) {
    old.led ||= led;
    return writeTraces();
  }
  const t = { before: new Set(), seen: new Set(), hosts: [], keep: new Set(), led, over: false, rest: [] };
  traces.set(tab, t);
  watch(tab);
  const rest = new Set(old?.rest ?? []);
  // All that is there now stays, also what this page has put down meanwhile: it could be
  // a sign-in. Only while we look, a fast server may be faster. A cookie that would have
  // been sent along with the question, and was not, has come after it.
  const all = await (there ?? allCookies());
  const url = there && bare.get(tab);
  for (const c of all) if (!rest.has(keyOf(c)) && !(url && wouldBeSent(c, url))) t.before.add(mark(keyOf(c)));
  writeTraces();
}
/** The way is over, or (gone) its tab is closed. Gives how many cookies were taken up. */
async function endTrace(tab, gone, keep = []) {
  await recalledTraces;
  const t = traces.get(tab);
  if (!t || (t.over && !gone)) return 0;
  unwatch(tab);
  if (gone || !t.led) traces.delete(tab);
  writeTraces();
  if (!t.led) return 0;
  const site = (url) => siteOf(hostIn(url ?? ""));
  const tabs = await chrome.tabs.query({}).catch(() => []);
  const now = tabs.find((x) => x.id === tab);
  // The site where the way has ended is what the person wanted.
  if (now && !t.over) for (const s of [site(now.url), ...keep.map(site)]) if (s && !t.hosts.some((h) => siteOf(h) === s)) t.keep.add(s);
  const open = new Set([...t.keep, ...tabs.filter((x) => x.id !== tab).map((x) => site(x.url))]);
  let all = await allCookies();
  if (t.over) all = all.filter((c) => t.rest.includes(keyOf(c)));
  const go = t.over ? all.filter((c) => !open.has(siteOf(c.domain.replace(/^\./, "")))) : doomed(all, t, open);
  // A page that is still there may need its own. They go when its tab is closed.
  const here = now && !gone ? site(now.url) : "";
  const later = go.filter((c) => here && siteOf(c.domain.replace(/^\./, "")) === here);
  t.over = true;
  t.rest = later.map(keyOf);
  t.before.clear();
  t.seen.clear();
  if (traces.has(tab)) writeTraces();
  const done = await Promise.all(go.filter((c) => !later.includes(c)).map((c) => chrome.cookies.remove(removal(c)).catch(() => null)));
  return done.filter(Boolean).length;
}

/** Sites that made somebody wait before. There, the walk begins by itself. */
const waitingSites = async () => {
  const all = (await chrome.storage.local.get({ way: [] })).way;
  known = new Set(all);
  return all;
};
let known = new Set(); // the same, for questions that cannot wait

/** Sites that froze while their clock was ours. There everything is waited for real. */
const gentleSites = async () => (await chrome.storage.local.get({ gentle: [] })).gentle;

// A page that we lead through says something every few seconds. One that falls silent
// is frozen: it would take a whole processor and more and more memory.
const SILENCE = 15_000;
const pulse = new Map(); // tab -> timer
function listen(tab, url) {
  clearTimeout(pulse.get(tab));
  pulse.set(tab, setTimeout(() => frozen(tab, url), SILENCE));
}
function deaf(tab) {
  clearTimeout(pulse.get(tab));
  pulse.delete(tab);
}
async function frozen(tab, url) {
  deaf(tab);
  if (!walkOf(tab)) return;
  const now = await chrome.tabs.get(tab).catch(() => null);
  // On its way to another page, or put to sleep by the browser.
  if (!now || now.discarded || now.frozen || now.status !== "complete" || now.url !== url) return;
  // The last word: a page that only waits answers at once.
  const alive = chrome.scripting.executeScript({ target: { tabId: tab }, func: () => true }).then(() => true, () => true);
  if (await Promise.race([alive, new Promise((r) => setTimeout(() => r(false), 4000))])) return;
  const all = new Set(await gentleSites());
  all.add(hostIn(url));
  await chrome.storage.local.set({ gentle: [...all].slice(-300) });
  await endWalk(tab, false);
  const trace = traces.get(tab);
  traces.delete(tab);
  unwatch(tab);
  // Such a tab cannot be loaded again, only closed. The page opens anew beside it.
  const anew = await chrome.tabs.create({ url, index: now.index + 1, active: now.active }).catch(() => null);
  await chrome.tabs.remove(tab).catch(() => {});
  if (!anew) return;
  if (trace) {
    traces.set(anew.id, trace);
    watch(anew.id);
  }
  await beginWalk(anew.id, url);
}

let registering = Promise.resolve();
/** Scripts for waiting pages, one after the other: the last word counts. */
function useWay() {
  registering = registering.then(async () => {
    const ids = ["way-page", "way-main", "way-guard", "way-shield"];
    const gentle = new Set((await gentleSites()).map((h) => `*://${h}/*`));
    const there = (await chrome.scripting.getRegisteredContentScripts({ ids })).map((s) => s.id);
    const hosts = new Set([...(await waitingSites()), ...[...walks.values()].flatMap((w) => w.hosts)]);
    const matches = [...hosts].map((h) => `*://${h}/*`);
    const want = [];
    if ((await settings()).wait || walks.size)
      want.push({ id: "way-page", js: ["collect.js", "way-page.js"], matches: ["http://*/*", "https://*/*"], runAt: "document_idle" });
    if (matches.length) {
      // The clock only in the page itself, the shield also in its frames, the empty ones too.
      const clocked = matches.filter((m) => !gentle.has(m));
      if (clocked.length) want.push({ id: "way-main", js: ["way-main.js"], matches: clocked, runAt: "document_start", world: "MAIN" });
      const everywhere = { matches, runAt: "document_start", allFrames: true, matchOriginAsFallback: true };
      want.push({ ...everywhere, id: "way-guard", js: ["shield.js"], world: "MAIN" });
      want.push({ ...everywhere, id: "way-shield", js: ["boxes.js", "shield-page.js"] });
    }
    const old = want.filter((w) => there.includes(w.id));
    const fresh = want.filter((w) => !there.includes(w.id));
    const gone = there.filter((id) => !want.some((w) => w.id === id));
    if (gone.length) await chrome.scripting.unregisterContentScripts({ ids: gone });
    if (old.length) await chrome.scripting.updateContentScripts(old);
    if (fresh.length) await chrome.scripting.registerContentScripts(fresh);
  }).catch(() => {});
  return registering;
}

/** The shield for a page that is already there. */
async function guardNow(tab) {
  const target = { tabId: tab, allFrames: true };
  await chrome.scripting.executeScript({ target, files: ["shield.js"], world: "MAIN" }).catch(() => {});
  await chrome.scripting.executeScript({ target, files: ["boxes.js", "shield-page.js"] }).catch(() => {});
}

/** Gives true if the page should be opened again, so that its scripts find ours. */
async function beginWalk(tab, url) {
  await remembered;
  const slow = posted(url) ? { [pageKey(url)]: true } : {};
  walks.set(tab, { since: Date.now(), steps: 0, idle: 0, pressed: {}, went: [], visits: {}, fresh: {}, slow, hosts: [hostIn(url)].filter(Boolean), waited: [] });
  writeWalks();
  await beginTrace(tab, true);
  await useWay();
  // A page that answered a form cannot simply be asked for again.
  if (!posted(url)) return true;
  await guardNow(tab);
  return false;
}
async function endWalk(tab, keep) {
  deaf(tab);
  const w = walks.get(tab);
  if (!w) return 0;
  const t = traces.get(tab);
  if (t && !t.over) t.hosts = [...new Set([...t.hosts, ...w.waited])];
  walks.delete(tab);
  writeWalks();
  const all = new Set(await waitingSites());
  for (const h of w.waited) all.add(h);
  await chrome.storage.local.set({ way: [...all].slice(-300) });
  await useWay();
  return keep === false ? 0 : endTrace(tab, false, keep);
}
// The next site of the walk gets its scripts while it is still on its way.
chrome.webRequest.onBeforeRequest.addListener(
  (r) => {
    const w = walkOf(r.tabId);
    const h = hostIn(r.url);
    if (!w) fromTheStart(r.tabId, h);
    if (!w || !h || w.hosts.includes(h)) return;
    w.hosts.push(h);
    writeWalks();
    useWay();
  },
  { urls: ["http://*/*", "https://*/*"], types: ["main_frame"] },
);

waitingSites();
/** Where it will begin by itself, what is there already is written down before the answer. */
async function fromTheStart(tab, host) {
  if (tab < 0) return;
  bare.delete(tab); // that was the page before
  // At once: a fast server has put down its first cookies a moment later.
  const there = known.has(host) ? allCookies() : undefined;
  if (there) watch(tab);
  await recalledTraces;
  const t = traces.get(tab);
  if ((await waitingSites()).includes(host)) return t && !t.over ? null : beginTrace(tab, false, there);
  if (t ? !t.led : ears.has(tab)) t ? endTrace(tab, true) : unwatch(tab); // it did not begin
}

const pageKey = (url) => url.split(/[?#]/)[0];
const bestFile = (see) => sort(see.links ?? [], { url: see.url, title: see.title }).find((l) => l.group === "files");
/** What way-page.js may ask. */
const ways = {
  async "way-hello"(m, tab, url) {
    const w = walkOf(tab);
    if (!w) return (await settings()).wait ? { walking: false } : null;
    listen(tab, url);
    const k = pageKey(url);
    const clocked = !(await gentleSites()).includes(hostIn(url));
    if (!clocked) w.slow[k] = true;
    // The site was faster than our script for it. Once more, if that does no harm.
    if (!m.there && clocked && !w.fresh[k] && !posted(url)) {
      w.fresh[k] = true;
      if (!w.hosts.includes(hostIn(url))) w.hosts.push(hostIn(url));
      writeWalks();
      await useWay();
      return { again: true };
    }
    w.visits[k] = (w.visits[k] ?? 0) + 1;
    w.idle = 0;
    w.raced = false;
    // The answer to a form cannot be opened again if the server finds us too fast, and
    // the person would have to solve the captcha before it once more. So no hurry there.
    if (w.visits[k] >= 4 || posted(url)) w.slow[k] = true;
    writeWalks();
    return { walking: true };
  },
  async "way-look"(m, tab, url) {
    if (!makesWait(m.see)) return { quiet: quiet(m.see) };
    if (!(await waitingSites()).includes(hostIn(url))) {
      // The ads do not wait until somebody has decided.
      offered.set(tab, hostIn(url));
      await guardNow(tab);
      return { offer: true };
    }
    await beginWalk(tab, url);
    return { begin: true };
  },
  async "way-begin"(m, tab, url) {
    return { again: await beginWalk(tab, url) };
  },
  async "way-next"(m, tab, url) {
    const w = walkOf(tab);
    if (!w) return null;
    const see = { ...m.see, url, posted: posted(url) };
    listen(tab, url);
    // Where somebody signs in, the cookies are theirs.
    if (see.person === "login") traces.get(tab)?.keep.add(siteOf(hostIn(url)));
    const step = nextStep(see, w);
    const k = pageKey(url);
    if ((see.counting || step.do === "press" || makesWait(see)) && !w.waited.includes(hostIn(url))) w.waited.push(hostIn(url));
    if (step.do === "wait") {
      w.idle = see.counting ? 0 : w.idle + 1;
      if (see.counting && !w.slow[k]) w.raced = true;
    } else if (step.do !== "ask" && step.do !== "scroll") {
      w.idle = 0;
      w.steps++;
    }
    if (step.do === "go") w.went.push(step.url);
    if (step.do === "press") w.pressed[step.key] = (w.pressed[step.key] ?? 0) + 1;
    if (step.do === "again") {
      w.slow[k] = true;
      if (posted(url)) step.do = "done";
    }
    writeWalks();
    if (step.do !== "done") return { ...step, step: w.steps + 1, slow: !!w.slow[k] };
    const file = step.why === "files" ? bestFile(see) : null;
    if (file) found.set(tab, { url: file.url, page: url, title: see.title });
    const cleaned = await endWalk(tab, file ? [file.url] : []);
    return { ...step, file: file?.name.slice(0, 60), cleaned };
  },
  async "way-take"(m, tab) {
    const f = found.get(tab);
    if (!f) return null;
    const a = await ask({ do: "add", ...(await offer(f.url, f.page)) }).catch(() => null);
    const key = !a ? "video_missing" : `video_${a.answer === "refused" ? a.code : a.answer}`;
    return { say: chrome.i18n.getMessage(key) ? key : "video_failed" };
  },
  async "way-end"(m, tab) {
    await endWalk(tab);
    return true;
  },
};
const found = new Map(); // tab -> the file at the end of its walk
const offered = new Map(); // tab -> the site where a walk was offered
async function onWay(way, m, from) {
  await recalledWalks;
  return from.frameId === 0 ? way(m, from.tab.id, from.url) : null;
}

// ---- links that a site hands to a download manager, see cnl.js
chrome.webRequest.onBeforeRequest.addListener(
  (r) => {
    const form = r.requestBody?.formData;
    if (r.method === "POST" && form) takeList(form, r).catch(() => {});
  },
  { urls: ADDRESSES },
  ["requestBody"],
);
async function takeList(form, r) {
  const links = await linksIn(form);
  if (!links.length) return;
  const tab = r.tabId >= 0 ? await chrome.tabs.get(r.tabId).catch(() => null) : null;
  const page = { url: tab?.url ?? r.initiator ?? "https://example.invalid/", title: packageOf(form, tab?.title) };
  await showList(page, links.map((url) => ({ url, how: "given", text: "" })), tab?.index);
}

// ---- films without any file: kept while they play, see keep.js
/** Somebody pressed the button. The page loads again, and may then speak to Thrust. */
async function orderKeep(m, from) {
  if (!(m.seconds > 0)) return { say: "video_live_stream" };
  if (!(await jobs.hello())) return { say: "video_missing" };
  // For this tab: the page opens once more in a frame of it, or in its own place.
  const order = { page: String(m.page), title: String(m.title ?? ""), name: String(m.name ?? ""), folder: String(m.folder ?? ""), at: Date.now() };
  await chrome.storage.session.set({ [`keep-${from.tab.id}`]: order });
  return { say: "keep_start" };
}

let keeping = 0; // films that are being kept right now
chrome.runtime.onConnect.addListener((port) => {
  if (port.name !== "keep" || !port.sender.tab) return;
  const { tab, url } = port.sender;
  let title = "";
  let one = null; // its name and folder, if it belongs to a playlist
  const id = crypto.randomUUID();
  const early = [];
  const expected = []; // what to do with the next answers of Thrust, in their order
  let host = null;
  let clock;
  let finished = false;
  let handed = false; // Thrust may have it already, only its answer is missing
  const end = (say) => {
    port.postMessage({ say });
    close();
  };
  /** Nobody needs the pieces any more, unless Thrust has taken the film. */
  function close() {
    clearInterval(clock);
    if (!host) return;
    const old = host;
    host = null;
    keeping--;
    if (finished || handed) return old.disconnect();
    old.postMessage({ do: "forget", id });
    expected.push(() => old.disconnect());
  }
  let written = 0;
  function go(m) {
    if (!host) return;
    if (m.part) {
      host.postMessage({ do: "keep", id, part: m.part, data: m.data });
      expected.push((a) => {
        if (a.answer !== "ok") return end(`video_${a.code}`);
        written += (m.data.length / 4) * 3;
        port.postMessage({ done: written });
      });
    } else if (m.whole) {
      const { seconds, picture, sound } = m.whole;
      const kept = { id, picture, sound };
      host.postMessage({ do: "check", ...kept, seconds });
      expected.push(async (a) => {
        if (a.answer === "missing") return port.postMessage({ again: a.at });
        if (a.answer !== "ok") return end(a.code === "protected" ? "video_protected" : "keep_failed");
        const page = { title: title || (await chrome.tabs.get(tab.id)).title, url };
        const place = new URL(url);
        place.searchParams.delete("t");
        place.hash = `film-${Math.round(seconds * 1000)}`;
        handed = true;
        const answer = await ask({
          do: "add",
          url: place.href,
          referrer: url,
          user_agent: navigator.userAgent,
          name: one?.name || nameOf({ kind: "parts" }, page),
          folder: one?.folder,
          seconds,
          kept,
        }).catch(() => null);
        finished = answer?.answer === "accepted";
        if (answer) handed = finished; // without an answer the pieces stay: Thrust tidies up what it does not need
        end(finished ? "video_accepted" : "keep_failed");
      });
    }
  }
  port.onMessage.addListener((m) => (host ? go(m) : early.push(m)));
  port.onDisconnect.addListener(close);
  (async () => {
    const k = `keep-${tab.id}`;
    const order = (await chrome.storage.session.get(k))[k];
    await chrome.storage.session.remove(k);
    if (!order || order.page !== url.split("#")[0] || Date.now() - order.at > 60_000) return port.disconnect();
    title = order.title;
    if (order.folder) one = order;
    keeping++;
    host = chrome.runtime.connectNative(HOST);
    host.onMessage.addListener((a) => expected.shift()?.(a));
    host.onDisconnect.addListener(() => host && end("video_missing"));
    // Pages that nobody looks at have slow clocks; this one is not a page.
    clock = setInterval(() => port.postMessage({}), 1000);
    early.forEach(go);
  })();
});

/** What a script inside a page may ask. */
async function fromPage(m, from) {
  await recalled;
  // The frame counts, not the tab: such players also sit inside other pages.
  if (playsOnly(from.url ?? "")) return m.do === "has" ? "played" : m.do === "keep" ? orderKeep(m, from) : m.do === "gallery" ? jobs.gallery({ tab: from.tab.id }) : null;
  const list = media.get(from.tab.id) ?? [];
  if (m.do === "all") return grabAll(m.all, from.tab, from.origin, m.some === true, Number(m.folder) || 0);
  if (m.do === "loaded") {
    const page = { title: from.tab.title, url: from.tab.url };
    const some = shown(list).filter((v) => (v.kind === "stream" || v.kind === "file") && !v.type.startsWith("audio/"));
    return some.map((v) => ({ url: v.url, name: nameOf(v, page) }));
  }
  const one = m.sure ? exactly(m, from.frameId) : meant(list, m.src, from.frameId);
  if (m.do === "has") return !!one;
  return (m.do === "sizes" ? sizesOf : grab)(withAsker(one, from.origin), from.tab, m);
}

chrome.tabs.onCreated.addListener(async (tab) => {
  const id = tab.openerTabId;
  if (!id) return;
  await recalledWalks;
  const from = await chrome.tabs.get(id).catch(() => null);
  if (!from?.url) return;
  const led = !!walkOf(id);
  const here = led || offered.get(id) === hostIn(from.url);
  if (!here && !shieldFor(from.url, await shielded())) return;
  // Its address, and the page's word about the click, may come a moment later.
  for (let i = 0; i < (led ? 4 : 12); i++) {
    const now = await chrome.tabs.get(tab.id).catch(() => null);
    if (!now) return; // closed already
    const url = now.pendingUrl || now.url || "";
    // While we lead, the site itself has no reason for a new tab either.
    if (isWanted(url, led ? "https://nobody.invalid/" : from.url, wanted.get(id), Date.now())) return;
    await new Promise((r) => setTimeout(r, 50));
  }
  await chrome.tabs.remove(tab.id).catch(() => {});
  if (led && tab.active) await chrome.tabs.update(id, { active: true }).catch(() => {});
  await caught(id);
});
chrome.tabs.onRemoved.addListener((id) => {
  wanted.delete(id);
  offered.delete(id);
  bare.delete(id);
  endWalk(id, false).then(() => endTrace(id, true)); // what it has learned stays
  chrome.storage.session.remove(`caught-${id}`);
  forget(id, Infinity);
});

// ---- questions from our own pages, and from the shield
const jobs = {
  hello: () =>
    ask({ do: "hello" }).then(
      () => true,
      () => false,
    ),
  scan: (m) =>
    scan(m.tab).then(
      () => true,
      () => false,
    ),
  send: (m) => sendAll(m.items, m.page).catch((e) => ({ error: String(e) })),
  shield: (m) => setShield(m.host, m.on).then(() => true),
  async videos(m) {
    await recalled;
    const tab = await chrome.tabs.get(m.tab);
    const page = { title: tab.title, url: tab.url };
    const film = await filmOf(m.tab);
    if (playsOnly(page.url)) return film?.seconds > 0 ? [{ kind: "played", url: page.url, save: nameOf({ kind: "parts" }, page)}] : [];
    // A post says itself what it is. The one that is seen now stays with its row, as
    // the page may go on to the next one while people read.
    if (film?.sure && film.name) {
      const { all = [], ...one } = film;
      const rows = [{ kind: "post", url: one.src || page.url, save: one.name, film: one }];
      if (all.length > 1) rows.push({ kind: "posts", url: page.url, save: chrome.i18n.getMessage("post_all", [String(all.length)]), film: { all } });
      return rows;
    }
    const all = shown(media.get(m.tab) ?? []);
    // The list of the page knows more than the parts that were seen.
    const some = film?.manifest ? all.filter((v) => v.kind === "stream" || v.kind === "file") : all;
    if (film?.manifest) some.unshift({ kind: "film", url: page.url, frame: 0, at: Date.now() });
    return some.map((v) => ({ ...v, save: nameOf(v, page) }));
  },
  async video(m) {
    if (m.kind === "played") return chrome.tabs.sendMessage(m.tab, { do: "keep", size: m.size });
    if (m.kind === "posts") return grabAll(m.film.all, await chrome.tabs.get(m.tab));
    if (m.kind === "post") {
      const film = m.src ? { ...m.film, src: m.src, manifest: undefined } : { ...m.film, quality: m.quality };
      return grab(exactly(film, 0), await chrome.tabs.get(m.tab), film);
    }
    await recalled;
    const one = shown(media.get(m.tab) ?? []).find((v) => v.url === m.url && v.kind === m.kind);
    const film = (await filmOf(m.tab)) ?? {};
    // A file of another size beside the one that plays.
    if (film.sizes?.some((s) => s.src && s.src === m.src)) return grab(meant([], m.src, 0), await chrome.tabs.get(m.tab), {});
    return grab(one, await chrome.tabs.get(m.tab), { ...film, quality: m.quality });
  },
  /** What there is to choose, before it starts. */
  async sizes(m) {
    if (m.kind === "posts") return [];
    if (m.kind === "post") return m.film.manifest ? sizesOf(null, await chrome.tabs.get(m.tab), m.film) : (m.film.sizes ?? []);
    await recalled;
    const film = (await filmOf(m.tab)) ?? {};
    if (m.kind === "played" || (m.kind === "file" && film.sizes?.some((s) => s.src === m.url))) return film.sizes ?? [];
    const one = shown(media.get(m.tab) ?? []).find((v) => v.url === m.url && v.kind === m.kind);
    return sizesOf(one, await chrome.tabs.get(m.tab), film);
  },
  /** All videos and pictures of a page, over the page itself. */
  async gallery(m) {
    const target = { tabId: m.tab };
    const { url } = await chrome.tabs.get(m.tab);
    if (playsOnly(url)) {
      const list = globalThis.thrustPlaylist.idOf(url);
      if (!list || !(await settings()).button) return false;
      const page = `${new URL(url).origin}/playlist?list=${list}#thrust-list`;
      const [ready] = await chrome.scripting.executeScript({ target, func: () => !!globalThis.thrustPage?.list?.id() });
      // From the video on to its list, in a tab of its own: that one stays as it is.
      if (ready?.result) await chrome.scripting.executeScript({ target, files: ["gallery.js"] });
      else await chrome.tabs.create({ url: page });
      return true;
    }
    const [there] = await chrome.scripting.executeScript({ target, func: () => !!globalThis.thrustPage });
    // The button is switched off, or the page was open before we came.
    if (!there?.result) await chrome.scripting.executeScript({ target, files: ["lists.js", "posts.js", "player.js"] });
    await chrome.scripting.executeScript({ target, files: ["gallery.js"] });
    return true;
  },
  /** "Jump to file", from the popup. */
  async jump(m) {
    const tab = await chrome.tabs.get(m.tab);
    await recalledWalks;
    const again = await beginWalk(tab.id, tab.url);
    if (again) await chrome.tabs.reload(tab.id);
    else {
      const there = await chrome.tabs.sendMessage(tab.id, { do: "way-walk" }, { frameId: 0 }).catch(() => null);
      if (!there) await chrome.scripting.executeScript({ target: { tabId: tab.id }, files: ["collect.js", "way-page.js"] });
    }
    return true;
  },
  /** The same for a link, in a new tab. */
  async walk(m) {
    const tab = await chrome.tabs.create({ url: "about:blank" });
    await recalledWalks;
    await beginWalk(tab.id, m.url);
    await chrome.tabs.update(tab.id, { url: m.url });
    return true;
  },
  async open(m) {
    await setShield(new URL(m.url).hostname, true);
    await chrome.tabs.create({ url: m.url });
  },
};
chrome.runtime.onMessage.addListener((m, from, reply) => {
  // Scripts inside a page may only say what they saw.
  if (from.tab && !from.url?.startsWith(chrome.runtime.getURL(""))) {
    if (m.do === "wanted") wanted.set(from.tab.id, { url: String(m.url), at: Date.now() });
    if (m.do === "popup") caught(from.tab.id);
    const way = ways[m.do];
    if (!way && !["has", "grab", "all", "loaded", "keep", "sizes", "gallery"].includes(m.do)) return;
    (way ? onWay(way, m, from) : fromPage(m, from)).then(reply, () => reply(null));
    return true;
  }
  if (!Object.hasOwn(jobs, m.do)) return;
  jobs[m.do](m).then(reply, () => reply(null));
  return true; // the answer comes later
});

// ---- a new version in the folder: take it, when nothing is going on
// While it runs, a browser does not look into the folder. When it starts it reads the
// new manifest, but goes on with the old worker from its store: so what the browser
// calls our version proves nothing, and this file knows its own.
// The same as in manifest.json, or it would start again and again (tested).
const VERSION = "0.9.13";
const newer = (a, b) => {
  const [x, y] = [a, b].map((v) => String(v).split(".").map(Number));
  for (let i = 0; i < 4; i++) if ((x[i] ?? 0) !== (y[i] ?? 0)) return (x[i] ?? 0) > (y[i] ?? 0);
  return false;
};
async function renew() {
  // Thrust writes the manifest last.
  const there = await fetch(chrome.runtime.getURL("manifest.json"), { cache: "no-store" })
    .then((r) => r.json())
    .catch(() => null);
  if (!there || !newer(there.version, VERSION)) return;
  // Starting again closes our own pages, and forgets what is on its way.
  const open = await chrome.runtime.getContexts({});
  if (talking || keeping || walks.size || open.some((c) => c.contextType !== "BACKGROUND")) return;
  // Should it not help, then not all the time.
  const { renewed } = await chrome.storage.local.get("renewed");
  if (renewed?.to === there.version && Date.now() - renewed.at < 3_600_000) return;
  await chrome.storage.local.set({ renewed: { to: there.version, at: Date.now() } });
  chrome.runtime.reload();
}
// The worker sleeps after 30 quiet seconds, and nearly everything wakes it up.
setTimeout(renew, 20_000);
