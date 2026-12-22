// node --test extension/tests/*.mjs
import assert from "node:assert/strict";
import test from "node:test";
import { add, asker, judge, playsOnly, meant, nameOf, shown, title } from "../src/media.js";

const answer = (url, type, more = {}, headers = {}) => ({
  url,
  method: "GET",
  statusCode: 200,
  type: "xmlhttprequest",
  initiator: "https://films.com",
  responseHeaders: Object.entries({ "Content-Type": type, ...headers }).map(([name, value]) => ({ name, value })),
  ...more,
});
const kind = (...a) => judge(answer(...a))?.kind ?? null;

test("what is a video, and what is only a piece of one", () => {
  assert.equal(kind("https://a.com/m.m3u8?x=1", "application/vnd.apple.mpegurl"), "stream");
  assert.equal(kind("https://a.com/list", "application/x-mpegURL; charset=utf-8"), "stream");
  assert.equal(kind("https://a.com/m.m3u8", "text/plain"), "stream"); // servers are often wrong
  assert.equal(kind("https://a.com/m.mpd", "application/dash+xml"), "dash");
  assert.equal(kind("https://a.com/film.mp4", "video/mp4", { type: "media" }), "file");
  assert.equal(kind("https://a.com/film.mkv", "application/octet-stream"), "file");
  assert.equal(kind("https://a.com/get?id=1", "audio/mpeg"), "file");
  for (const [u, t] of [
    ["https://a.com/1.ts", "video/mp2t"],
    ["https://a.com/1.m4s", "video/mp4"],
    ["https://a.com/x", "video/mp2t"],
    ["https://a.com/a.js", "text/javascript"],
    ["https://a.com/a.json", "application/json"],
    ["https://a.com/a.vtt", "text/vtt"],
    ["https://rr1.googlevideo.com/videoplayback", "video/mp4"],
  ])
    assert.equal(kind(u, t), null, u);
  assert.equal(judge(answer("https://a.com/f.mp4", "video/mp4", { statusCode: 404 })), null);
  assert.equal(judge(answer("https://a.com/f.mp4", "video/mp4", { initiator: "https://www.youtube.com" })), null);
  assert.ok(playsOnly("https://m.youtube.com/watch") && !playsOnly("https://notyoutube.com/"));
});

test("the size is that of the whole file", () => {
  const part = judge(
    answer("https://a.com/f.mp4", "video/mp4", { statusCode: 206, type: "media" }, { "Content-Range": "bytes 0-99/5000000", "Content-Length": "100" }),
  );
  assert.deepEqual([part.size, part.part], [5000000, false]);
  // A short sound of a button is no film.
  assert.equal(judge(answer("https://a.com/click.mp3", "audio/mpeg", { type: "media" }, { "Content-Length": "9000" })), null);
  const named = answer("https://a.com/x", "video/mp4", {}, { "Content-Disposition": "attachment; filename=\"a.mp4\"; filename*=UTF-8''%D9%81%D9%8A%D9%84%D9%85.mp4" });
  assert.equal(judge(named).name, "فيلم.mp4");
});

const found = (url, k = "stream", part = false) => ({ kind: k, url, type: "", size: -1, name: "", part });

test("one entry for one film", () => {
  const l = [];
  const at = { frame: 0, from: "https://films.com" };
  assert.ok(add(l, found("https://a.com/master.m3u8?t=1"), at, 1000));
  // Its sizes, its sound, and the pieces follow.
  assert.ok(!add(l, found("https://b.com/1080/list.m3u8"), at, 1800));
  assert.ok(!add(l, found("https://b.com/sound/list.m3u8"), at, 9000));
  assert.ok(!add(l, found("https://b.com/1.mp4", "file", true), at, 9500));
  assert.equal(l.length, 1);
  // Another frame has its own player; much later it is another film.
  assert.ok(add(l, found("https://c.com/list.m3u8"), { frame: 5, from: "https://c.com" }, 9600));
  assert.ok(add(l, found("https://a.com/next.m3u8"), at, 60_000));
  assert.equal(shown(l)[0].url, "https://a.com/next.m3u8");
  // The same file again, for another part of it.
  assert.ok(add(l, found("https://a.com/f.mp4?range=0-1&id=1", "file"), at, 61_000));
  assert.ok(!add(l, { ...found("https://a.com/f.mp4?range=2-9&id=1", "file"), size: 900 }, at, 62_000));
  assert.equal(l.at(-1).size, 900);
  assert.ok(add(l, found("https://a.com/f.mp4?id=2", "file"), at, 62_000));
});

test("pieces that came before their list", () => {
  const l = [];
  const at = { frame: 0, from: "https://films.com" };
  add(l, found("https://b.com/start.mp4", "file", true), at, 0);
  add(l, found("https://a.com/list.m3u8"), at, 100);
  assert.deepEqual(l.map((m) => m.kind), ["stream"]);
});

