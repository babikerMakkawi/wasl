// node --test extension/tests/rules.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { DEFAULTS, batches, cookieHeader, handOver, isWanted, linksOf, shieldFor, staysHere } from "../src/rules.js";

const never = () => false;
const item = (x = {}) => ({
  id: 7,
  url: "https://a.com/big.zip",
  finalUrl: "https://cdn.a.com/big.zip?sig=1",
  state: "in_progress",
  totalBytes: 50 << 20,
  danger: "safe",
  ...x,
});

test("which downloads stay in the browser", () => {
  const stays = (x, s = DEFAULTS, p = never) => staysHere(item(x), s, p);
  assert.equal(stays(), null);
  assert.equal(stays({ totalBytes: -1 }), null); // size not known yet
  assert.equal(stays({ totalBytes: 900, finalUrl: "https://a.com/film.m3u8?x" }), null); // only the list is small
  for (const x of [
    { finalUrl: "blob:https://a.com/1" },
    { finalUrl: "data:text/plain,hi" },
    { incognito: true },
    { byExtensionId: "x" },
    { state: "complete" },
    { danger: "url" },
    { totalBytes: 1000 },
  ])
    assert.ok(stays(x), JSON.stringify(x));
  assert.ok(stays({}, { ...DEFAULTS, on: false }));
  assert.ok(stays({}, DEFAULTS, (u) => u.includes("cdn")));
});

test("the clicked link is tried first, a form never", () => {
  assert.deepEqual(linksOf(item(), never), ["https://a.com/big.zip", "https://cdn.a.com/big.zip?sig=1"]);
  assert.deepEqual(linksOf(item({ finalUrl: "https://a.com/big.zip" }), never), ["https://a.com/big.zip"]);
  assert.deepEqual(linksOf(item(), (u) => u === "https://a.com/big.zip"), ["https://cdn.a.com/big.zip?sig=1"]);
});

test("cookies of another top-level site are left out", () => {
  const c = [
    { name: "a", value: "1" },
    { name: "b", value: "2", partitionKey: { topLevelSite: "https://x.com" } },
    { name: "c", value: "3" },
  ];
  assert.equal(cookieHeader(c, "https://a.com/x.zip", "https://a.com/"), "a=1; c=3");
});

test("strict cookies go along only if the page is of the same site", () => {
  const c = [
    { name: "login", value: "1", sameSite: "strict" },
    { name: "lang", value: "2", sameSite: "lax" },
  ];
  const from = (page) => cookieHeader(c, "https://files.a.com/x.zip", page);
  assert.equal(from("https://www.a.com/list"), "login=1; lang=2");
  for (const page of ["https://b.com/", "https://a.com.b.com/", "http://files.a.com/", "", undefined, "nonsense"]) assert.equal(from(page), "lang=2");
  // Two people who each have a site there.
  assert.equal(cookieHeader(c, "https://one.github.io/x.zip", "https://two.github.io/"), "lang=2");
  assert.equal(cookieHeader(c, "https://one.github.io/x.zip", "https://one.github.io/"), "login=1; lang=2");
});

/** A browser that writes down what happens to its download. */
function browser(answers, broken = {}) {
  const log = [];
  let state = "in_progress";
  const step = (name, then) => async () => {
    log.push(name);
    if (broken[name]) throw new Error(name);
    then?.();
  };
  return {
    log,
    pause: step("pause"),
    resume: step("resume"),
    cancel: step("cancel", () => (state = broken.finished ? "complete" : "interrupted")),
    erase: step("erase"),
    find: async () => ({ state }),
    ask: async (m) => {
      log.push(`ask ${m.url}`);
      const a = answers.shift();
      if (a === "dead") throw new Error("no host");
      return { answer: a };
    },
  };
}
const offers = [{ url: "1" }, { url: "2" }];

test("handing over never loses or doubles a download", async () => {
  const run = async (answers, broken) => {
    const b = browser(answers, broken);
    const r = await handOver(item(), offers, b);
    return [r, b.log.join(", ")];
  };
  assert.deepEqual(await run(["accepted"]), [true, "pause, ask 1, cancel, erase"]);
  assert.deepEqual(await run(["refused", "accepted"]), [true, "pause, ask 1, ask 2, cancel, erase"]);
  assert.deepEqual(await run(["refused", "refused"]), [false, "pause, ask 1, ask 2, resume"]);
  assert.deepEqual(await run(["dead"]), [false, "pause, ask 1, resume"]);
  // It was over before we could pause it: Thrust must not even hear of it.
  assert.deepEqual(await run(["accepted"], { pause: true }), [false, "pause"]);
  // It finished anyway: the file in the browser's list is left alone.
  assert.deepEqual(await run(["accepted"], { finished: true }), [true, "pause, ask 1, cancel"]);
});

test("both languages say the same things", () => {
  const read = (l) => JSON.parse(readFileSync(new URL(`../src/_locales/${l}/messages.json`, import.meta.url)));
  assert.deepEqual(Object.keys(read("ar")).sort(), Object.keys(read("en")).sort());
  const used = ["background.js", "popup.js", "popup.html", "manifest.json"]
    .map((f) => readFileSync(new URL(`../src/${f}`, import.meta.url), "utf8"))
    .join("\n");
  for (const m of used.matchAll(/data-t="(\w+)"|getMessage\("(\w+)"\)|__MSG_(\w+)__/g))
    assert.ok(read("en")[m[1] ?? m[2] ?? m[3]], m[0]);
});

test("many links go in messages that are not too long", () => {
  const offers = Array.from({ length: 2000 }, (_, i) => ({ url: `https://a.com/${"ü".repeat(100)}/${i}` }));
  const all = batches(offers);
  assert.ok(all.length > 2);
  for (const b of all) assert.ok(Buffer.byteLength(JSON.stringify(b)) < 200_000);
  assert.deepEqual(all.flat(), offers);
  assert.deepEqual(batches([]), []);
});

test("pop-ups and wanted tabs", () => {
  assert.equal(shieldFor("https://www.films.org/x", ["films.org"]), "films.org");
  assert.equal(shieldFor("https://notfilms.org/x", ["films.org"]), null);
  const from = "https://films.org/a";
  const click = { url: "https://files.net/b", at: 1000 };
  assert.ok(isWanted("https://files.net/b", from, click, 2000));
  assert.ok(isWanted("https://films.org/c", from, undefined, 0));
  assert.ok(isWanted("chrome://settings/", from, undefined, 0));
  assert.ok(!isWanted("https://files.net/b", from, click, 60_000));
  assert.ok(!isWanted("https://ads.net/", from, click, 2000));
  assert.ok(!isWanted("about:blank", from, click, 2000));
  assert.ok(!isWanted("", from, undefined, 0));
});

test("every word is there in both languages", () => {
  const words = (l) => JSON.parse(readFileSync(new URL(`../src/_locales/${l}/messages.json`, import.meta.url)));
  const [en, ar] = [words("en"), words("ar")];
  assert.deepEqual(Object.keys(en).sort(), Object.keys(ar).sort());
  for (const k in en) assert.deepEqual(en[k].placeholders, ar[k].placeholders, k);
});

test("the worker and the manifest have the same version", () => {
  const text = (f) => readFileSync(new URL(`../src/${f}`, import.meta.url), "utf8");
  const own = /^const VERSION = "([\d.]+)";$/m.exec(text("background.js").replaceAll("\r", ""))?.[1];
  assert.equal(own, JSON.parse(text("manifest.json")).version);
});
