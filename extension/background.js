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

async function offer(url, referrer) {
  const cookies = await chrome.cookies.getAll({ url }).catch(() => []);
  return {
    url,
    referrer: referrer ?? "",
    user_agent: navigator.userAgent,
    cookies: cookieHeader(cookies),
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
  useShield(); // an update of the extension forgets it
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
  await chrome.action.setBadgeBackgroundColor({ color: "#17803d", tabId });
  await chrome.action.setBadgeText({ text: String(n), tabId }).catch(() => {});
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
    return;
  }
  if (!Object.hasOwn(jobs, m.do)) return;
  jobs[m.do](m).then(reply, () => reply(null));
  return true; // the answer comes later
});
