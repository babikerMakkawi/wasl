// node --test extension/tests/finder.test.mjs
import assert from "node:assert/strict";
import test from "node:test";
import { endingOf, hidden, judge, onward, siteOf, sort, unwrap, wantsPerson } from "../src/finder.js";

const b64 = (s) => Buffer.from(s).toString("base64");
const flip = (s) => [...s].reverse().join("");
const FILE = "https://files.example.net/a/Old%20Film.mkv";
const page = { url: "https://films.example.org/old-film", title: "Old Film (1968)" };
const link = (url, text = "", more = {}) => ({ url, text, how: "link", ...more });

test("packed addresses are read without a visit", () => {
  for (const p of [
    FILE,
    encodeURIComponent(FILE),
    encodeURIComponent(encodeURIComponent(FILE)),
    b64(FILE),
    b64(FILE).replaceAll("+", "-").replaceAll("/", "_").replace(/=+$/, ""),
    flip(b64(FILE)),
    b64(b64(FILE)),
    Buffer.from(FILE).toString("hex"),
    flip(FILE),
  ])
    assert.equal(hidden(p), FILE, p);
  for (const no of ["", "hello world", "aGVsbG8gd29ybGQgaGVsbG8=", "deadbeefdeadbeefdeadbeef", "javascript:alert(1)//aaaa", b64("javascript:alert(1)//")])
    assert.equal(hidden(no), null, no);
});

test("wrapped links are opened, others stay what they are", () => {
  const w = (q) => `https://go.example.com/out.php?${q}`;
  assert.equal(unwrap(w(`id=5&url=${encodeURIComponent(FILE)}`)), FILE);
  assert.equal(unwrap(w(b64(FILE))), FILE);
  assert.equal(unwrap(`https://go.example.com/#u=${b64(FILE)}`), FILE);
  assert.equal(unwrap(`https://go.example.com/${b64(FILE).replace(/=+$/, "")}`), FILE);
  // One in another.
  assert.equal(unwrap(w(`to=${encodeURIComponent(w(`x=${b64(FILE)}`))}`)), FILE);
  for (const same of [
    "https://www.facebook.com/sharer/sharer.php?u=https://films.example.org/",
    "https://films.example.org/login?next=https%3A%2F%2Ffilms.example.org%2Fa",
    "https://cdn.example.net/film.mkv?from=https%3A%2F%2Ffilms.example.org",
    "https://films.example.org/page?id=12345678901234567890",
  ])
    assert.equal(unwrap(same), same);
});

test("real files and traps", () => {
  const j = (...a) => judge(link(...a), page);
  assert.equal(j(FILE, "1080p", { near: "1.9 GB" }).group, "files");
  assert.equal(j(FILE).name, "Old Film.mkv");
  assert.equal(j("magnet:?xt=urn:btih:08ada5a7a6183aae1e09d831df6748d566095a10&dn=Old+Film").group, "files");
  assert.equal(j("/get?id=1", "x", { download: "a.zip" }).group, "files");
  // The big green button.
  const trap = j("https://speedy.example.com/setup.exe", "Download Old Film (4.2 GB)");
  assert.equal(trap.group, "ads");
  assert.ok(trap.why.includes("program"));
  assert.equal(j("https://ad.doubleclick.net/click?x=1", "Download").group, "ads");
  assert.equal(j("https://other.example.com/", "", { overlay: true }).group, "ads");
  assert.equal(j("https://x.example.com/a", "Download", { ad: true }).group, "ads");
  assert.equal(j("https://x.example.com/a", "Download", { frame: "https://x.example.com/f" }).group, "ads");
  // A program that is really offered here stays.
  assert.equal(j("https://films.example.org/tool-1.2.exe", "tool-1.2.exe").group, "files");
  assert.equal(j("https://cdn.example.net/tool-1.2.exe", "tool-1.2.exe").group, "files");
  for (const [u, t] of [["/", "Home"], ["/logout", "Sign out"], ["https://t.me/share?url=x", "Share"], ["#top", "Up"]])
    assert.equal(j(u, t).group, "rest", u);
  assert.equal(j("javascript:void(0)", "Download"), null);
  assert.equal(j("https://short.example.com/abc", "Download extras").group, "maybe");
});

test("each address once, and bad company counts", () => {
  const all = sort(
    [
      link("https://speedy.example.com/setup.exe", "Download"),
      link("https://speedy.example.com/offer", "DOWNLOAD NOW"),
      link(FILE, "here"),
      link(`${FILE}#x`, "Old Film.mkv"),
      link("https://short.example.com/1", "Download extras"),
    ],
    page,
  );
  assert.equal(all.length, 4);
  assert.equal(all[0].url.startsWith(FILE), true);
  assert.equal(all.find((l) => l.url.endsWith("/offer")).group, "ads");
  assert.equal(all.find((l) => l.url.endsWith("/1")).group, "maybe");
});

test("a page in between", () => {
  const at = (...l) => onward(sort(l, page));
  assert.equal(at(link(FILE), link("/", "Home")).url, FILE);
  assert.equal(at({ url: "https://b.example.com/x", how: "jump" }).url, "https://b.example.com/x");
  assert.equal(at(link("https://a.example.com/1", "Download"), link("https://b.example.com/2", "Download")), null);
  assert.equal(at(link("/", "Home")), null);
  assert.equal(wantsPerson('<div class="h-captcha">'), "captcha");
  assert.equal(wantsPerson("<input name=p type='password'>"), "login");
  assert.equal(wantsPerson("<p>hello"), null);
});

test("sites and endings", () => {
  assert.equal(siteOf("cdn.a.co.uk"), "a.co.uk");
  assert.equal(siteOf("www.Example.org"), "example.org");
  assert.notEqual(siteOf("ads.localhost"), siteOf("films.localhost"));
  assert.equal(endingOf("a.tar.gz"), "gz");
  for (const no of ["index.php", "a.html", "a", "v1.2", "example.com"]) assert.equal(endingOf(no), null, no);
});