test("what the button on a video means", () => {
  const l = [];
  add(l, found("https://a.com/list.m3u8"), { frame: 3, from: "https://a.com" }, 0);
  add(l, found("https://a.com/f.mp4?x=1", "file"), { frame: 0, from: "https://a.com" }, 1);
  assert.equal(meant(l, "https://a.com/f.mp4?x=1#t=5", 0).kind, "file");
  assert.equal(meant(l, "blob:https://a.com/1", 3).kind, "stream");
  assert.equal(meant(l, "blob:https://a.com/1", 9).kind, "stream");
  assert.equal(meant([], "https://z.com/own.webm", 0).url, "https://z.com/own.webm");
  assert.equal(meant([found("https://a.com/x.mpd", "dash")], "blob:x", 0).kind, "dash");
});

// As Facebook and Instagram do it.
test("picture and sound in files of their own", () => {
  const u = "https://video.fbcdn.net/v/one.mp4?oh=1&bytestart=800&byteend=939";
  const one = judge(answer(u, "video/mp4", {}, { "Content-Length": "140" }));
  assert.deepEqual([one.url, one.size, one.part], ["https://video.fbcdn.net/v/one.mp4?oh=1", -1, true]);
  const l = [];
  const at = { frame: 0, from: "https://facebook.com" };
  for (const [n, p] of ["one", "two", "one", "three"].entries()) add(l, found(`https://f.net/${p}.mp4?oh=1`, "file", true), at, n);
  const [row, ...more] = shown(l);
  assert.deepEqual([row.kind, more.length], ["parts", 0]);
  assert.deepEqual(row.files.map((f) => f.split("/").pop()), ["two.mp4?oh=1", "one.mp4?oh=1", "three.mp4?oh=1"]);
  assert.equal(meant(l, "blob:https://facebook.com/1", 0).kind, "parts");
  const page = { title: "(5) Facebook", url: "https://www.facebook.com/", now: 0 };
  assert.equal(nameOf(row, page), "Facebook 1970-01-01 00.00");
});

test("lists inside other data", async () => {
  await import("../src/lists.js");
  const mpd = '<MPD type="static" mediaPresentationDuration="PT44.4S"><Period id="0"><BaseURL>https://a.com/v.mp4?a=1&amp;b=2</BaseURL></Period></MPD>';
  const lists = (t) => globalThis.thrustLists(t).map((x) => x.list);
  assert.deepEqual(lists(`<?xml version="1.0"?>${mpd}`), [mpd]);
  // As text in data, with and without the escapes that PHP and others write.
  const json = JSON.stringify({ a: "x\"y", list: `<?xml version="1.0"?>${mpd}`, b: 2 });
  const careful = json.replaceAll("<", "\\u003C").replaceAll("/", "\\/");
  for (const text of [json, careful, JSON.stringify({ inner: json }), JSON.stringify({ inner: careful })])
    assert.deepEqual(lists(`for(;;);${text}\n${text}`), [mpd], text.slice(0, 60));
  // The ordinary file beside it, but not those of the list itself.
  const beside = careful.replace("{", '{"hd_url":"https:\\/\\/a.com\\/hd.mp4?x=1\\u0026y=2","page":"https:\\/\\/a.com\\/w",');
  for (const text of [beside, JSON.stringify({ inner: beside })])
    assert.deepEqual(globalThis.thrustLists(text)[0].files, ["https://a.com/hd.mp4?x=1&y=2"]);
  for (const junk of ["", "no <MPD here", '"\\u003CMPD ', '{"a":"<MPD x', null, "<MPD ".repeat(3000)]) assert.deepEqual(lists(junk), []);
});

test("names", () => {
  assert.equal(title("(3) Old Film - FilmSite", "www.filmsite.com"), "Old Film");
  assert.equal(title("Old Film | 1968 - Part 2", "filmsite.com"), "Old Film | 1968 - Part 2");
  assert.equal(title("فيلم قديم – موقع", "filmsite.com"), "فيلم قديم – موقع");
  const page = { title: "Old Film - FilmSite", url: "https://filmsite.com/watch/1" };
  const file = (u, name = "") => nameOf({ ...found(u, "file"), name }, page);
  assert.equal(nameOf(found("https://a.com/master.m3u8"), page), "Old Film");
  assert.equal(file("https://a.com/Trailer%20One.mp4"), "Trailer One.mp4");
  assert.equal(file("https://a.com/Content%2Fbig_buck.mp4"), "big_buck.mp4");
  assert.equal(file("https://a.com/1080p.mp4"), "Old Film.mp4");
  assert.equal(file("https://a.com/9f86d081884c7d659a2feaa0c55ad015.mp4?x=1"), "Old Film.mp4");
  assert.equal(file("https://a.com/1.mp4", "given.mp4"), "given.mp4");
  assert.equal(asker({ from: "https://player.com" }, page), "https://player.com/");
  assert.equal(asker({ from: "https://filmsite.com" }, page), "https://filmsite.com/watch/1");
});
