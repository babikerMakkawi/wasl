// The list of links of one page. Nothing is visited before the person asks for
// it: some links do something when they are opened.
import { onward, sort, wantsPerson } from "./finder.js";

const t = (k, ...a) => chrome.i18n.getMessage(k, a.map(String)) || k;
document.documentElement.dir = t("@@bidi_dir");
document.documentElement.lang = t("@@ui_locale").slice(0, 2);
for (const e of document.querySelectorAll("[data-t]")) e.textContent = t(e.dataset.t);
for (const e of document.querySelectorAll("[data-p]")) e.placeholder = t(e.dataset.p);

const $ = (id) => document.getElementById(id);
const key = `scan-${location.hash.slice(1)}`;
const scan = (await chrome.storage.session.get(key))[key] ?? { page: { url: "https://x/", title: "" }, items: [] };
const links = sort(scan.items, scan.page);
const chosen = new Set();
let kind = null;

document.title = `${t("linksOn", scan.page.title || scan.page.url)} · Thrust`;
$("title").textContent = t("linksOn", scan.page.title || new URL(scan.page.url).hostname);
$("from").textContent = scan.page.url;

const size = (n) => {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  while (n >= 1000 && i < 4) (n /= 1024), i++;
  return `${n >= 100 || i === 0 ? Math.round(n) : n.toFixed(n >= 10 ? 1 : 2)} ${units[i]}`;
};
const hostOf = (u) => (u.startsWith("magnet:") ? "magnet" : new URL(u).hostname);
const el = (tag, props = {}, ...kids) => {
  const e = Object.assign(document.createElement(tag), props);
  e.append(...kids.filter(Boolean));
  return e;
};

// ------------------------------------------------- following a link to its end

const STEPS = 7;
/**
 * Where does it really lead? Without cookies, so nothing is done in the
 * person's name. Ends at a file, at a page that wants a person, or at a choice.
 */
async function chase(start, tell) {
  const been = new Set();
  let at = start;
  let from = scan.page.url;
  for (let step = 1; step <= STEPS; step++) {
    if (at.startsWith("magnet:")) return { file: { url: at, from } };
    been.add(at);
    tell(t("following", step, hostOf(at)));
    const stop = new AbortController();
    const late = setTimeout(() => stop.abort(), 20_000);
    try {
      const r = await fetch(at, { credentials: "omit", cache: "no-store", redirect: "follow", signal: stop.signal });
      if ([401, 403, 429].includes(r.status)) return { person: "refused", url: at };
      if (!r.ok) return { dead: r.status, url: at };
      const type = r.headers.get("content-type") ?? "";
      const disposition = r.headers.get("content-disposition") ?? "";
      if (/attachment/i.test(disposition) || (type && !/html|xml/i.test(type))) {
        const bytes = Number(r.headers.get("content-length")) || null;
        return { file: { url: r.url, from, size: bytes, name: nameIn(disposition) } };
      }
      const html = await some(r, 2_000_000);
      const person = wantsPerson(html);
      if (person) return { person, url: at };
      const doc = new DOMParser().parseFromString(html, "text/html");
      const page = globalThis.thrustCollect(doc, r.url, false);
      been.add(r.url);
      const next = sort(page.items, page).filter((l) => !been.has(l.url) && !been.has(l.first));
      const one = onward(next);
      if (!one) {
        const some = next.filter((l) => l.group === "files" || l.group === "maybe").slice(0, 12);
        return some.length ? { choice: some, url: r.url } : { person: "nothing", url: at };
      }
      from = r.url;
      at = one.url;
    } catch {
      return { dead: 0, url: at };
    } finally {
      clearTimeout(late);
      stop.abort(); // never load the file itself
    }
  }
  return { person: "long", url: at };
}

async function some(r, most) {
  const read = r.body.getReader();
  const parts = [];
  let n = 0;
  while (n < most) {
    const { done, value } = await read.read();
    if (done) break;
    parts.push(value);
    n += value.length;
  }
  const charset = /charset=([\w-]+)/i.exec(r.headers.get("content-type") ?? "")?.[1] ?? "utf-8";
  try {
    return new TextDecoder(charset).decode(await new Blob(parts).arrayBuffer());
  } catch {
    return new TextDecoder().decode(await new Blob(parts).arrayBuffer());
  }
}

function nameIn(disposition) {
  const star = /filename\*\s*=\s*[\w-]*'[^']*'([^;]+)/i.exec(disposition)?.[1];
  const plain = /filename\s*=\s*"?([^";]+)/i.exec(disposition)?.[1];
  try {
    return star ? decodeURIComponent(star) : (plain ?? null);
  } catch {
    return plain ?? null;
  }
}

async function find(l) {
  if (l.busy) return;
  l.busy = true;
  l.sub = null;
  const r = await chase(l.url, (s) => ((l.note = s), draw()));
  l.busy = false;
  l.note = null;
  l.person = null;
  if (r.file) {
    const { url, from, size: bytes, name } = r.file;
    const better = sort([{ url, how: "link", text: "", download: name ?? undefined }], { url: from, title: "" })[0];
    Object.assign(l, { url, from, size: bytes, found: true, group: "files" });
    if (better) Object.assign(l, { kind: better.kind, name: better.kind === "page" ? l.name : better.name });
    chosen.add(l);
  } else if (r.choice) {
    l.sub = r.choice.map((c) => ({ ...c, from: r.url }));
    l.note = t("choose");
  } else if (r.person) {
    l.person = r.url;
    l.note = t(`person_${r.person}`);
  } else l.note = t("dead");
  draw();
}

