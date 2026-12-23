import assert from "node:assert/strict";
import { test } from "node:test";
import "../src/playlist.js";

const P = globalThis.thrustPlaylist;
const site = "https://www.youtube.com";
const L = "PLsea_1-2";

test("which address opens a list", () => {
  assert.equal(P.idOf(`${site}/playlist?list=${L}`), L);
  assert.equal(P.idOf(`${site}/watch?v=a&list=${L}&index=3`), L);
  for (const u of [`${site}/watch?v=a`, `${site}/watch?v=a&list=RDabc`, `${site}/playlist?list=%22x%22`, "nothing"]) assert.equal(P.idOf(u), "", u);
});

test("the videos of a list, out of its links", () => {
  const link = (v, n, text, more = {}) => ({ href: `${site}/watch?v=${v}&list=${L}&index=${n}&pp=x`, text, ...more });
  const all = P.read(
    [
      { href: `${site}/watch?v=one&list=${L}`, text: "Play all" },
      link("two", 2, "1:02:03\nNow playing", { thumb: "t2" }),
      link("two", 2, "The second"),
      link("one", 1, "4:05", { thumb: "t1" }),
      link("one", 1, "The first\n4:05", { title: "The first, in full" }),
      link("one", 5, "4:05"), // the same once more
      link("gone", 3, "[Deleted video]"),
      link("live", 4, "LIVE"),
      { href: `${site}/watch?v=else&list=PLother&index=1`, text: "9:99" },
      { href: `${site}/watch?v=two&list=${L}&index=2&t=158s`, text: "A chapter\n2:38" },
    ],
    L,
  );
  assert.deepEqual(all.map((v) => [v.n, v.id, v.title, v.seconds]), [
    [1, "one", "The first, in full", 245],
    [2, "two", "The second", 3723],
    [3, "gone", "[Deleted video]", 0],
    [4, "live", "LIVE", 0],
  ]);
  assert.equal(all[1].page, `${site}/watch?v=two`);
  assert.equal(all[0].thumb, "t1");
  assert.equal(P.name(all[1]), "002 - The second");
  assert.deepEqual([P.clock(3723), P.clock(65), P.clock(3.3)], ["1:02:03", "1:05", "0:03"]);
  assert.deepEqual(P.read([], L), []);
});

const video = (n) => ({ id: `v${n}`, n, title: `Film ${n}`, seconds: 60, page: "p" });
const ended = (q, key, now) => P.after(q, key, now, q.todo[0].id);
const begin = (...n) => P.begin(null, { title: "Sea", size: "hd720", items: n.map(video) }, 1);

test("one after the other, in the order of the list", () => {
  let q = begin(3, 1, 2);
  let why;
  assert.deepEqual(q.todo.map((v) => v.n), [1, 2, 3]);
  [q, why] = ended(q, "video_accepted", 2);
  assert.deepEqual([q.todo.length, q.done, why], [2, { v1: 1 }, ""]);
  [q, why] = ended(q, "keep_format", 3); // this one cannot be saved, the next one may
  assert.deepEqual([q.todo.length, q.failed[0].why, why], [1, "keep_format", ""]);
});

test("nothing is lost if it has to rest", () => {
  for (const key of ["keep_stopped", "video_disk_full", "video_missing"]) {
    const [q, why] = ended(begin(1, 2), key, 2);
    assert.deepEqual([q.todo.length, q.failed.length, why], [2, 0, key]);
  }
  // The site stops one after the other: it is not asked for all the rest.
  let [q, why] = [begin(1, 2, 3, 4, 5), ""];
  for (const n of [1, 2]) ([q, why] = ended(q, "keep_failed", n)), assert.equal(why, "");
  [q, why] = ended(q, "keep_failed", 3);
  assert.deepEqual([why, q.todo.map((v) => v.n), q.failed, q.todo[0].why], ["list_stuck", [1, 2, 3, 4, 5], [], undefined]);
});

test("choosing more later keeps what was there", () => {
  let [q] = ended(begin(1, 2), "video_accepted", 2);
  q = P.begin(q, { title: "Sea", size: "large", items: [video(4), video(2)] }, 3);
  assert.deepEqual([q.todo.map((v) => v.n), q.done, q.of], [[2, 4], { v1: 1 }, 2]);
  assert.deepEqual(P.begin(q, { title: "Sea", size: "large", items: [video(1)] }, 4).done, {}, "again, as it was wanted");
  const lists = Object.fromEntries([...Array(50)].map((_, i) => [`L${i}`, { at: i }]));
  const left = P.recent(lists);
  assert.ok(Object.keys(left).length === 40 && left.L49 && !left.L0);
});

test("what is chosen while one is on its way does not take its place", () => {
  const five = begin(5, 6);
  const q = P.begin(five, { title: "Sea", size: "hd720", items: [video(1)] }, 2);
  assert.deepEqual(q.todo.map((v) => v.n), [1, 5, 6]);
  let [now] = P.after(q, "video_accepted", 3, "v5");
  assert.deepEqual([now.todo.map((v) => v.n), now.done], [[1, 6], { v5: 1 }]);
  [now] = P.after(q, "keep_format", 3, "v5");
  assert.deepEqual([now.todo.map((v) => v.n), now.failed.map((v) => v.n)], [[1, 6], [5]]);
  [now] = P.after(q, "video_accepted", 3, "gone"); // not in the list any more
  assert.deepEqual([now.todo.length, now.done], [3, {}]);
});
