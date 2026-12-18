import { NOT_HERE, add, asker, judge, leftAlone, meant, nameOf, shown } from "./media.js";
import { DEFAULTS, batches, cookieHeader, handOver, isWanted, linksOf, shieldFor, staysHere } from "./rules.js";

const HOST = "com.wasl.host";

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

/** One question to Wasl. The open port also keeps this worker alive. */
function ask(message) {
  return new Promise((done, failed) => {
    const port = chrome.runtime.connectNative(HOST);
    // Wasl itself decides within 20 seconds; this is only for a hung one.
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
  });
}

async function offer(url, referrer, name) {
  const cookies = await chrome.cookies.getAll({ url }).catch(() => []);
  return {
    url,
    referrer: referrer ?? "",
    user_agent: navigator.userAgent,
    cookies: cookieHeader(cookies),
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

const deciding = new Map(); // download -> Wasl's answer, still on its way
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
    id: "wasl",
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
});
chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  if (info.menuItemId === "links") return void scan(tab.id);
  const url = info.linkUrl ?? info.srcUrl;
  if (!url) return;
  const answer = await ask({ do: "add", ...(await offer(url, info.pageUrl)) }).catch(() => null);
  // Wasl could not get it: the browser, which is signed in, tries itself.
  if (answer?.answer !== "accepted") await chrome.downloads.download({ url });
});


// ---- all links of a page
async function scan(tabId) {
  const target = { tabId, allFrames: true };
  await chrome.scripting.executeScript({ target, files: ["collect.js"] });
  const all = await chrome.scripting.executeScript({
    target,
    func: () => globalThis.waslCollect(document, document.baseURI, true),
  });
  const top = all.find((f) => f.frameId === 0)?.result;
  if (!top) throw new Error("no page");
  const page = { url: top.url, title: top.title };
  const items = all.flatMap((f) => f.result?.items ?? []).slice(0, 8000);
  // The last few lists stay; they live in memory only.
  const old = Object.keys(await chrome.storage.session.get(null)).filter((k) => k.startsWith("scan-"));
  if (old.length > 4) await chrome.storage.session.remove(old);
  const id = crypto.randomUUID();
  await chrome.storage.session.set({ [`scan-${id}`]: { page, items } });
  const tab = await chrome.tabs.get(tabId);
  return chrome.tabs.create({ url: chrome.runtime.getURL(`links.html#${id}`), index: tab.index + 1 });
}

async function sendAll(items) {
  let added = 0;
  const offers = await Promise.all(items.map((i) => offer(i.url, i.referrer)));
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
    { ...always, id: "shield-page", js: ["shield-page.js"] },
  ]);
}

async function setShield(host, on) {
  const all = new Set(await shielded());
  on ? all.add(host) : all.delete(host);
  await chrome.storage.local.set({ shield: [...all] });
  await useShield();
}

const wanted = new Map(); // tab -> the link somebody really clicked there
async function caught(tabId) {
  const k = `caught-${tabId}`;
  const n = ((await chrome.storage.session.get({ [k]: 0 }))[k] ?? 0) + 1;
  await chrome.storage.session.set({ [k]: n });
  await badge(tabId);
}

/** Videos of the page first, else the ads that were caught. */
async function badge(tabId) {
  const k = `caught-${tabId}`;
  const videos = (media.get(tabId) ?? []).filter((m) => m.kind !== "dash").length;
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

async function grab(m, tab) {
  if (!m) return { say: "video_failed" };
  const page = { title: tab.title, url: tab.url };
  const o = await offer(m.url, asker(m, page), nameOf(m, page));
  const a = await ask({ do: "add", ...o }).catch(() => null);
  if (!a) return { say: "video_missing" };
  const key = `video_${a.answer === "refused" ? a.code : a.answer}`;
  return { say: chrome.i18n.getMessage(key) ? key : "video_failed" };
}

/** The button on videos: a script in every page, unless it is switched off. */
async function useButton() {
  await chrome.scripting.unregisterContentScripts({ ids: ["player"] }).catch(() => {});
  if (!(await settings()).button) return;
  const without = NOT_HERE.flatMap((h) => [`*://${h}/*`, `*://*.${h}/*`]);
  const everywhere = { matches: ["http://*/*", "https://*/*"], excludeMatches: without, allFrames: true };
  await chrome.scripting.registerContentScripts([{ ...everywhere, id: "player", js: ["player.js"], runAt: "document_idle" }]);
}
// The browser should remember both scripts. Should it not, they come back.
chrome.runtime.onStartup.addListener(async () => {
  const there = (await chrome.scripting.getRegisteredContentScripts()).map((s) => s.id);
  if (!there.includes("player")) await useButton();
  if (!there.includes("shield")) await useShield();
});
chrome.storage.onChanged.addListener((c, where) => {
  if (where === "local" && c.button) useButton();
});

/** What a script inside a page may ask. */
async function fromPage(m, from) {
  await recalled;
  const list = media.get(from.tab.id) ?? [];
  const one = leftAlone(from.tab.url ?? "") ? null : meant(list, m.src, from.frameId);
  return m.do === "has" ? !!one : grab(one && { from: from.origin, ...one }, from.tab);
}

chrome.tabs.onCreated.addListener(async (tab) => {
  if (!tab.openerTabId) return;
  const from = await chrome.tabs.get(tab.openerTabId).catch(() => null);
  if (!from?.url || !shieldFor(from.url, await shielded())) return;
  // Its address, and the page's word about the click, may come a moment later.
  for (let i = 0; i < 12; i++) {
    const now = await chrome.tabs.get(tab.id).catch(() => null);
    if (!now) return; // closed already
    if (isWanted(now.pendingUrl || now.url || "", from.url, wanted.get(from.id), Date.now())) return;
    await new Promise((r) => setTimeout(r, 50));
  }
  await chrome.tabs.remove(tab.id).catch(() => {});
  await caught(from.id);
});
chrome.tabs.onRemoved.addListener((id) => {
  wanted.delete(id);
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
  send: (m) => sendAll(m.items).catch((e) => ({ error: String(e) })),
  shield: (m) => setShield(m.host, m.on).then(() => true),
  async videos(m) {
    await recalled;
    const tab = await chrome.tabs.get(m.tab);
    const page = { title: tab.title, url: tab.url };
    return shown(media.get(m.tab) ?? []).map((v) => ({ ...v, save: nameOf(v, page) }));
  },
  async video(m) {
    await recalled;
    const one = (media.get(m.tab) ?? []).find((v) => v.url === m.url);
    return grab(one, await chrome.tabs.get(m.tab));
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
    if (m.do !== "has" && m.do !== "grab") return;
    fromPage(m, from).then(reply, () => reply(null));
    return true;
  }
  if (!Object.hasOwn(jobs, m.do)) return;
  jobs[m.do](m).then(reply, () => reply(null));
  return true; // the answer comes later
});
