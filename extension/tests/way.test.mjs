// node --test extension/tests/way.test.mjs
import assert from "node:assert/strict";
import test from "node:test";
import { linksIn, packageOf } from "../src/cnl.js";
import { makesWait, nextStep } from "../src/way.js";

const b = (text, more = {}) => ({ i: 0, text, href: "", ad: false, shown: true, off: false, ...more });
const all = (...x) => x.map((y, i) => ({ ...y, i }));
const see = (more = {}) => ({ url: "https://blog.example.com/a", title: "Ten tips", person: null, counting: false, scrolled: true, buttons: [], links: null, blocked: [], ...more });
const past = (more = {}) => ({ steps: 0, idle: 0, pressed: {}, went: [], ...more });
const b64 = (s) => Buffer.from(s).toString("base64");

test("pages that make people wait, and those that do not", () => {
  assert.ok(makesWait(see({ counting: true, buttons: all(b("Continue")) })));
  assert.ok(makesWait(see({ words: "Please wait 10 seconds", buttons: all(b("Get Link", { shown: false })) })));
  assert.ok(makesWait(see({ counting: true, buttons: all(b("الحصول على الرابط", { off: true })) })));
  for (const normal of [
    see({ buttons: all(b("Continue"), b("Download")) }),
    see({ counting: true, buttons: all(b("Read more"), b("Continue reading"), b("Next post")) }), // a sale, a clock
    see({ words: "wait a few seconds", buttons: all(b("Sign in to continue"), b("Accept cookies and continue")) }),
    see({ counting: true, buttons: all(b("Continue", { ad: true })) }),
    // Seen on chatgpt.com: a hidden button with the title of the chat, and a time.
    see({ words: "Worked for 2m 45s", buttons: all(b("Restore floating chat: Download Manager Review", { shown: false })) }),
    see({ words: "Loading messages", buttons: all(b("Download", { shown: false }), b("Copy link", { shown: false })) }),
  ])
    assert.ok(!makesWait(normal), JSON.stringify(normal.buttons));
});

test("it presses the real one, never an ad", () => {
  const s = nextStep(see({ buttons: all(b("DOWNLOAD NOW", { ad: true }), b("Accept all cookies"), b("Click here to continue"), b("Continue reading")) }), past());
  assert.deepEqual([s.do, s.i], ["press", 2]);
  // The one that leads out comes before those in between.
  assert.equal(nextStep(see({ buttons: all(b("Continue"), b("Get Link")) }), past()).i, 1);
  // Still counting: not yet.
  assert.equal(nextStep(see({ counting: true, buttons: all(b("Please wait 7 seconds"), b("Get Link", { off: true })) }), past()).do, "wait");
  assert.equal(nextStep(see({ scrolled: false, counting: true, buttons: all(b("Get Link", { shown: false })) }), past()).do, "scroll");
  // A link is followed in this tab, so that no new window opens.
  const go = nextStep(see({ buttons: all(b("Continue", { href: "https://other.example.net/step2" })) }), past());
  assert.deepEqual([go.do, go.url], ["go", "https://other.example.net/step2"]);
  const hash = nextStep(see({ buttons: all(b("Continue", { href: "#" })) }), past());
  assert.equal(hash.do, "press");
});

test("buttons are known by the names of their makers too", () => {
  // As on real pages: a box to start, a countdown, and then the link.
  const start = b("Tap me!", { name: "startButton" });
  const link = b("Scroll up", { name: "getmylink", shown: false });
  assert.ok(makesWait(see({ buttons: all(start, link) })));
  assert.equal(nextStep(see({ buttons: all(start, link) }), past()).i, 0);
  assert.equal(nextStep(see({ counting: true, buttons: all({ ...start, shown: false }, link) }), past()).do, "wait");
  assert.equal(nextStep(see({ buttons: all({ ...start, shown: false }, { ...link, shown: true, href: "https://next.example.org/b" }) }), past()).url, "https://next.example.org/b");
  // Between ads it is still the page's own, unless it leads elsewhere.
  assert.equal(nextStep(see({ buttons: all({ ...start, ad: true }) }), past()).do, "press");
  assert.notEqual(nextStep(see({ buttons: all({ ...start, ad: true, href: "https://ads.example/x" }) }), past()).do, "go");
  // A name does not make a sign-in, or the arrow of a gallery, a way on.
  for (const no of [b("Sign in", { name: "startButton" }), b("Accept cookies", { name: "continue" }), b("›", { name: "swiper-button-next-1" }), b("Share", { name: "share-link" })])
    assert.notEqual(nextStep(see({ buttons: all(no) }), past()).do, "press", no.name);
});

test("a button may get its address late", () => {
  const tired = past({ pressed: { "/a Skip Ad": 3 } });
  assert.equal(nextStep(see({ buttons: all(b("Skip Ad", { href: "" })) }), tired).why, "press");
  const s = nextStep(see({ buttons: all(b("Skip Ad", { href: "https://other.example.net/x" })) }), tired);
  assert.deepEqual([s.do, s.url], ["go", "https://other.example.net/x"]);
});

