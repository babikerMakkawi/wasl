// node --test extension/test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { DEFAULTS, cookieHeader, handOver, linksOf, staysHere } from "./rules.js";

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
  assert.equal(cookieHeader(c), "a=1; c=3");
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
  // It was over before we could pause it: Wasl must not even hear of it.
  assert.deepEqual(await run(["accepted"], { pause: true }), [false, "pause"]);
  // It finished anyway: the file in the browser's list is left alone.
  assert.deepEqual(await run(["accepted"], { finished: true }), [true, "pause, ask 1, cancel"]);
});

test("both languages say the same things", () => {
  const read = (l) => JSON.parse(readFileSync(new URL(`_locales/${l}/messages.json`, import.meta.url)));
  assert.deepEqual(Object.keys(read("ar")).sort(), Object.keys(read("en")).sort());
  const used = ["background.js", "popup.js", "popup.html", "manifest.json"]
    .map((f) => readFileSync(new URL(f, import.meta.url), "utf8"))
    .join("\n");
  for (const m of used.matchAll(/data-t="(\w+)"|getMessage\("(\w+)"\)|__MSG_(\w+)__/g))
    assert.ok(read("en")[m[1] ?? m[2] ?? m[3]], m[0]);
});
