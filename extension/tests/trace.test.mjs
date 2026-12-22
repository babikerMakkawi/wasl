// node --test extension/tests/trace.test.mjs
import assert from "node:assert/strict";
import test from "node:test";
import { belongs, doomed, keyOf, keySet, mark, removal, wouldBeSent } from "../src/trace.js";

const c = (name, domain, more = {}) => ({ name, domain, path: "/", secure: true, storeId: "0", ...more });
const trace = (before, seen, hosts) => ({ before: new Set(before.map((x) => mark(keyOf(x)))), seen: new Set(seen.map(keyOf)), hosts });
const names = (all) => all.map((x) => x.name).join();

test("what came on the way goes, what was there before stays", () => {
  const mine = c("login", ".short.example");
  const visit = c("visit", "short.example");
  const ad = c("uid", ".ads.example");
  const other = c("cart", "shop.example");
  const t = trace([mine], [ad], ["short.example"]);
  assert.equal(names(doomed([mine, visit, ad, other], t, new Set())), "visit,uid");
});

test("sites that somebody uses are left alone", () => {
  const t = trace([], [c("SID", ".google.com"), c("uid", "ads.example")], ["short.example", "files.example"]);
  const all = [c("SID", ".google.com"), c("uid", "ads.example"), c("session", "files.example"), c("ab", "short.example")];
  // The way ended at files.example, and google.com is open in another tab.
  assert.equal(names(doomed(all, t, new Set(["files.example", "google.com"]))), "uid,ab");
});

test("only what that very tab was given, not everything of an ad company", () => {
  const t = trace([], [c("uid", ".ads.example")], ["short.example"]);
  assert.equal(names(doomed([c("uid", ".ads.example"), c("account", ".ads.example")], t, new Set())), "uid");
});

test("a cookie that was not sent is new only if it would have been sent", () => {
  const url = "https://www.short.example/x/page?a=1";
  const sent = (domain, more) => wouldBeSent(c("login", domain, more), url);
  assert.ok(sent(".short.example") && sent("www.short.example", { hostOnly: true, sameSite: "lax", path: "/x" }));
  assert.ok(!sent(".short.example", { sameSite: "strict" }), "held back from links of other sites");
  assert.ok(!sent(".short.example", { path: "/account" }) && !sent(".short.example", { path: "/x/pa" }));
  assert.ok(!sent("short.example", { hostOnly: true }) && !sent("other.example"));
  assert.ok(!sent(".short.example", { partitionKey: { topLevelSite: "https://b.example" } }));
  assert.ok(!wouldBeSent(c("login", "a.example"), "http://a.example/"), "secure, and the page is not");
});

test("the lines of servers are understood", () => {
  const url = "https://a.ads.example/x/y.gif";
  assert.equal(keySet("uid=1; Domain=.Ads.example; Path=/; Secure", url), "uid|ads.example|/");
  assert.equal(keySet("uid=1", url), "uid|a.ads.example|/x");
  assert.equal(keySet("uid=a=b; path=relative", "https://a.example/"), "uid|a.example|/");
  assert.equal(keySet("nonsense", url), null);
  assert.equal(keySet("a=b", "no address"), null);
  assert.ok(belongs(c("x", ".short.example"), "www.short.example"));
  assert.ok(!belongs(c("x", "myshort.example"), "short.example"));
});

test("cookies in a drawer of their own are found again", () => {
  const p = { topLevelSite: "https://short.example" };
  assert.deepEqual(removal(c("cf", ".ads.example", { path: "/a", partitionKey: p })), { url: "https://ads.example/a", name: "cf", storeId: "0", partitionKey: p });
  assert.equal(removal(c("x", "a.example", { secure: false })).url, "http://a.example/");
});