test("addresses inside of addresses are shortcuts", () => {
  const to = "https://files.example.net/page/7";
  const s = nextStep(see({ url: `https://blog.example.com/go?link=${b64(to)}` }), past());
  assert.deepEqual([s.do, s.url], ["go", to]);
  assert.equal(nextStep(see({ url: `https://blog.example.com/go?link=${b64(to)}` }), past({ went: [to] })).do, "wait", "not in circles");
  const step = nextStep(see({ buttons: all(b("Get link", { href: `https://ads.example.org/r?u=${b64(to)}` })) }), past());
  assert.equal(step.url, to);
  // Nobody is led into a home network.
  for (const bad of ["http://192.168.1.1/reboot", "http://localhost:8080/x", "http://10.0.0.1/", "javascript:alert(1)"]) {
    const s = nextStep(see({ url: `https://blog.example.com/go?link=${b64(bad)}`, buttons: all(b("Continue", { href: bad })) }), past());
    assert.notEqual(s.url, bad);
    assert.notEqual(s.do, "go");
  }
});

test("a person is asked where a person is needed", () => {
  const s = nextStep(see({ person: "captcha", buttons: all(b("Continue")) }), past());
  assert.deepEqual(s, { do: "ask", why: "captcha", i: 0 });
  for (const t of ["I'm not a robot", "Verify you are human", "Sign in to continue"])
    assert.notEqual(nextStep(see({ buttons: all(b(t)) }), past()).do, "press", t);
  const tired = past({ pressed: { "/a Continue": 3 } });
  assert.deepEqual(nextStep(see({ buttons: all(b("Continue")) }), tired), { do: "ask", why: "press", i: 0 });
});

test("a captcha before the way on, between fake buttons", () => {
  const bait = "https://ads.example.org/4/same";
  const held = see({ person: "captcha", checked: true, pictures: [bait, bait], buttons: all(b("Home"), b("Download", { href: bait }), b("Continue", { off: true })) });
  assert.ok(makesWait(held), "nothing counts, but it holds the way on");
  for (const other of [
    see({ person: "captcha", buttons: all(b("Continue")) }), // nothing is held
    see({ person: "captcha", buttons: all(b("Continue", { off: true, asks: true })) }), // a sign-up
    see({ person: "captcha", buttons: all(b("Send message", { off: true }), b("Sign in", { off: true })) }),
    see({ buttons: all(b("Continue", { off: true })) }), // no captcha
  ])
    assert.ok(!makesWait(other), JSON.stringify(other.buttons));
  assert.deepEqual(nextStep(held, past()), { do: "ask", why: "captcha", i: 2 }, "the real one gets the frame");
  // Solved. One try, then it is the person's button. The pictures are never pressed.
  const solved = { ...held, person: null, scrolled: false, buttons: all(b("Home"), b("Download", { href: bait }), b("Continue")) };
  const first = nextStep(solved, past());
  assert.deepEqual([first.do, first.i], ["press", 2]);
  assert.deepEqual(nextStep(solved, past({ pressed: { [first.key]: 1 } })), { do: "ask", why: "press", i: 2 });
  // Its pop-up always has the same address, and is an ad all the same.
  const popped = { ...solved, pictures: [bait], blocked: [bait, bait] };
  assert.notEqual(nextStep(popped, past({ pressed: { [first.key]: 1 } })).do, "go");
  // No scrolling away from the captcha while its button is still off.
  assert.equal(nextStep({ ...solved, buttons: held.buttons.slice(2) }, past()).do, "wait");
});

test("one picture and one word that lead to the same place are no trap", () => {
  const to = "https://files.example.net/page/7";
  assert.equal(nextStep(see({ pictures: [to], buttons: all(b("Get link", { href: to })) }), past()).url, to);
});

test("the answer to a form: what its address carries is not the goal", () => {
  const url = `https://blog.example.com/b/x1?d=${b64("https://ads.example.org/landing/").replace(/=+$/, "")}&s=e7f5`;
  assert.equal(nextStep(see({ url }), past()).do, "go");
  assert.equal(nextStep(see({ url, posted: true, counting: true, buttons: all(b("Please wait...", { off: true })) }), past()).do, "wait");
});

test("it knows when it is there, and when to give up", () => {
  const jump = see({ links: [{ url: "https://next.example.org/b", text: "", how: "jump" }] });
  assert.equal(nextStep(jump, past()).do, "wait", "the page first");
  assert.equal(nextStep(jump, past({ idle: 6 })).url, "https://next.example.org/b");
  const links = [{ url: "https://files.example.net/Old.Film.1968.mkv", text: "Old.Film.1968.mkv 1.9 GB", how: "link" }];
  assert.deepEqual(nextStep(see({ links }), past()), { do: "done", why: "files" });
  assert.equal(nextStep(see(), past({ idle: 11 })).why, "nothing");
  assert.equal(nextStep(see({ buttons: all(b("Continue")) }), past({ steps: 40 })).why, "stuck");
  // The same window twice is meant; ads change.
  const twice = see({ blocked: ["https://a.example/1", "https://b.example/x", "https://b.example/x"] });
  assert.equal(nextStep(twice, past()).url, "https://b.example/x");
  assert.notEqual(nextStep(see({ blocked: ["https://a.example/1", "https://b.example/2"] }), past()).do, "go");
});
