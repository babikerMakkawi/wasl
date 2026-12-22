// node --test extension/tests/boxes.test.mjs
import assert from "node:assert/strict";
import test from "node:test";
import "../src/boxes.js";

const { isFake } = globalThis.thrustBoxes;
const box = (more = {}) => ({ fixed: true, layer: 0, late: true, outside: false, frame: "", shut: false, share: 0.2, text: "", name: "", fields: 0, keeps: false, covers: false, ...more });

test("false captchas, in both languages, however they are built", () => {
  for (const text of [
    "Click Allow if you are not a robot",
    "Click \"Allow\" to continue",
    "Press the Allow button to verify that you are human",
    "Tap Allow to watch the video",
    "Verification steps: 1. Press Windows Key + R 2. Press CTRL + V 3. Press Enter",
    "Open PowerShell and paste",
    "Your computer is infected! 13 viruses found",
    "Congratulations! You have been selected",
    "اضغط على \"السماح\" إذا لم تكن روبوتاً",
    "جهازك قد يكون مصاب",
  ])
    assert.ok(isFake(box({ text, late: false })), text);
});

test("sheets and boxes that say nothing about themselves", () => {
  // The one from a real page: a frame written by a script, beside the page, on top of all.
  assert.ok(isFake(box({ outside: true, layer: 2147483647, frame: "empty", share: 1 })));
  assert.ok(isFake(box({ outside: true, layer: 2147483647, shut: true, share: 0.06 })), "a false notification");
  assert.ok(isFake(box({ fixed: false, covers: true, frame: "foreign" })), "over the real button");
  assert.ok(!isFake(box({ share: 0.06, frame: "foreign" })), "one sign alone is not enough for a small one");
});

test("what somebody has opened themself stays, unless it is a lure", () => {
  const film = { outside: true, layer: 2147483647, frame: "foreign", share: 0.9, asked: true };
  assert.ok(!isFake(box(film)) && isFake(box({ ...film, asked: false })));
  assert.ok(isFake(box({ ...film, text: "Click Allow to watch" })));
});

test("what a person may want to answer stays", () => {
  const top = { outside: true, layer: 2147483647, frame: "foreign", covers: true, share: 1 };
  assert.ok(isFake(box(top)));
  for (const real of [
    { keeps: true },
    { fields: 2 },
    { text: "We use cookies. Accept all" },
    { text: "Allow all cookies and continue" },
    { text: "Click Allow to accept our cookies" },
    { name: "sp_message_container consent" },
    { text: "Please disable your ad blocker" },
    { text: "Sign in to continue" },
    { text: "نستخدم ملفات تعريف الارتباط" },
  ])
    assert.ok(!isFake(box({ ...top, ...real })), JSON.stringify(real));
  // The page as it was from the start: its menu, its buttons for sharing.
  assert.ok(!isFake(box({ late: false, share: 0.08, layer: 2147483647 })));
  assert.ok(!isFake(box({ fixed: false, ...{ text: "Ten tips to allow your skin to rest" } })));
});
