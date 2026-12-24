import assert from "node:assert/strict";
import test from "node:test";
import "../src/posts.js";
const { read, inText, pick, belong, largest, name, usual } = globalThis.thrustPosts;
const find = (post, sign, kind = "video") => pick([post], { kind, ...sign })?.n ?? -1;

const cdn = (p, stp) => `https://cdn.example/v/${p}?oh=1${stp ? `&stp=${stp}` : ""}`;
const pictures = (n) => ({ candidates: [
  { url: cdn(`${n}_n.jpg`, "dst-jpg_e35_s640x640_sh2.08") }, { url: cdn(`${n}_n.jpg`, "dst-jpg_e35_tt6") }, { url: cdn(`${n}_n.jpg`, "dst-jpg_e35_s150x150") } ] });
const picture = (pk) => ({ pk, id: `POLARIS_${pk}`, media_type: 1, image_versions2: pictures(pk) });
const mpd = (n) => `<?xml version="1.0"?>\n<MPD type="static"><Period id="${n}"/></MPD>`;
const video = (pk) => ({ pk, media_type: 2, image_versions2: pictures(`cover${pk}`), video_dash_manifest: mpd(pk),
  video_versions: [{ type: 101, url: cdn(`${pk}.mp4`), width: 720, height: 1280 }, { type: 103, url: cdn(`${pk}.mp4`), width: 720, height: 1280 }] });
const several = { pk: "4057318773249292651", code: "AbC", media_type: 8, taken_at: 1797890124, user: { username: "nasa" },
  caption: { text: "Two stars,\n one  sky" }, image_versions2: pictures(1111111),
  carousel_media: [picture("1111111"), video("2222222"), video("3333333"), picture("4444444")] };

test("a post with several, wherever it lies", () => {
  const data = { require: [[{ x: { edges: [{ node: several }, { node: picture("5555555") }] } }]] };
  const all = read(data);
  assert.deepEqual(all.map((p) => [p.id, p.by, p.items.map((i) => i.kind[0]).join("")]), [["4057318773249292651", "nasa", "ivvi"], ["5555555", "", "i"]]);
  assert.equal(new URL(all[0].items[0].src).searchParams.get("stp"), "dst-jpg_e35_tt6", "the picture as it was sent in");
  assert.deepEqual(all[0].items[1].files, [{ src: cdn("2222222.mp4"), height: 720, common: true }]);
  for (const t of [JSON.stringify(data), `for (;;);${JSON.stringify(data)}`, `{"a":1}\n${JSON.stringify(data)}`]) assert.equal(inText(t).length, 2);
  for (const t of ["", "nothing", "{", null, "[".repeat(5000)]) assert.deepEqual(inText(t), []);
});

test("what is told only in part is no post", () => {
  assert.deepEqual(read({ ...several, carousel_media: undefined }), []);
  assert.deepEqual(read({ pk: "1234567", carousel_media_count: 3, image_versions2: pictures(1) }), []);
  assert.deepEqual(read({ pk: "1234567", media_type: 2, image_versions2: pictures(1) }), [], "a cover is not the video");
  assert.deepEqual(read({ ...several, carousel_media: [picture("1111111"), { pk: "2222222", media_type: 2 }] }), []);
});

test("only the one that is seen", () => {
  const [p] = read(several);
  assert.equal(find(p, { urls: [cdn("4444444_n.jpg", "dst-jpg_e35_s320x320")] }, "image"), 3, "another size of the same picture");
  assert.equal(find(p, { manifest: mpd("3333333") }), 2);
  assert.equal(find(p, { ids: ["2222222"] }), 1);
  assert.equal(find(p, { urls: ["blob:https://x/1", cdn("3333333.mp4")] }), 2);
  assert.equal(find(p, { ids: [p.id] }), -1, "that is the whole post, so nobody knows which");
  assert.equal(find(p, { urls: [cdn("9_n.jpg")], manifest: mpd("9"), ids: ["9999999"] }), -1);
  assert.equal(find(p, { urls: [cdn("cover2222222_n.jpg")] }, "image"), -1, "a cover is not a picture of the post");
  const [one] = read(video("7777777"));
  assert.equal(find(one, { ids: ["7777777"] }), 0);
});

test("the nearest one, not the neighbour", () => {
  const all = [video("7777777"), video("8888888"), several].flatMap(read);
  const which = (sign) => {
    const hit = pick(all, { kind: "video", ...sign });
    return hit && [hit.post.id, hit.n];
  };
  assert.deepEqual(which({ ids: ["8888888", "7777777"] }), ["8888888", 0]);
  assert.deepEqual(which({ ids: ["POLARIS_3333333", several.pk] }), [several.pk, 2]);
  assert.equal(which({ ids: [] }), null);
  assert.equal(which({ urls: ["blob:https://x/1"] }), null, "the page did not say, so nobody knows");
  // The same place on the page, but another film in it.
  const long = { ...clip, video: { ...clip.video, duration: 36 } };
  const later = (seconds) => pick(read(long), { kind: "video", ids: [clip.id], seconds })?.n;
  assert.deepEqual([later(36.13), later(NaN), later(61.6)], [0, 0, undefined]);
  // The same picture in a list of posts and in the post itself: the post.
  const lone = read({ ...picture("1111111"), pk: "9999999" });
  assert.equal(pick([...lone, ...all], { kind: "image", urls: [cdn("1111111_n.jpg")] }).post.id, several.pk);
});

