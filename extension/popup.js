import { DEFAULTS, shieldFor } from "./rules.js";

const t = (k) => chrome.i18n.getMessage(k);
document.documentElement.dir = t("@@bidi_dir");
document.documentElement.lang = t("@@ui_locale").slice(0, 2);
for (const e of document.querySelectorAll("[data-t]")) e.textContent = t(e.dataset.t);

const on = document.getElementById("on");
const min = document.getElementById("min");
const now = { ...DEFAULTS, ...(await chrome.storage.local.get(DEFAULTS)) };
on.checked = now.on;
min.value = String(now.minSize);
on.onchange = () => chrome.storage.local.set({ on: on.checked });
min.onchange = () => chrome.storage.local.set({ minSize: Number(min.value) });

// ---- this page
const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
const host = /^https?:/.test(tab?.url ?? "") ? new URL(tab.url).hostname : null;
const links = document.getElementById("links");
links.disabled = !host;
links.onclick = async () => {
  links.disabled = true;
  links.textContent = t("looking2");
  if (await chrome.runtime.sendMessage({ do: "scan", tab: tab.id })) return close();
  links.textContent = t("unreadable");
};
const shield = document.getElementById("shield");
const hosts = (await chrome.storage.local.get({ shield: [] })).shield;
shield.disabled = !host;
shield.checked = !!host && !!shieldFor(tab.url, hosts);
shield.onchange = async () => {
  await chrome.runtime.sendMessage({ do: "shield", host: shieldFor(tab.url, hosts) ?? host, on: shield.checked });
  chrome.tabs.reload(tab.id); // it has to be there before the page's own scripts
};

const state = document.getElementById("state");
const found = await chrome.runtime.sendMessage({ do: "hello" }).catch(() => false);
state.textContent = t(found ? "connected" : "missing");
state.className = found ? "good" : "bad";
