// The extension in a real Chrome (or Brave, Edge: set CHROME to its program), against the tricks of serve.mjs. It starts a
// Chrome of its own with an empty profile and no window; yours is not touched.
//   node extension/tricks/chrome.mjs [folder for pictures]
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, rmdirSync, writeFileSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { nap, start, until } from "./drive.mjs";
import { serve, truth } from "./serve.mjs";

const web = await serve();
const real = truth(web.port);
const { profile, send, targets, Tab, stop, forget } = start();

let failed = false;
const only = process.env.THRUST_ONLY && new RegExp(process.env.THRUST_ONLY); // "click|Chrome"
async function test(name, f) {
  if (only && !only.test(name)) return;
  try {
    await f();
    console.log(`ok   ${name}`);
  } catch (e) {
    failed = true;
    console.log(`FAIL ${name}\n     ${e.stack}`);
  }
}

try {
  let path = fileURLToPath(new URL("../src", import.meta.url));
  // Another Thrust than the installed one, under another name: THRUST_HOST=com.thrust.test
  if (process.env.THRUST_HOST) {
    const copy = join(profile, "extension");
    cpSync(path, copy, { recursive: true });
    path = copy;
    const worker = join(copy, "background.js");
    writeFileSync(worker, readFileSync(worker, "utf8").replace("com.thrust.host", process.env.THRUST_HOST));
  }
  const { id } = await send("Extensions.loadUnpacked", { path });
  const site = `http://films.localhost:${web.port}/`;
  const ads = async () => (await targets()).filter((t) => t.type === "page" && t.url.includes("ads.localhost"));

  let films = await Tab.at(site);
  await nap(300);
  const popup = await Tab.at(`chrome-extension://${id}/popup.html`);
  const ask = (m) => popup.run(`chrome.runtime.sendMessage(${JSON.stringify(m)})`);
  const tabOf = (url) => popup.run(`chrome.tabs.query({}).then((a) => a.find((t) => t.url === ${JSON.stringify(url)})?.id)`);
  let list;

  await test("the links of a page full of tricks", async () => {
    web.seen.length = 0;
    assert.equal(await ask({ do: "scan", tab: await tabOf(site) }), true);
    const t = await until("the list", async () => (await targets()).find((t) => t.url.includes("links.html")));
    list = await Tab.of(t.targetId);
    await until("rows", () => list.run("document.querySelectorAll('li').length > 5"));
    const at = (group) => list.run(`[...document.querySelectorAll('#${group} .name')].map((n) => n.title)`);
    const [files, maybe, traps] = [await at("files"), await at("maybe"), await at("ads")];
    for (const k of ["direct", "wrapped", "reversed", "data", "script", "text", "magnet"])
      assert.ok(files.some((u) => u === real[k]), `${k} is missing: ${files.join("\n")}`);
    assert.equal(files.length, 7, files.join("\n"));
    for (const p of ["/c/1", "/wait", "/meta", "/human"]) assert.ok(maybe.some((u) => u.endsWith(p)), `${p}: ${maybe}`);
    assert.equal(maybe.length, 4, maybe.join("\n"));
    for (const p of ["/offer?id=1", "/setup-manager.exe", "/sheet", "/x", "/offer?id=3"])
      assert.ok(traps.some((u) => u.endsWith(p)), `${p} is not seen as a trap: ${traps}`);
    assert.deepEqual(web.seen, [], "nothing may be visited before somebody asks");
    await list.picture("links");
  });

  await test("behind the pages in between", async () => {
    const find = async (end) => {
      await list.run(`[...document.querySelectorAll('#maybe li')].find((l) => l.querySelector('.name').title.endsWith('${end}')).querySelector('.acts button').click()`);
    };
    for (const [end, k] of [["/c/1", "chain"], ["/wait", "timer"], ["/meta", "meta"]]) {
      await find(end);
      await until(k, () => list.run(`[...document.querySelectorAll('#files .name')].some((n) => n.title === ${JSON.stringify(real[k])})`));
    }
    await find("/human");
    await until("the captcha note", () => list.run("!!document.querySelector('#maybe .note') && document.querySelectorAll('#maybe .acts button').length === 2"));
    const chosen = await list.run("[...document.querySelectorAll('#files input:checked')].length");
    assert.equal(chosen, 3, "what was found is chosen already");
    assert.ok(await list.run("[...document.querySelectorAll('#files .facts')].some((f) => f.textContent.includes('2.86 MB'))"), "the size is known");
    await list.picture("links-found");
  });

  const thrust = await ask({ do: "hello" });
  if (!thrust) await test("without Thrust it says so, and nothing is lost", async () => {
    await list.run("document.getElementById('send').click()");
    await until("the message", () => list.run("document.getElementById('told').className === 'bad'"), 70_000);
    assert.equal(await list.run("document.querySelectorAll('#files input:checked').length"), 3);
  });

  // Is Thrust connected on this computer? Then all the way into its list. A window
  // opens for a moment. THRUST_REAL=1 asks for it.
  if (thrust && process.env.THRUST_REAL)
    await test("the real Thrust gets them, in a list of its own", async () => {
      const home = join(profile, "thrust");
      mkdirSync(home, { recursive: true });
      const settings = { dir: join(profile, "files"), watch_clipboard: false };
      writeFileSync(join(home, "state.json"), JSON.stringify({ settings, list: { next_id: 0, items: [] } }));
      await list.run("document.getElementById('send').click()");
      await until("the answer", () => list.run("/3/.test(document.getElementById('told').textContent) && !document.getElementById('told').className"), 30_000);
      const state = JSON.parse(readFileSync(join(home, "state.json")));
      const got = state.list.items.map((i) => i.link).sort();
      assert.deepEqual(got, [real.chain, real.timer, real.meta].sort());
      const [g, ...more] = state.list.groups;
      assert.ok(g.name && !g.dir && !more.length && state.list.items.every((i) => i.group === g.id), "one group");
      await list.run("document.querySelectorAll('#files input')[3].click()"); // the magnet link
      await list.run("document.getElementById('send').click()");
      await until("the second answer", () => list.run("/1/.test(document.getElementById('told').textContent)"));
      await list.picture("links-sent");
    });

  /** The middle of our round button on a video. */
  const spot = (tab) =>
    tab.run("(() => { const e = [...document.documentElement.children].find((e) => e.style.zIndex === '2147483647' && e.style.display === 'block'); const r = e.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()");
  // In the list of sizes under the button, from the middle of the button on.
  const ROW = (n) => 74 + 29.5 * n;
  await test("files of other sizes beside the one that plays", async () => {
    const at = `http://films.localhost:${web.port}/beside`;
    const t = await Tab.at(at);
    const tab = await tabOf(at);
    await until("the video", async () => (await ask({ do: "videos", tab })).length);
    const url = at.replace("beside", "1080p.mp4");
    const all = await ask({ do: "sizes", tab, kind: "file", url });
    const short = (u) => u.split("/").pop();
    assert.deepEqual(all.map((s) => [s.height, s.common, short(s.src)]), [[2160, false, "4k.webm"], [1080, true, "1080p.mp4"], [720, true, "720p.mp4"]]);
    await t.close();
  });
  await test("the round button keeps off other buttons, and can be moved", async () => {
    const at = `http://films.localhost:${web.port}/controls`;
    const open = async () => {
      const t = await Tab.at(at);
      await until("the video", async () => (await ask({ do: "videos", tab: await tabOf(at) })).length);
      for (const x of [300, 306, 312]) {
        await t.move(x, 200);
        await nap(350);
      }
      return t;
    };
    let t = await open();
    const r = await t.run("(() => { const r = v.getBoundingClientRect(); return [r.x, r.y, r.width, r.height]; })()");
    const [x, y] = await spot(t);
    await t.picture("video-round");
    // Sound is at the left and a menu at the right, both at the top.
    const over = await t.run(`[...document.querySelectorAll("button,input")].some((b) => { const r = b.getBoundingClientRect(); return ${x} + 20 > r.left && ${x} - 20 < r.right && ${y} + 20 > r.top && ${y} - 20 < r.bottom; })`);
    assert.ok(!over, `it lies on a button, at ${x}, ${y}`);
    const mouse = (type, x, y, buttons) => send("Input.dispatchMouseEvent", { type, x, y, button: "left", buttons, clickCount: 1 }, t.session);
    await mouse("mouseMoved", x, y, 0);
    await mouse("mousePressed", x, y, 1);
    for (let i = 1; i <= 6; i++) await mouse("mouseMoved", x + ((420 - x) * i) / 6, y + ((260 - y) * i) / 6, 1);
    await mouse("mouseReleased", 420, 260, 0);
    await nap(300);
    const there = await spot(t);
    assert.ok(Math.abs(there[0] - 420) < 3 && Math.abs(there[1] - 260) < 3, `moved to ${there}`);
    assert.equal(await t.run("window.pressed ?? 0"), 0, "nothing of the page was pressed");
    // It stays inside of the video, however far somebody pulls.
    await mouse("mousePressed", ...there, 1);
    await mouse("mouseMoved", 1100, 700, 1);
    await mouse("mouseReleased", 1100, 700, 0);
    await nap(300);
    const [fx, fy] = await spot(t);
    assert.ok(fx <= r[0] + r[2] && fy <= r[1] + r[3], `${fx}, ${fy} in ${r}`);
    await t.close();
    t = await open();
    const again = await spot(t);
    assert.ok(Math.abs(again[0] - fx) < 3 && Math.abs(again[1] - fy) < 3, "the site remembers it");
    await t.close();
    await popup.run("chrome.storage.local.remove('place')");
  });

  await test("videos that play in a page", async () => {
    const videos = async (tab) => ask({ do: "videos", tab: await tabOf(tab) });
    const at = (p) => `http://films.localhost:${web.port}${p}`;
    const film = await Tab.at(at("/watch"));
    await until("the player", () => film.run("window.done === true"));
    const found = await until("the video", async () => (await videos(at("/watch"))).length && videos(at("/watch")));
    // One film: not its sizes, and none of its pieces.
    assert.deepEqual(found.map((v) => [v.kind, new URL(v.url).pathname, v.save]), [
      ["stream", "/stream/master.m3u8", "Old Film, part 1"],
    ]);
    const tab = await tabOf(at("/watch"));
    assert.equal(await popup.run(`chrome.action.getBadgeText({ tabId: ${tab} })`), "1");
    const small = await Tab.at(`chrome-extension://${id}/popup.html#${tab}`);
    await until("a row in the popup", () => small.run("document.querySelectorAll('#videos li button').length === 1"));
    assert.equal(await small.run("document.querySelector('#videos b').textContent"), "Old Film, part 1");
    await small.picture("popup-video");
    await small.close();
    const plain = await Tab.at(at("/plain"));
    const [file] = await until("the file", async () => {
      const v = await videos(at("/plain"));
      return v.length && v;
    });
    assert.deepEqual([file.kind, file.size, file.save], ["file", 3_000_000, "Home video.mp4"]);
    // A new page in the same tab has nothing of the old one.
    await plain.run(`location.href = ${JSON.stringify(at("/about"))}`);
    await until("an empty list", async () => (await videos(at("/about"))).length === 0);
    await plain.close();

    // The button, also when the player has its own layer over the video.
    await film.move(300, 250);
    await nap(700);
    await film.move(304, 254);
    const shown = () => film.run("[...document.documentElement.children].some((e) => e.style.zIndex === '2147483647' && e.style.display === 'block')");
    await until("the button", shown);
    await film.picture("video-button");
    await film.close();
  });

  await test("films that only their page knows", async () => {
    const at = (p) => `http://films.localhost:${web.port}${p}`;
    const videos = async (u) => ask({ do: "videos", tab: await tabOf(u) });
    const rows = (v) => v.map((x) => [x.kind, x.save]);
    const t = await Tab.at(at("/social/1"));
    await until("the player", () => t.run("window.done === true"));
    assert.deepEqual(rows(await videos(at("/social/1"))), [["film", "Our holiday"]]);
    // The next film comes as data, without a new page.
    await t.run("next()");
    await until("the next film", () => t.run("window.done === true && v.duration > 9"));
    const second = await until("its list", async () => {
      const v = await videos(at("/social/2"));
      return v[0]?.kind === "film" && v;
    });
    assert.deepEqual(rows(second), [["film", "The second one"]]);
    await t.close();
    const loose = await Tab.at(at("/social/loose"));
    await until("the player", () => loose.run("window.done === true"));
    const [parts, ...more] = await videos(at("/social/loose"));
    assert.deepEqual([parts.kind, parts.files.length, more.length], ["parts", 2, 0]);
    assert.ok(parts.files.every((f) => !f.includes("byte")), parts.files.join("\n"));
    await loose.close();
  });

  const feedAt = `http://films.localhost:${web.port}/feed`;
  const buttonThere = (t) => t.run("[...document.documentElement.children].some((e) => e.style.zIndex === '2147483647' && e.style.display === 'block')");
  const hover = async (t, x, y) => {
    await t.move(x, y);
    await nap(500);
    await t.move(x + 4, y + 4);
    await nap(500);
  };
  await test("a feed: always the one that plays, and posts with several", async () => {
    const t = await Tab.at(feedAt);
    await until("the feed", () => t.run("window.done === true"));
    const tab = await tabOf(feedAt);
    const now = async () => (await ask({ do: "videos", tab })).map((v) => [v.kind, v.save, v.film.src?.split("/").pop().split("?")[0]]);
    assert.deepEqual(await now(), [["post", "maker - Clip number 2.mp4", "clip-2.mp4"]], "both are equally long");
    const [clip] = await ask({ do: "videos", tab });
    const sizes = await ask({ do: "sizes", tab, kind: "post", film: clip.film });
    assert.deepEqual(sizes.map((s) => [s.height, s.common]), [[1080, false], [720, true], [540, true]]);
    await t.run("two.querySelector('video').pause(); one.querySelector('video').play()");
    assert.deepEqual((await now())[0], ["post", "maker - Clip number 1.mp4", "clip-1.mp4"]);
    // The video in the row, when it plays there.
    await t.run("one.querySelector('video').pause(); swipe(1); film.querySelector('video').play()");
    assert.deepEqual(await now(), [["post", "sky - Three things (2).mp4", "clip-3.mp4"], ["posts", "All 3", undefined]]);
    const [, all] = await ask({ do: "videos", tab });
    assert.deepEqual(all.film.all.map((f) => f.name), ["sky - Three things (1).png", "sky - Three things (2).mp4", "sky - Three things (3).png"]);
    assert.ok(all.film.all[0].src.endsWith("stp=dst-png_e35"), "the picture as it was sent in");
    // A picture under the mouse, but nothing beside the row, where the next one is cut off.
    await t.run("swipe(0)");
    await hover(t, 400, 330);
    assert.equal(await buttonThere(t), false, "the next picture cannot be seen there");
    await hover(t, 150, 350);
    assert.equal(await buttonThere(t), true);
    const [x, y] = await spot(t);
    await t.click(x, y);
    await nap(400);
    await t.picture("post-menu");
    // One that came later, as data.
    await t.run("more()");
    await nap(300);
    await t.run("document.querySelectorAll('.card').forEach((c) => c.remove())");
    assert.deepEqual(await now(), [["post", "sky - One more.png", "pic-4_n.png"]]);
    await t.close();
  });

  /** The gallery lies in a closed box; only our own scripts can look inside. */
  const inGallery = (tab, f) =>
    popup.run(`chrome.scripting.executeScript({ target: { tabId: ${tab} }, func: (f) => {
      const root = globalThis.thrustGallery?.root;
      const all = [...(root?.querySelectorAll("button") ?? [])];
      const b = all.find((b) => f && b.textContent.startsWith(f));
      const r = b?.getBoundingClientRect();
      return { at: r && [r.x + r.width / 2, r.y + r.height / 2], words: all.filter((b) => !b.classList.contains("tile")).map((b) => b.textContent),
        tiles: [...(root?.querySelectorAll(".tile") ?? [])].filter((b) => !b.hidden).map((b) => (b.getAttribute("aria-pressed") === "true" ? "+" : "") + b.getAttribute("aria-label")), note: root?.querySelector("footer p").textContent };
    }, args: [${JSON.stringify(f ?? "")}] }).then((a) => a[0].result)`);
  const profileAt = `http://films.localhost:${web.port}/@maker`;
  const openGallery = async () => {
    const t = await Tab.at(profileAt);
    await until("the page", () => t.run("window.done === true"));
    const tab = await tabOf(profileAt);
    assert.equal(await ask({ do: "gallery", tab }), true);
    await until("the gallery", async () => (await inGallery(tab)).tiles.length);
    const click = async (words) => {
      const { at } = await inGallery(tab, words);
      assert.ok(at, words);
      await t.click(...at);
      await nap(250);
    };
    return { t, tab, click };
  };
  await test("all videos and pictures of a page, to choose from", async () => {
    const { t, tab, click } = await openGallery();
    const now = () => inGallery(tab);
    const first = (await now()).tiles;
    assert.deepEqual(first, ["Video maker - Clip number 1.mp4", "Picture maker - Three things (1).png", "Video maker - Three things (2).mp4",
      "Picture maker - Three things (3).png", "Picture "], "nothing of the stranger, and no covers");
    await click("Tick all pictures");
    assert.ok((await now()).words.includes("Download (3)"));
    // More comes only when the page is scrolled; new pictures are ticked, too.
    await click("Load more");
    await until("the end of the page", async () => (await now()).note.startsWith("The page shows no more"), 30_000);
    const all = await now();
    assert.equal(all.tiles.length, 7, all.tiles.join("\n"));
    assert.ok(all.tiles.includes("Video maker - Clip number 2.mp4") && all.tiles.includes("+Picture maker - One more.png"));
    assert.ok(all.words.includes("Download (4)"));
    // Two numbers in one paragraph are no countdown, so nobody has called the shield. And if
    // it comes: what is late, on top of all and beside the page can also be our own.
    const inPage = (x) => popup.run(`chrome.scripting.executeScript({ target: { tabId: ${tab} }, ${x} }).then((a) => a[0].result)`);
    assert.equal(await inPage("func: () => !!globalThis.thrustShieldPage"), false);
    await inPage('files: ["boxes.js", "shield-page.js"]');
    await nap(600);
    assert.deepEqual(await inPage("func: () => { const b = globalThis.thrustGallery.box; return [b.isConnected, getComputedStyle(b).pointerEvents]; }"), [true, "auto"]);
    await t.picture("gallery");
    await click("Videos 3");
    assert.equal((await now()).tiles.length, 3);
    await click("Tick all videos");
    assert.ok((await now()).words.includes("Download (7)"));
    await click("Tick all videos");
    await click("All 7");
    await send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 }, t.session);
    await until("it is closed, and the page where it was", () => t.run("scrollY === 0"));
    await t.close();
  });

  // ---- playlists of sites whose videos come only into their player
  const listAt = `http://played.localhost:${web.port}/playlist?list=PLsea`;
  /** The small sign in the corner; its box is closed, so only where it is can be seen. */
  const chip = (t) => t.run("(() => { const e = [...document.documentElement.children].find((e) => e.style.zIndex === '2147483646'); const r = e?.getBoundingClientRect(); return r?.width ? [r.x, r.y + r.height / 2, r.width] : null; })()");
  const pressed = async (t, tab, words) => {
    const { at } = await inGallery(tab, words);
    assert.ok(at, words);
    await t.click(...at);
    await nap(250);
  };
  await test("a playlist is noticed, and all of it can be chosen", async () => {
    const t = await Tab.at(listAt);
    const tab = await tabOf(listAt);
    assert.ok(await until("the sign", () => chip(t)));
    await t.picture("list-sign");
    assert.equal(await ask({ do: "gallery", tab }), true);
    const now = () => inGallery(tab);
    await until("the videos", async () => (await now()).tiles.length);
    assert.deepEqual((await now()).tiles, ["Video The first wave", "Video [Deleted video]", "Video Behind glass", "Video الموجة الثانية: 1/2"]);
    // All means all, and not only what the page has shown until now.
    await pressed(t, tab, "Tick all videos");
    await until("the rest of the list", async () => (await now()).words.includes("Download (4)"), 30_000);
    assert.equal((await now()).tiles.filter((x) => x.startsWith("+")).length, 4, "what is gone cannot be ticked");
    await until("the end", async () => (await now()).words.some((w) => w.startsWith("Load more")), 30_000);
    await t.picture("list-panel");
    await t.close();
    // From a video that plays in such a list, and from Thrust itself.
    const film = listAt.replace("playlist?", "watch?v=a&");
    const one = await Tab.at(film);
    assert.equal(await ask({ do: "gallery", tab: await tabOf(film) }), true);
    const other = await until("the list in a tab of its own", async () => (await targets()).find((x) => x.type === "page" && x.url === listAt));
    const opened = await tabOf(listAt);
    await until("its videos, by themselves", async () => (await inGallery(opened)).tiles.length === 4);
    await send("Target.closeTarget", { targetId: other.targetId });
    await one.close();
  });

  // ---- pages that make people wait
  const walker = async (url) => popup.run(`chrome.tabs.query({}).then((a) => a.find((t) => t.url === ${JSON.stringify(url)})?.id)`);
  const w = (host, n) => `http://${host}.localhost:${web.port}/w/${n}`;
  /** The page may open once more just after its first frames. */
  const framedFor = async (tab) => {
    const there = () => tab.run("document.readyState === 'complete' && go.style.outline.includes('3px')");
    await until("the frames", there, 12_000);
    await nap(900);
    await until("the frames, and they stay", there, 12_000);
  };
  /** As if it had never led anybody. What the last tab has learned is written down first. */
  const newcomer = async () => {
    await nap(600);
    await popup.run("chrome.storage.local.set({ gentle: [], way: [] })");
  };
  const bar = (tab) => tab.run("[...document.documentElement.children].some((e) => e.style.zIndex === '2147483647')");
  await test("jump to file: four waiting pages, one press, no ad", async () => {
    web.seen.length = 0;
    const t = await Tab.at(w("wait", 1));
    const began = Date.now();
    assert.equal(await ask({ do: "jump", tab: await walker(w("wait", 1)) }), true);
    await until("the second page", () => t.run("location.pathname === '/w/2'"), 12_000);
    const first = Date.now() - began;
    await until("the third page", () => t.run("location.pathname === '/w/3'"), 15_000);
    const second = Date.now() - began;
    await until("the end", () => t.run("location.pathname === '/w/end'"), 30_000);
    console.log(`     10 s became ${(first / 1000).toFixed(1)}, 15 s became ${((second - first) / 1000).toFixed(1)}, all together ${((Date.now() - began) / 1000).toFixed(1)}`);
    assert.ok(first < 9000 && second - first < 12_000, "countdowns run faster");
    await until("the file is named", () => bar(t));
    await nap(900);
    await t.picture("way-end");
    assert.deepEqual(web.seen.filter((s) => s.startsWith("ads.")), [], "no ad was opened");
    assert.equal(web.seen.filter((s) => s.includes("/w/ask")).length, 2, "once too early, once in time");
    assert.deepEqual((await ads()).map((x) => x.url), []);
    await t.close();
    // It knows these sites now, and begins by itself.
    const known = await popup.run("chrome.storage.local.get('way').then((s) => s.way)");
    assert.deepEqual(known.filter((h) => h !== "films.localhost").sort(), ["blog.localhost", "wait.localhost"]);
    const again = await Tab.at(w("wait", 1));
    await until("by itself", () => again.run("location.pathname !== '/w/1'"), 15_000);
    await again.close();
  });
  await test("it offers itself on waiting pages only", async () => {
    await newcomer();
    const shop = await Tab.at(w("shop", "shop"));
    const t = await Tab.at(w("other", 1));
    await until("the offer", () => bar(t), 8000);
    await t.picture("way-offer");
    await nap(4500);
    assert.ok(!(await bar(shop)), "a sale with a clock is not a waiting page");
    assert.equal(await t.run("location.pathname"), "/w/1", "nothing moves before somebody asks");
    await shop.close();
    await t.close();
  });
  await test("a captcha stays with the person, then it goes on", async () => {
    const t = await Tab.at(w("wait", "human"));
    await ask({ do: "jump", tab: await walker(w("wait", "human")) });
    await nap(3500);
    assert.equal(await t.run("location.pathname"), "/w/human");
    assert.equal(await t.run("window.early"), undefined, "it was not even pressed");
    await t.picture("way-captcha");
    await t.run("document.querySelector('textarea').value = 'solved by a person'");
    await until("the end", () => t.run("location.pathname === '/w/end'"), 12_000);
    await t.close();
  });
  await test("a captcha in a closed box, fake buttons, and a button for people only", async () => {
    await newcomer();
    const join = await Tab.at(w("shop", "join"));
    const offered = await Tab.at(w("other", "gate"));
    await until("the offer", () => bar(offered), 8000);
    await nap(2500);
    assert.ok(!(await bar(join)), "a sign-up is no waiting page");
    await join.close();
    await offered.close();
    web.seen.length = 0;
    const t = await Tab.at(w("wait", "gate"));
    await ask({ do: "jump", tab: await walker(w("wait", "gate")) });
    const framed = () => t.run("[...document.querySelectorAll('*')].filter((e) => e.style.outline?.includes('3px')).map((e) => e.id || e.parentElement.id)");
    const seen = (id) => t.run(`(() => { const r = document.getElementById("${id}").getBoundingClientRect(); return r.height > 0 && r.top >= 0 && r.bottom <= innerHeight; })()`);
    await until("the frames", async () => (await framed()).length === 2, 12_000);
    assert.deepEqual(await framed(), ["box", "go"], "the captcha and the real button");
    assert.ok((await seen("box")) && (await seen("go")), "both can be seen");
    await t.picture("way-gate");
    await nap(1500);
    assert.equal(await t.run("window.byScript"), undefined, "nothing was pressed before");
    await t.run("solve()");
    await until("the person's button", async () => (await t.run("window.byScript")) === 1 && (await framed()).join() === "go", 8000);
    await nap(2500);
    assert.equal(await t.run("window.byScript"), 1, "one try, no more");
    await t.click(...(await t.middle("#go")));
    await until("the answer", () => t.run("location.pathname === '/w/given'"));
    await until("the end", () => t.run("location.pathname === '/w/end'"), 20_000);
    assert.deepEqual(web.seen.filter((s) => s.startsWith("ads.")), [], "no ad was opened");
    assert.equal(web.seen.filter((s) => s.includes("/w/ask")).length, 1, "asked once, in time");
    assert.equal(web.seen.filter((s) => s.includes("/w/given")).length, 1, "the captcha was solved once");
    assert.deepEqual((await ads()).map((x) => x.url), []);
    await t.close();
  });
  await test("every click wants to open ads, and none comes", async () => {
    await newcomer();
    web.seen.length = 0;
    const t = await Tab.at(w("wait", "swarm"));
    await ask({ do: "jump", tab: await walker(w("wait", "swarm")) });
    await framedFor(t);
    const pages = async () => (await targets()).filter((x) => x.type === "page").length;
    const before = await pages();
    assert.ok((await t.run("counted")) < 1e5, "stopping all timers does not take for ever");
    for (const what of ["#empty", "#empty", "img", "#words"]) {
      await t.click(...(await t.middle(what)));
      await nap(900);
      assert.equal(await t.run("location.pathname"), "/w/swarm", `${what}: the page stays`);
    }
    await t.picture("way-swarm");
    assert.ok((await t.run("tries.length")) >= 2, "the page really tried");
    await t.run("solve()");
    await nap(300);
    if ((await t.run("location.pathname")) === "/w/swarm") await t.click(...(await t.middle("#go")));
    await until("the end", () => t.run("location.pathname === '/w/end'"), 12_000);
    await nap(800);
    assert.deepEqual(web.seen.filter((s) => s.startsWith("ads.") || s.includes("popad")), [], "no ad was opened");
    assert.equal(await pages(), before, "and no tab");
    await t.close();
  });
  await test("a false captcha over the real button goes away, a real one stays", async () => {
    await newcomer();
    const t = await Tab.at(w("wait", "robot"));
    await ask({ do: "jump", tab: await walker(w("wait", "robot")) });
    await framedFor(t);
    await until("both false ones", () => t.run("came === 2"), 12_000);
    await nap(1600);
    const onTop = () => t.run("(() => { const r = go.getBoundingClientRect(); return document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2).id; })()");
    assert.equal(await onTop(), "go", "nothing lies over the button");
    assert.equal(await t.run("Notification.requestPermission()"), "denied");
    assert.equal(await t.run("navigator.clipboard.writeText('powershell -enc x').then(() => 'written', (e) => e.name)"), "NotAllowedError");
    // As on a real page: a frame written by a script, see-through, over the whole window.
    // And a small false notification. The question about cookies is the person's.
    await t.run("sheet(); corner(); cookies()");
    await nap(1600);
    assert.deepEqual(await t.run("['sheet', 'corner', 'cookies'].map((id) => !!document.getElementById(id))"), [false, false, true]);
    assert.notEqual(await t.run("getComputedStyle(document.body).overflow"), "hidden", "the page can be scrolled again");
    await t.run("document.getElementById('cookies').remove(); challenge()");
    await nap(1600);
    assert.ok(await t.run("document.getElementById('challenge').offsetHeight > 0"), "a person has to solve this one");
    await t.run("solve()");
    await until("the end", () => t.run("location.pathname === '/w/end'"), 12_000);
    await t.close();
  });
  await test("an article with a box to start, and a link that wants a new tab", async () => {
    await newcomer();
    web.seen.length = 0;
    const t = await Tab.at(w("wait", "article"));
    await until("the offer", () => bar(t), 9000);
    await ask({ do: "jump", tab: await walker(w("wait", "article")) });
    await until("the end, in the same tab", () => t.run("location.pathname === '/w/end'"), 25_000);
    assert.deepEqual(web.seen.filter((s) => s.startsWith("ads.")), []);
    await t.close();
  });
  await test("cookies of the way are gone at its end, all others stay", async () => {
    await newcomer();
    const of = async (host) => (await popup.run(`chrome.cookies.getAll({ partitionKey: {} }).then((a) => a.filter((c) => c.domain === "${host}.localhost").map((c) => c.name))`)).sort();
    await popup.run("chrome.cookies.getAll({ partitionKey: {} }).then((a) => Promise.all(a.map((c) => chrome.cookies.remove({ url: (c.secure ? 'https://' : 'http://') + c.domain + c.path, name: c.name, ...(c.partitionKey && { partitionKey: c.partitionKey }) }))))");
    // Somebody has used the ad company's site, and another one, before.
    for (const h of ["track", "shop"]) await (await Tab.at(`http://${h}.localhost:${web.port}/used`)).close();
    assert.deepEqual(await of("track"), ["before"]);
    const old = (await targets()).map((x) => x.targetId);
    await ask({ do: "walk", url: w("crumb", "crumbs") });
    const t = await Tab.of((await until("its tab", async () => (await targets()).find((x) => x.type === "page" && !old.includes(x.targetId)))).targetId);
    // Brave takes none from ad companies in the first place.
    const brave = await popup.run("!!navigator.brave");
    await until("cookies", async () => (await of("crumb")).length === 2 && (brave || (await of("track")).includes("uid")), 8000);
    await until("the end", () => t.run("location.pathname === '/w/end'"), 15_000);
    await until("no trace of the waiting page", async () => (await of("crumb")).length === 0, 10_000);
    assert.deepEqual(await of("track"), ["before"], "only what came on the way");
    assert.deepEqual(await of("shop"), ["before"]);
    assert.deepEqual(await of("goal"), ["visit"], "where it ends is what the person wanted");
    await t.picture("way-crumbs");
    await t.close();
    await nap(700);
    assert.deepEqual(await of("goal"), ["visit"]);
    // It begins by itself now. Stopped in the middle, the rest goes with the tab.
    const again = await Tab.at(w("crumb", "crumbs"));
    await until("it leads", () => bar(again), 8000);
    await nap(500);
    assert.ok(brave || (await of("track")).includes("uid"), "the ad company was there again");
    await again.close();
    await until("all gone", async () => (await of("crumb")).length === 0 && (await of("track")).join() === "before", 10_000);
    assert.deepEqual(await of("shop"), ["before"]);
  });
  await test("a sign-in from before stays, also where it is not shown to the site", async () => {
    await newcomer();
    const of = async () => await popup.run(`chrome.cookies.getAll({ domain: "crumb.localhost" }).then((a) => a.map((c) => c.name))`);
    // A browser holds back a strict cookie from somebody who comes over a link.
    for (const kind of ["strict", "lax"]) {
      for (const name of await of()) await popup.run(`chrome.cookies.remove({ url: "http://crumb.localhost:${web.port}/", name: "${name}" })`);
      await popup.run(`chrome.cookies.set({ url: "http://crumb.localhost:${web.port}/", name: "login", value: "me", sameSite: "${kind}", expirationDate: Date.now() / 1000 + 9999 })`);
      const t = await Tab.at(`http://shop.localhost:${web.port}/used`);
      await t.run(`setTimeout(() => (location.href = "${w("crumb", "crumbs")}"), 50), 1`);
      await until("the waiting page", () => t.run("location.pathname === '/w/crumbs' && !!document.querySelector('#go')"), 8000);
      await ask({ do: "jump", tab: await walker(w("crumb", "crumbs")) }).catch(() => {});
      await until("the end", () => t.run("location.pathname === '/w/end'"), 20_000);
      await nap(1500);
      await t.close();
      await nap(500);
      assert.ok((await of()).includes("login"), kind);
    }
  });
  await test("a person can still open a tab on purpose", async () => {
    const t = await Tab.at(w("wait", "gate"));
    await ask({ do: "jump", tab: await walker(w("wait", "gate")) });
    await framedFor(t);
    await t.run("document.body.insertAdjacentHTML('afterbegin', '<a id=mine href=\"http://films.localhost:' + location.port + '/on-purpose\">About us</a>'); scrollTo(0, 0)");
    const [x, y] = await t.middle("#mine");
    for (const type of ["mousePressed", "mouseReleased"])
      await send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1, modifiers: 2 }, t.session);
    const mine = await until("its tab", async () => (await targets()).find((x) => x.url.endsWith("/on-purpose")));
    await nap(1200);
    assert.ok((await targets()).some((x) => x.targetId === mine.targetId), "it stays");
    await send("Target.closeTarget", { targetId: mine.targetId });
    await t.close();
  });
  await test("a button that gets its address late", async () => {
    const t = await Tab.at(w("wait", "skip"));
    await ask({ do: "jump", tab: await walker(w("wait", "skip")) });
    await until("the end", () => t.run("location.pathname === '/w/end'"), 25_000);
    await t.close();
  });
  await test("a page that freezes the tab is closed, and opened without our clock", async () => {
    await newcomer();
    const url = w("other", "angry");
    const t = await Tab.at(url);
    ask({ do: "jump", tab: await walker(url) });
    const ended = await until("the end, in a new tab", async () => (await targets()).find((x) => x.type === "page" && x.url.endsWith("/w/end")), 75_000);
    assert.notEqual(ended.targetId, t.id);
    const left = await popup.run(`chrome.tabs.query({}).then((a) => a.filter((t) => t.url === ${JSON.stringify(url)}).length)`);
    assert.equal(left, 0, "the frozen one is gone");
    await until("and its process", async () => !(await targets()).some((x) => x.targetId === t.id), 45_000);
    assert.deepEqual(await popup.run("chrome.storage.local.get('gentle').then((s) => s.gentle)"), ["other.localhost"]);
    await send("Target.closeTarget", { targetId: ended.targetId });
  });
  await test("links that a site hands to a download manager", async () => {
    const t = await Tab.at(w("wait", "folder"));
    await t.click(...(await t.middle("#go")));
    const list2 = await until("the list", async () => (await targets()).filter((x) => x.url.includes("links.html")).find((x) => x.targetId !== list?.id));
    const l = await Tab.of(list2.targetId);
    await until("rows", () => l.run("document.querySelectorAll('#files li').length === 3"));
    const names = await l.run("[...document.querySelectorAll('#files .name')].map((n) => n.textContent)");
    assert.deepEqual(names.sort(), [1, 2, 3].map((n) => `Old.Film.part${n}.rar`));
    assert.equal(await l.run("document.querySelectorAll('#files input:checked').length"), 3);
    await l.picture("way-folder");
    await l.close();
    await t.close();
  });

  // The whole way of a download that somebody clicks on. Only browsers know
  // names like films.localhost, so the files have a plain address.
  if (thrust && process.env.THRUST_REAL) {
    const files = join(profile, "browser-files");
    await send("Browser.setDownloadBehavior", { behavior: "allow", downloadPath: files });
    const inChrome = (url) =>
      popup.run(`chrome.downloads.search({}).then((a) => a.find((d) => d.url === ${JSON.stringify(url)}) ?? null)`);
    /** They lie in the real Downloads folder; their own folder goes when it is empty. */
    const gone = (i) => {
      rmSync(i.path);
      const dir = dirname(i.path);
      if (basename(dir) === basename(i.dir) && i.exact && !readdirSync(dir).length) rmdirSync(dir);
    };
    const inThrust = (url, name = "") => {
      const f = join(profile, "thrust", "state.json");
      return existsSync(f) && JSON.parse(readFileSync(f)).list.items.find((i) => i.link === url && i.path && i.name.includes(name));
    };
    await test("a click on a file goes to Thrust by itself", async () => {
      const url = `http://127.0.0.1:${web.port}/slow/holiday.zip`;
      await films.run(`location.href = ${JSON.stringify(url)}`);
      await until("Thrust has it", async () => inThrust(url), 30_000);
      await until("Chrome has let go", async () => !(await inChrome(url)));
      assert.ok(!existsSync(join(files, "holiday.zip")), "nobody may download it twice");
      const item = await until("all of it", async () => inThrust(url)?.status === "Finished" && inThrust(url), 30_000);
      rmSync(item.path);
    });
    await test("the button on a video saves the whole film", async () => {
      const film = await Tab.at(`http://films.localhost:${web.port}/watch`);
      await until("the player", () => film.run("window.done === true"));
      await film.move(300, 250);
      await nap(600);
      await film.move(304, 254);
      await nap(400);
      const [x, y] = await spot(film);
      await film.click(x, y);
      await nap(1500);
      const url = `http://127.0.0.1:${web.port}/stream/master.m3u8`;
      assert.ok(!inThrust(url), "nothing starts before the size is chosen");
      await film.picture("video-sizes-stream");
      await film.click(x, y + ROW(1));
      const item = await until("the film", async () => {
        const i = inThrust(url);
        return i?.status === "Finished" && i;
      }, 30_000);
      assert.match(item.name, /^Old Film, part 1( \(\d+\))?\.mp4$/);
      assert.equal(item.quality, 108, "the second size was chosen");
      assert.ok(item.stream && item.size > 100_000 && existsSync(item.path), JSON.stringify(item));
      await film.picture("video-saved");
      rmSync(item.path); // it lies in the real Downloads folder
      await film.close();
    });
    await test("a film without a link, with its sound", async () => {
      for (const [path, film] of [["/social/1", "1a"], ["/social/loose", "3310"]]) {
        const page = `http://films.localhost:${web.port}${path}`;
        const t = await Tab.at(page);
        await until("the player", () => t.run("window.done === true"));
        await t.move(300, 250);
        await nap(600);
        await t.move(304, 254);
        await nap(400);
        const [x, y] = await spot(t);
        await t.click(x, y);
        // Loose ends have one size, and begin at once.
        if (film === "1a") {
          await nap(1500);
          await t.click(x, y + ROW(1));
        }
        const item = await until(`the film of ${path}`, async () => {
          const f = join(profile, "thrust", "state.json");
          const all = existsSync(f) ? JSON.parse(readFileSync(f)).list.items : [];
          return all.find((i) => i.link.startsWith(`${page}#film-`) && i.status === "Finished");
        }, 30_000);
        assert.equal(item.quality ?? null, film === "1a" ? 360 : null);
        assert.match(item.name, /^Our holiday( \(\d+\))?\.mp4$/);
        const bytes = readFileSync(item.path);
        // One track for the picture and one for the sound.
        assert.equal(bytes.toString("latin1").split("mdhd").length - 1, 2, path);
        assert.ok(film === "3310" || item.link.endsWith(`#film-${film}`), item.link);
        rmSync(item.path);
        await t.close();
      }
    });
    await test("a clip, and all of a post at once", async () => {
      const t = await Tab.at(feedAt);
      await until("the feed", () => t.run("window.done === true"));
      const file = (n) => `http://127.0.0.1:${web.port}/posts/${n}`;
      const done = (url) => inThrust(url)?.status === "Finished" && inThrust(url);
      // The one that plays, in the second size: 1080, 720, 540.
      await hover(t, 480, 120);
      let [x, y] = await spot(t);
      await t.click(x, y);
      await nap(500);
      await t.click(x, y + ROW(1));
      const clip = await until("the clip", async () => done(file("clip-2.mp4")), 30_000);
      assert.match(clip.name, /^maker - Clip number 2( \(\d+\))?\.mp4$/);
      assert.ok(!inThrust(file("clip-1.mp4")), "not the one beside it");
      // Everything of the row: "This one", "All 3".
      await hover(t, 150, 350);
      [x, y] = await spot(t);
      await t.click(x, y);
      await nap(500);
      await t.click(x, y + ROW(1));
      const urls = ["pic-1_n.png?stp=dst-png_e35", "clip-3.mp4", "pic-3_n.png?stp=dst-png_e35"].map(file);
      const three = [];
      for (const u of urls) three.push(await until(u, async () => done(u), 30_000));
      three.forEach((i, n) => assert.match(i.name, new RegExp(`^00${n + 1} - sky - Three things \\(${n + 1}\\)( \\(\\d+\\))?\\.${n === 1 ? "mp4" : "png"}$`)));
      await t.picture("post-saved");
      assert.ok(three.every((i) => basename(i.dir) === "sky - Three things"), "together in one folder");
      for (const i of [clip, ...three]) gone(i);
      await t.close();
    });
    await test("what was ticked in the gallery is saved", async () => {
      const { t, tab, click } = await openGallery();
      await click("Tick all pictures");
      await click("Download (3)");
      const file = (n) => `http://127.0.0.1:${web.port}/posts/${n}?stp=dst-png_e35`;
      const urls = [file("pic-1_n.png"), file("pic-3_n.png"), `http://films.localhost:${web.port}/big/view.png`];
      await until("it says so", async () => (await inGallery(tab)).note === "Added to Thrust: 3");
      // Only browsers know films.localhost, so the last one cannot arrive here.
      for (const u of urls.slice(0, 2)) {
        const i = await until(u, async () => inThrust(u, " - maker")?.status === "Finished" && inThrust(u, " - maker"), 30_000);
        assert.match(i.name, new RegExp(`^00${urls.indexOf(u) + 1} - maker - Three things \\(\\d\\)\\.png$`));
        gone(i);
      }
      assert.ok(!inThrust(`http://127.0.0.1:${web.port}/posts/clip-1.mp4`), "no video was ticked");
      await t.picture("gallery-saved");
      await t.close();
    });
    await test("a film without any file is kept while it plays", async () => {
      const page = `http://played.localhost:${web.port}/film`;
      const t = await Tab.at(page);
      const press = async () => {
        await until("the film", () => t.run("window.loaded > 0"));
        for (const x of [300, 306]) {
          await t.move(x, 250);
          await nap(600);
        }
        const [x, y] = await spot(t);
        await t.click(x, y);
        await nap(400);
        await t.picture("video-sizes");
        return [x, y];
      };
      await until("the player", () => t.run("!!window.takes"));
      assert.deepEqual(await t.run("takes"), [true, true], "nothing changes before somebody asks");
      // The page alone cannot begin it, whatever it writes down.
      await t.run(`sessionStorage.setItem("thrust-keep", JSON.stringify({ page: location.href, seconds: 3.3, at: Date.now() })); location.reload()`);
      await nap(1500);
      assert.ok(!existsSync(join(profile, "thrust", "kept")), "nobody has pressed the button");
      await t.run("location.reload()");
      await nap(500);
      const [x, y] = await press();
      assert.equal(await t.run("document.querySelectorAll('iframe').length"), 0, "first it asks which size");
      // Watching goes on, with everything as it was.
      await t.run(`window.mine = 1; window.jumps = 0; v.volume = 0.5; v.muted = false; setTimeout(() => (window.heard = 0), 100); window.loop = setInterval(() => v.ended && v.play(), 50);
        window.inside = []; window.look = setInterval(() => { const w = document.querySelector("iframe")?.contentWindow; if (w?.wishes) inside = [w.takes?.[0], w.wishes.join(), w.heard, w.v.muted, w.broken, w.adWasMovedTo]; }, 20)`);
      await nap(200);
      await t.click(x, y + ROW(1)); // 720p
      await until("a second player that nobody sees", () => t.run("inside.length > 0"));
      await nap(1500);
      await t.picture("video-kept");
      assert.deepEqual(await t.run("[window.mine, v.muted, v.volume, wishes.length, takes[0]]"), [1, false, 0.5, 0, true], "the video people watch is left alone");
      assert.equal(await t.run("heard"), 0, "nor did its sound change");
      const item = await until("the film", async () => {
        const f = join(profile, "thrust", "state.json");
        const all = existsSync(f) ? JSON.parse(readFileSync(f)).list.items : [];
        return all.find((i) => i.link.startsWith(page) && i.status === "Finished");
      }, 40_000);
      const saved = [item.path];
      assert.match(item.name, /^Films of the sea( \(\d+\))?\.mp4$/);
      const bytes = readFileSync(item.path).toString("latin1");
      assert.equal(bytes.split("mdhd").length - 1, 2, "picture and sound");
      const [webm, wishes, heard, , broken, ad] = await t.run("inside");
      assert.deepEqual([webm, wishes, heard], [false, "hd720", 0]);
      assert.ok(broken === 2 && ad < 2, `broken ${broken}, the ad was at ${ad}`);
      await until("the second player is gone", () => t.run("!document.querySelector('iframe')"));
      assert.deepEqual(readdirSync(join(profile, "thrust", "kept")), [], "nothing is left behind");
      await t.close();
      // Thrust misses what did not arrive, and has it played again.
      const lossy = `http://played.localhost:${web.port}/lossy`;
      const second = await Tab.at(lossy);
      await until("the film", () => second.run("window.loaded > 0"));
      await second.run(`setInterval(() => { const w = document.querySelector("iframe")?.contentWindow; if (w?.lost) lostInside = w.lost; }, 20)`);
      assert.deepEqual(await ask({ do: "video", tab: await tabOf(lossy), kind: "played", url: lossy, size: "large" }), { say: "keep_start" });
      const other = await until("the second film", async () => {
        const all = JSON.parse(readFileSync(join(profile, "thrust", "state.json"))).list.items;
        return all.find((i) => i.link.startsWith(lossy) && i.status === "Finished");
      }, 40_000);
      assert.equal(await second.run("window.lostInside"), 2);
      const parts = (f) => readFileSync(f).toString("latin1").split("mdhd").length - 1;
      assert.ok(parts(other.path) === 2 && Math.abs(other.size - item.size) < 2000, `${other.size} and ${item.size}`);
      await second.close();
      // Own files only: Thrust saves them in the real Downloads folder.
      for (const f of [...saved, other.path]) rmSync(f);
      const locked = await Tab.at(`http://played.localhost:${web.port}/locked`);
      await until("the player", () => locked.run("window.broken > 0"));
      const tab = await tabOf(`http://played.localhost:${web.port}/locked`);
      const [row] = await ask({ do: "videos", tab });
      assert.deepEqual([row.kind, row.save], ["played", "Films of the sea"]);
      assert.deepEqual((await ask({ do: "sizes", tab, kind: "played", url: row.url })).map((s) => s.height), [1080, 720, 480, 360], "only what plays everywhere");
      assert.deepEqual(await ask({ do: "video", tab, kind: "played", url: row.url }), { say: "keep_start" });
      await nap(3500);
      assert.deepEqual(readdirSync(join(profile, "thrust", "kept")), [], "what is protected is not kept");
      await locked.close();
    });
    await test("a playlist is saved one after the other, and goes on after a break", async () => {
      const lists = () => popup.run("chrome.storage.local.get('lists').then((s) => s.lists?.PLsea)");
      const saved = () => JSON.parse(readFileSync(join(profile, "thrust", "state.json"))).list.items.filter((i) => i.dir.endsWith("Sea_ a list") || i.dir.endsWith("Sea a list"));
      let t = await Tab.at(listAt);
      let tab = await tabOf(listAt);
      await ask({ do: "gallery", tab });
      await until("the videos", async () => (await inGallery(tab)).tiles.length);
      await pressed(t, tab, "Tick all videos");
      const go = "Download (4)";
      await until("all of them", async () => { const { words } = await inGallery(tab); return words.includes(go) && words.some((w) => w.startsWith("Load more")); }, 30_000);
      await pressed(t, tab, go);
      await until("the first one", async () => (await lists())?.done.a, 40_000);
      await nap(700);
      await t.picture("list-saving");
      await t.close(); // in the middle of the next one
      const rest = await lists();
      assert.deepEqual([rest.title, rest.size, rest.of], ["Sea: a list", "hd1080", 4]);
      assert.ok(rest.todo.length >= 2, "nothing is forgotten");
      t = await Tab.at(listAt);
      tab = await tabOf(listAt);
      const [x, y, wide] = await until("the sign", () => chip(t));
      await nap(300);
      await t.picture("list-rest");
      // "Go on" stands before the last two buttons.
      for (const part of [0.5, 0.56, 0.62]) if (await chip(t)) await t.click(x + wide * part, y), await nap(300);
      await until("the end of the list", async () => (await lists()).todo.length === 0, 90_000);
      const { done, failed } = await lists();
      assert.deepEqual([Object.keys(done).sort(), failed.map((v) => v.id)], [["a", "b", "c"], ["locked"]]);
      await t.picture("list-done");
      const items = await until("the files", async () => { const all = saved(); return all.length === 3 && all.every((i) => i.status === "Finished") && all; }, 30_000);
      assert.deepEqual(items.map((i) => i.name.slice(0, 12)).sort(), ["001 - The fi", "005 - الموجة", "006 - The th"]);
      // What is there already is marked, and "all" leaves it out.
      await ask({ do: "gallery", tab });
      await until("the videos", async () => (await inGallery(tab)).tiles.length);
      await pressed(t, tab, "Tick all videos");
      await until("only what is new", async () => (await inGallery(tab)).words.includes("Download (1)"));
      await t.picture("list-again");
      await t.close();
      const { groups } = JSON.parse(readFileSync(join(profile, "thrust", "state.json"))).list;
      const own = groups.filter((g) => basename(g.dir ?? "") === basename(items[0].dir));
      assert.ok(own.length === 1 && items.every((i) => i.group === own[0].id), "one group in the list");
      for (const i of items) gone(i);
    });
    await test("a page that cannot be opened twice says so, and goes on in its own place", async () => {
      const page = `http://played.localhost:${web.port}/alone`;
      const t = await Tab.at(page);
      await until("the film", () => t.run("window.loaded > 0"));
      await t.run("window.mine = 1");
      assert.deepEqual(await ask({ do: "video", tab: await tabOf(page), kind: "played", url: page, size: "medium" }), { say: "keep_start" });
      const sign = () => t.run("(() => { const e = [...document.documentElement.children].find((e) => e.style.bottom === '16px'); const r = e?.getBoundingClientRect(); return r && !document.querySelector('iframe') ? [r.right, r.y + r.height / 2] : null; })()");
      const [right, y] = await until("the question", sign);
      await t.picture("video-front");
      assert.equal(await t.run("window.mine"), 1, "it does not load again without being asked");
      await t.click(right - 40, y);
      const item = await until("the film", async () => {
        const all = JSON.parse(readFileSync(join(profile, "thrust", "state.json"))).list.items;
        return all.find((i) => i.link.startsWith(page) && i.status === "Finished");
      }, 40_000);
      assert.equal(await t.run("window.mine ?? 0"), 0);
      rmSync(item.path);
      await t.close();
    });
    await test("a protected video is refused in plain words", async () => {
      const page = `http://films.localhost:${web.port}/watch-drm`;
      const film = await Tab.at(page);
      await until("the player", () => film.run("window.done === true"));
      const tab = await tabOf(page);
      const url = `http://127.0.0.1:${web.port}/stream/drm.m3u8`;
      await until("the video", async () => (await ask({ do: "videos", tab })).length);
      assert.deepEqual(await ask({ do: "video", tab, url, kind: "stream" }), { say: "video_protected" });
      assert.ok(!inThrust(url));
      await film.close();
    });
    await test("what Thrust cannot get stays in Chrome, with its name", async () => {
      const url = `http://127.0.0.1:${web.port}/slow/once.zip`;
      await films.run(`location.href = ${JSON.stringify(url)}`);
      const d = await until("Chrome finished it", async () => {
        const d = await inChrome(url);
        return d?.state === "complete" && d;
      }, 30_000);
      assert.equal(d.fileSize, 6_000_000);
      assert.match(d.filename, /once\.zip$/);
      assert.ok(web.seen.filter((s) => s.endsWith("/once.zip")).length > 1, "Thrust never tried");
      assert.ok(!inThrust(url), "and it is in only one list");
    });
  }

  await test("without the shield, one click opens ads", async () => {
    await films.click(600, 700);
    await until("pop-ups", async () => (await ads()).length >= 2);
    // Some come late; the next test must not find them.
    for (let quiet = 0; quiet < 5; quiet++) {
      for (const t of await ads()) {
        quiet = 0;
        await send("Target.closeTarget", { targetId: t.targetId });
      }
      await nap(200);
    }
  });

  await test("with the shield, the same clicks open nothing", async () => {
    await ask({ do: "shield", host: "films.localhost", on: true });
    await films.close();
    films = await Tab.at(site);
    await nap(600);
    const pages = async () => (await targets()).filter((t) => t.type === "page").map((t) => t.url);
    const before = await pages();
    for (const [x, y] of [[600, 700], [300, 750], [900, 800]]) {
      await films.click(x, y);
      await nap(300);
    }
    await nap(700);
    assert.deepEqual((await ads()).map((t) => t.url), []);
    assert.deepEqual(await pages(), before);
    const tab = await tabOf(site);
    const n = await popup.run(`chrome.action.getBadgeText({ tabId: ${tab} })`);
    assert.ok(Number(n) >= 6, `the badge says ${n}`);
  });

  await test("and the real link still works under it", async () => {
    const asked = () => web.seen.filter((s) => s.startsWith("short.localhost/wait")).length;
    const before = asked();
    await films.click(...(await films.middle("#timer")));
    await until("the page behind the link", async () => asked() > before);
    assert.deepEqual((await ads()).map((t) => t.url), []);
  });

  await test("a wanted new tab stays open", async () => {
    films = await Tab.at(site);
    await nap(500);
    await films.run(`document.querySelector('#chain').target = '_blank'; document.querySelector('#chain').href = 'http://short.localhost:${web.port}/human'`);
    await films.click(...(await films.middle("#chain")));
    await until("the new tab", async () => (await targets()).find((t) => t.url.endsWith("/human")));
    await nap(500);
    assert.ok((await targets()).find((t) => t.url.endsWith("/human")), "it was closed again");
    assert.deepEqual((await ads()).map((t) => t.url), []);
  });
  await popup.picture("popup");
} catch (e) {
  failed = true;
  console.log(e);
} finally {
  await stop();
  web.close();
  // The window that was opened for this test alone.
  if (process.env.THRUST_REAL && process.platform === "win32") {
    const mine = `Get-CimInstance Win32_Process -Filter "Name='thrust-gui.exe'" | Where-Object { $_.CommandLine -match '--quiet' -and $_.CreationDate -gt (Get-Date).AddSeconds(-${Math.ceil(process.uptime())}) } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force }`;
    spawnSync("powershell", ["-NoProfile", "-Command", mine]);
  }
  forget();
}
process.exit(failed ? 1 : 0);
