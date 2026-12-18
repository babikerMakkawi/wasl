import { DEFAULTS, cookieHeader, handOver, linksOf, staysHere } from "./rules.js";

const HOST = "com.wasl.host";

// ---- answers to forms: remember where forms were sent, for five minutes
const forms = new Map();
const posted = (url) => {
  const t = forms.get(url);
  return t !== undefined && Date.now() - t < 5 * 60 * 1000;
};
chrome.webRequest.onBeforeRequest.addListener(
  (r) => {
    if (r.method === "GET") {
      forms.delete(r.url); // asked for normally since then
      return;
    }
    if (forms.size > 200) forms.clear();
    forms.set(r.url, Date.now());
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

chrome.downloads.onCreated.addListener(async (item) => {
  if (staysHere(item, await settings(), posted)) return;
  const offers = await Promise.all(linksOf(item, posted).map((u) => offer(u, item.referrer)));
  await handOver(item, offers, api);
});

// ---- right click on a link
chrome.runtime.onInstalled.addListener(() => {
  chrome.contextMenus.create({
    id: "wasl",
    title: chrome.i18n.getMessage("menu"),
    contexts: ["link", "image", "video", "audio"],
    targetUrlPatterns: ["http://*/*", "https://*/*"],
  });
});
chrome.contextMenus.onClicked.addListener(async (info) => {
  const url = info.linkUrl ?? info.srcUrl;
  if (!url) return;
  const answer = await ask({ do: "add", ...(await offer(url, info.pageUrl)) }).catch(() => null);
  // Wasl could not get it: the browser, which is signed in, tries itself.
  if (answer?.answer !== "accepted") await chrome.downloads.download({ url });
});

chrome.runtime.onMessage.addListener((m, _from, reply) => {
  if (m !== "hello") return;
  ask({ do: "hello" }).then(
    () => reply(true),
    () => reply(false),
  );
  return true; // the answer comes later
});
