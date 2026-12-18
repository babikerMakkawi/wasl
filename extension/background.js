import { PLAYED, add, asker, judge, playsOnly, meant, nameOf, shown } from "./media.js";
import { DEFAULTS, batches, cookieHeader, handOver, isWanted, linksOf, shieldFor, staysHere } from "./rules.js";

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
function ask(message) {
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

/** `film`: what the page says about the video itself. */
async function grab(m, tab, film = {}) {
  const page = { title: tab.title, url: tab.url };
  // A stream can be asked for again later; a list from the page only once.
  const written = m?.kind !== "stream" && m?.kind !== "file" && film.manifest;
  if (!m && !written) return { say: "video_failed" };
  let o;
  if (written || m.kind === "parts") {
    // It has no link, so the page stands for it. No cookies: nobody asks the page.
    const key = film.id || Math.round((film.seconds ?? 0) * 1000);
    o = {
      url: `${tab.url.split("#")[0]}#film-${encodeURIComponent(key)}`,
      referrer: page.url,
      user_agent: navigator.userAgent,
      name: nameOf({ kind: "parts" }, page),
      ...(written ? { manifest: film.manifest, files: film.files ?? [] } : { files: m.files }),
      seconds: film.seconds ?? 0,
    };
  } else o = await offer(m.url, asker(m, page), nameOf(m, page));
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
  const ids = there.filter((i) => ["player", "tap", "keep", "keep-page"].includes(i));
  if (ids.length) await chrome.scripting.unregisterContentScripts({ ids });
  if (!(await settings()).button) return;
  const played = PLAYED.flatMap((h) => [`*://${h}/*`, `*://*.${h}/*`]);
  const always = { allFrames: true, runAt: "document_start" };
  const everywhere = { ...always, matches: ["http://*/*", "https://*/*"] };
  await chrome.scripting.registerContentScripts([
    { ...everywhere, id: "player", js: ["lists.js", "player.js"] },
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
});
chrome.storage.onChanged.addListener((c, where) => {
  if (where === "local" && c.button) useButton();
});

// ---- films without any file: kept while they play, see keep.js
/** Somebody pressed the button. The page loads again, and may then speak to Thrust. */
async function orderKeep(m, from) {
  if (!(m.seconds > 0)) return { say: "video_live_stream" };
  if (!(await jobs.hello())) return { say: "video_missing" };
  const order = { page: String(m.page), at: Date.now() };
  await chrome.storage.session.set({ [`keep-${from.tab.id}-${from.frameId}`]: order });
  return { say: "keep_start" };
}

chrome.runtime.onConnect.addListener((port) => {
  if (port.name !== "keep" || !port.sender.tab) return;
  const { tab, frameId, url } = port.sender;
  const id = crypto.randomUUID();
  const early = [];
  const expected = []; // what to do with the next answers of Thrust, in their order
  let host = null;
  let clock;
  let finished = false;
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
    if (finished) return old.disconnect();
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
        const page = { title: (await chrome.tabs.get(tab.id)).title, url };
        const place = new URL(url);
        place.searchParams.delete("t");
        place.hash = `film-${Math.round(seconds * 1000)}`;
        const answer = await ask({
          do: "add",
          url: place.href,
          referrer: url,
          user_agent: navigator.userAgent,
          name: nameOf({ kind: "parts" }, page),
          seconds,
          kept,
        }).catch(() => null);
        finished = answer?.answer === "accepted";
        end(finished ? "video_accepted" : "keep_failed");
      });
    }
  }
  port.onMessage.addListener((m) => (host ? go(m) : early.push(m)));
  port.onDisconnect.addListener(close);
  (async () => {
    const k = `keep-${tab.id}-${frameId}`;
    const order = (await chrome.storage.session.get(k))[k];
    await chrome.storage.session.remove(k);
    if (!order || order.page !== url.split("#")[0] || Date.now() - order.at > 60_000) return port.disconnect();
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
  if (playsOnly(from.url ?? "")) return m.do === "has" ? "played" : m.do === "keep" ? orderKeep(m, from) : null;
  const list = media.get(from.tab.id) ?? [];
  const one = meant(list, m.src, from.frameId);
  return m.do === "has" ? !!one : grab(one && { from: from.origin, ...one }, from.tab, m);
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
    const film = await filmOf(m.tab);
    if (playsOnly(page.url)) return film?.seconds > 0 ? [{ kind: "played", url: page.url, save: nameOf({ kind: "parts" }, page) }] : [];
    const all = shown(media.get(m.tab) ?? []);
    // The list of the page knows more than the parts that were seen.
    const some = film?.manifest ? all.filter((v) => v.kind === "stream" || v.kind === "file") : all;
    if (film?.manifest) some.unshift({ kind: "film", url: page.url, frame: 0, at: Date.now() });
    return some.map((v) => ({ ...v, save: nameOf(v, page) }));
  },
  async video(m) {
    if (m.kind === "played") return chrome.tabs.sendMessage(m.tab, { do: "keep" });
    await recalled;
    const one = shown(media.get(m.tab) ?? []).find((v) => v.url === m.url && v.kind === m.kind);
    return grab(one, await chrome.tabs.get(m.tab), (await filmOf(m.tab)) ?? {});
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
    if (!["has", "grab", "keep"].includes(m.do)) return;
    fromPage(m, from).then(reply, () => reply(null));
    return true;
  }
  if (!Object.hasOwn(jobs, m.do)) return;
  jobs[m.do](m).then(reply, () => reply(null));
  return true; // the answer comes later
});
