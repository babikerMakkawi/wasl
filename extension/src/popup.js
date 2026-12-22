import { playsOnly } from "./media.js";
import "./playlist.js";
import { DEFAULTS, shieldFor } from "./rules.js";

const t = (k, n = "") => chrome.i18n.getMessage(k, [String(n)]);
document.documentElement.dir = t("@@bidi_dir");
document.documentElement.lang = t("@@ui_locale").slice(0, 2);
for (const e of document.querySelectorAll("[data-t]")) e.textContent = t(e.dataset.t);

const on = document.getElementById("on");
const min = document.getElementById("min");
const now = { ...DEFAULTS, ...(await chrome.storage.local.get(DEFAULTS)) };
on.checked = now.on;
min.value = String(now.minSize);
const button = document.getElementById("button");
button.checked = now.button;
button.onchange = () => chrome.storage.local.set({ button: button.checked });
const wait = document.getElementById("wait");
wait.checked = now.wait;
wait.onchange = () => chrome.storage.local.set({ wait: wait.checked });
const trace = document.getElementById("trace");
trace.checked = now.trace;
trace.onchange = () => chrome.storage.local.set({ trace: trace.checked });
on.onchange = () => chrome.storage.local.set({ on: on.checked });
min.onchange = () => chrome.storage.local.set({ minSize: Number(min.value) });

// ---- this page
// popup.html#12 is about tab 12, for tests.
const asked = Number(location.hash.slice(1));
const tab = asked
  ? await chrome.tabs.get(asked)
  : (await chrome.tabs.query({ active: true, currentWindow: true }))[0];
const host = /^https?:/.test(tab?.url ?? "") ? new URL(tab.url).hostname : null;

// ---- what plays here
const size = (n) => (n >= 1 << 30 ? `${(n / (1 << 30)).toFixed(2)} GB` : `${(n / (1 << 20)).toFixed(1)} MB`);
const about = (v) => {
  const place = new URL(v.url).hostname;
  if (v.kind === "post" || v.kind === "posts") return `${t(v.kind === "post" ? "post_now" : "post_many")} · ${host}`;
  if (v.kind === "film") return `${t("allSizes")} · ${place}`;
  if (v.kind === "played") return `${t("whilePlaying")} · ${place}`;
  if (v.kind === "parts") return `${t("joined")} · ${place}`;
  if (v.kind === "stream" || v.kind === "dash") return `${t("streamed")} · ${place}`;
  return [v.size > 0 && size(v.size), place].filter(Boolean).join(" · ");
};
function row(v) {
  const li = document.createElement("li");
  const words = document.createElement("div");
  const name = document.createElement("b");
  name.textContent = name.title = v.save;
  name.dir = "auto";
  const facts = document.createElement("span");
  facts.textContent = about(v);
  words.append(name, facts);
  li.append(words);
  const go = document.createElement("button");
  go.textContent = t("save");
  const send = async (one = {}) => {
    go.disabled = true;
    facts.textContent = t("sending");
    const { size, height, src } = one;
    const what = { do: "video", tab: tab.id, url: v.url, kind: v.kind, film: v.film, size, src, quality: height };
    const a = await chrome.runtime.sendMessage(what).catch(() => null);
    facts.textContent = t(a?.say ?? "video_failed", a?.n);
    go.disabled = ["video_accepted", "post_added", "post_there"].includes(a?.say) || a?.say === "keep_start";
  };
  // Which size? Asked before anything starts, if there is a choice.
  go.onclick = async () => {
    go.disabled = true;
    facts.textContent = t("keep_look");
    const all = (await chrome.runtime.sendMessage({ do: "sizes", tab: tab.id, url: v.url, kind: v.kind, film: v.film }).catch(() => [])) ?? [];
    if (all.length < 2) return send();
    const last = (await chrome.storage.local.get({ size: 0 })).size;
    facts.textContent = t("keep_size");
    go.remove();
    const box = document.createElement("p");
    for (const one of all) {
      const b = document.createElement("button");
      b.textContent = `${one.height}p`;
      if (one.height === last) b.className = "last";
      if (!one.common) b.title = t("size_rare");
      b.classList.toggle("rare", !one.common);
      b.onclick = () => {
        chrome.storage.local.set({ size: one.height });
        box.remove();
        li.append(go);
        send(one);
      };
      box.append(b);
    }
    words.append(box);
  };
  li.append(go);
  return li;
}
async function showVideos() {
  const box = document.getElementById("videos");
  const all = host ? ((await chrome.runtime.sendMessage({ do: "videos", tab: tab.id }).catch(() => [])) ?? []) : [];
  const quiet = document.createElement("li");
  quiet.className = "quiet";
  quiet.textContent = t("noVideos");
  box.replaceChildren(...(all.length ? all.map(row) : [quiet]));
}
showVideos();

const jump = document.getElementById("jump");
jump.disabled = !host;
jump.onclick = async () => {
  jump.disabled = true;
  if (await chrome.runtime.sendMessage({ do: "jump", tab: tab.id }).catch(() => false)) return close();
  jump.textContent = t("unreadable");
};

const gallery = document.getElementById("gallery");
gallery.disabled = !host;
// Sites whose videos come only into their player: whole playlists, and nothing else.
if (playsOnly(tab?.url ?? "")) {
  gallery.textContent = t("list_button");
  gallery.hidden = !globalThis.thrustPlaylist.idOf(tab.url);
}
gallery.onclick = async () => {
  gallery.disabled = true;
  if (await chrome.runtime.sendMessage({ do: "gallery", tab: tab.id }).catch(() => false)) return close();
  gallery.textContent = t("unreadable");
};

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