/** The page itself, in a tab of its own, with somebody who leads through it. What
 *  starts there goes to Thrust like any other download. */
const walk = (url) => chrome.runtime.sendMessage({ do: "walk", url });

// --------------------------------------------------------------- drawing

function row(l) {
  const box = el("input", { type: "checkbox", checked: chosen.has(l), ariaLabel: l.name });
  box.onchange = () => {
    box.checked ? chosen.add(l) : chosen.delete(l);
    foot();
  };
  const facts = el("div", { className: "facts" });
  facts.append(el("span", { className: "kind", textContent: t(`kind_${l.kind}`) }));
  const bytes = l.size ? size(l.size) : l.said;
  if (bytes) facts.append(el("span", { textContent: bytes, dir: "ltr" }));
  facts.append(el("span", { textContent: hostOf(l.url), dir: "ltr" }));
  const say = l.group === "ads" ? ["overlay", "adsite", "program", "frame", "adplace", "sponsored", "company"] : ["unwrapped", "elsewhere"];
  const why = l.why.find((w) => say.includes(w));
  if (l.found) facts.append(el("span", { textContent: t("why_found") }));
  else if (why) facts.append(el("span", { className: "why", textContent: t(`why_${why}`) }));
  const acts = el("div", { className: "acts" });
  if (l.person) acts.append(el("button", { textContent: t("way_jump"), onclick: () => walk(l.person) }));
  if (!l.found && l.kind === "page")
    acts.append(el("button", { textContent: t(l.busy ? "finding" : "findFile"), disabled: !!l.busy, onclick: () => find(l) }));
  const li = el(
    "li",
    {},
    box,
    el("div", {}, el("div", { className: "name", textContent: l.name, title: l.url }), facts),
    acts,
    l.note && el("div", { className: "note", textContent: l.note }),
  );
  if (l.sub) li.append(el("ul", { className: "sub" }, ...l.sub.map(row)));
  return li;
}

const fits = (l) => {
  const want = $("find").value.trim().toLowerCase();
  return (!kind || l.kind === kind) && (!want || `${l.name} ${l.text} ${l.url}`.toLowerCase().includes(want));
};

function draw() {
  const open = document.querySelector("details")?.open;
  const lists = $("lists");
  lists.replaceChildren();
  const part = (group) => links.filter((l) => l.group === group && fits(l));
  for (const [group, title] of [["files", "files"], ["maybe", "maybe"], ["images", "images"]]) {
    const all = part(group);
    if (!all.length) continue;
    const h = el("h2", {}, t(title), el("small", { textContent: all.length }));
    lists.append(h, el("small", { textContent: t(`${title}About`) }), el("ul", { id: group }, ...all.slice(0, 1000).map(row)));
  }
  if (!lists.children.length) lists.append(el("p", { className: "muted", textContent: t("none") }));
  const ads = part("ads");
  if (ads.length) {
    const d = el("details", { className: "ads", open: !!open }, el("summary", { textContent: t("adsHidden", ads.length) }));
    d.append(el("ul", { id: "ads" }, ...ads.slice(0, 200).map(row)));
    lists.append(d);
  }
  foot();
}

function chips() {
  const here = [...new Set(links.filter((l) => l.group !== "ads" && l.group !== "rest").map((l) => l.kind))];
  if (here.length < 2) return;
  $("kinds").replaceChildren(
    ...[null, ...here].map((k) => {
      const b = el("button", { className: "chip", textContent: k ? t(`kind_${k}`) : t("everything"), ariaPressed: String(kind === k) });
      b.onclick = () => ((kind = k), chips(), draw());
      return b;
    }),
  );
}

function foot() {
  $("send").textContent = chosen.size ? t("sendSome", chosen.size) : t("sendNone");
  $("send").disabled = chosen.size === 0;
}

$("find").oninput = draw;
$("all").onclick = () => {
  const shown = links.filter((l) => (l.group === "files" || (kind === "image" && l.group === "images")) && fits(l));
  const every = shown.every((l) => chosen.has(l));
  for (const l of shown) every ? chosen.delete(l) : chosen.add(l);
  draw();
};
$("send").onclick = async () => {
  const told = $("told");
  $("send").disabled = true;
  told.className = "";
  told.textContent = t("sending");
  const items = [...chosen].map((l) => ({ url: l.url, referrer: l.from ?? scan.page.url }));
  const r = await chrome.runtime.sendMessage({ do: "send", items, page: scan.page.title || hostOf(scan.page.url) }).catch(() => null);
  if (!r || r.error) {
    told.className = "bad";
    told.textContent = t("missing");
    $("send").disabled = false;
    return;
  }
  told.textContent = t("sent", r.added) + (items.length > r.added ? ` ${t("already", items.length - r.added)}` : "");
  chosen.clear();
  draw();
};

// A site has put this list together itself: take it as it is.
for (const l of links) if (l.why.includes("given")) chosen.add(l);
chips();
draw();