const rate = (CodecType, Width, Height, file, DataSize) => ({ CodecType, PlayAddr: { Width, Height, DataSize, UrlList: ["", `https://v16.example/video/${file}/?tk=1`, `https://v19.example/video/${file}/?tk=1`] } });
const clip = { id: "7720734780983151885", desc: "What does a star sound like? ✨", createTime: "1797700000", author: { uniqueId: "nasa" },
  video: { playAddr: "https://v16.example/video/b/?tk=1", width: 720, height: 1280, codecType: "h264",
    bitrateInfo: [rate("h265_hvc1", 1080, 1920, "a", "900"), rate("h265_hvc1", 720, 1280, "c", "100"), rate("h264", 720, 1280, "b", "200"), rate("h264", 576, 1024, "d", "90")] } };

test("a video with rates", () => {
  const [p] = read({ props: { item: clip } });
  assert.deepEqual(p.items[0].files.map((f) => [f.height, f.common, f.src.split("/")[4]]), [[1080, false, "a"], [720, true, "b"], [576, true, "d"]]);
  assert.equal(usual(p.items[0]).height, 720, "what plays everywhere");
  assert.equal(name(p, 0), "nasa - What does a star sound like? ✨.mp4");
  assert.deepEqual(read({ id: "77207347809", video: { playAddr: "", bitrateInfo: [] } }), []);
});

test("a post of pictures with music", () => {
  const image = (n) => ({ imageWidth: 1080, imageHeight: 1920, imageURL: { urlList: [`https://p16.example/x/${n}~photo.jpeg?a=1`, `https://p19.example/x/${n}~photo.jpeg?a=2`] } });
  const [p] = read({ ...clip, video: { playAddr: "", bitrateInfo: [] }, imagePost: { images: [1, 2, 3, 4].map(image) } });
  assert.equal(p.items.length, 4);
  assert.equal(find(p, { urls: ["https://p77.example/x/3~photo.jpeg?z=9"] }, "image"), 2);
  assert.equal(name(p, 2), "nasa - What does a star sound like? ✨ (3).jpg");
});

test("names of posts", () => {
  const [p] = read(several);
  assert.equal(name(p, 0), "nasa - Two stars, one sky (1).jpg");
  assert.equal(name(p, 1), "nasa - Two stars, one sky (2)", "a list gets its ending from Thrust");
  assert.equal(name({ ...p, text: "" }, 3), "nasa - 2026-12-21 (4).jpg");
  assert.ok([...name({ ...p, text: "كلمة ".repeat(60) }, 0)].length < 100);
  const heic = { ...p, items: [{ kind: "image", paths: [], src: cdn("1.heic", "dst-webp_e35") }] };
  assert.equal(name(heic, 0), "nasa - Two stars, one sky.webp");
  const bright = { ...p, items: [{ kind: "image", paths: [], src: cdn("1.jpg", "dst-jpegr_e35_tt6") }] };
  assert.equal(name(bright, 0), "nasa - Two stars, one sky.jpg", "a JPEG for bright screens opens everywhere");
});

test("what belongs to the open page", () => {
  const post = (id, by, where = "/@nasa", code = "") => ({ id, by, where, code, items: [] });
  const all = [post("1111111", "NASA"), post("2222222", "other"), post("3333333", "friend", "/", "Code3"), post("4444444", "nasa", "/"), post("5555555", "other", "/")];
  const ids = (path, ...links) => belong(all, { path, links: new Set(links) }).map((p) => p.id[0]).join("");
  assert.equal(ids("/@nasa"), "14", "of this person, not what was loaded for later");
  assert.equal(ids("/nasa/", "Code3"), "134", "and what others made with them, if it is there");
  assert.equal(ids("/@late"), "", "their own have not come yet: strangers are no answer");
  assert.equal(ids("/"), "345", "a feed");
  assert.equal(ids("/@other/video/2222222"), "2", "one post alone");
  assert.equal(ids("/p/Code3/"), "3");
  assert.equal(ids("/search", "2222222"), "2");
});

test("the largest of a srcset", () => {
  assert.equal(largest("/a.jpg 320w, /b.jpg?x=1,2 1280w, /c.jpg 640w"), "/b.jpg?x=1,2");
  assert.equal(largest("a.png, b.png 2x"), "b.png");
  assert.equal(largest("https://x/only.jpg"), "https://x/only.jpg");
  assert.equal(largest(""), undefined);
});
