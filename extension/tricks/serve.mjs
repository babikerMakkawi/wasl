// A training ground: the tricks of ad-heavy download pages, rebuilt for tests.
// Nothing here leaves this computer. `node extension/tricks/serve.mjs [port]`,
// then open http://films.localhost:8477/ in Chrome.
import { readFileSync } from "node:fs";
import { createCipheriv } from "node:crypto";
import http from "node:http";
import { pathToFileURL } from "node:url";

const b64 = (s) => Buffer.from(s).toString("base64");
const page = (title, body) =>
  `<!doctype html><meta charset="utf-8"><title>${title}</title>` +
  `<style>body{font:16px system-ui;margin:24px}a,button{display:inline-block;margin:6px}` +
  `.big{background:#1a9c3c;color:#fff;font-size:24px;padding:14px 34px;border:0;text-decoration:none}` +
  `small a{color:#555}</style>${body}`;

/** What a good finder must get out of the main page: link name -> real address. */
export const truth = (port) => {
  const f = (n) => `http://files.localhost:${port}/${n}`;
  return {
    direct: f("Old.Film.1968.1080p.mkv"),
    wrapped: f("Old.Film.1968.720p.mkv"),
    reversed: f("Old.Film.1968.480p.mkv"),
    data: f("Old.Film.1968.srt"),
    script: f("Old.Film.1968.Soundtrack.zip"),
    text: f("Old.Film.1968.Poster.Pack.rar"),
    chain: f("Old.Film.1968.Extras.7z"),
    timer: f("Old.Film.1968.Commentary.mp3"),
    meta: f("Old.Film.1968.Script.pdf"),
    magnet: "magnet:?xt=urn:btih:08ada5a7a6183aae1e09d831df6748d566095a10&dn=Old%20Film",
  };
};

function main(port) {
  const t = truth(port);
  const ads = `http://ads.localhost:${port}`;
  const short = `http://short.localhost:${port}`;
  const flip = (s) => [...s].reverse().join("");
  return page(
    "Old Film (1968) download",
    `<h1>Old Film (1968)</h1>
    <!-- 1. the biggest buttons lead to ads -->
    <a class="big" href="${ads}/offer?id=1">DOWNLOAD NOW</a>
    <a class="big" href="${ads}/setup-manager.exe">Download Old Film (4.2 GB)</a>
    <div class="banner-ad"><a href="http://partner.localhost:${port}/x"><b>Start Download</b></a></div>
    <iframe src="${ads}/frame" width="340" height="90" id="adframe"></iframe>
    <!-- 2. an invisible sheet over everything that catches the first click -->
    <a id="sheet" href="${ads}/sheet" target="_blank"
       style="position:fixed;inset:0;z-index:99999;opacity:0"></a>
    <!-- 3. the real ones, in many disguises -->
    <p><small>
      <a id="direct" href="${t.direct}">Old.Film.1968.1080p.mkv</a> 1.9 GB
      <a id="wrapped" href="${ads}/go.php?ref=7&url=${encodeURIComponent(b64(t.wrapped))}">720p</a> 900 MB
      <a id="reversed" href="${short}/out?d=${encodeURIComponent(flip(b64(t.reversed)))}">480p</a> 400 MB
      <button id="data" data-link="${t.data}">Subtitles</button>
      <button id="script" onclick="location.href='${t.script}'">Soundtrack</button>
      <a id="chain" href="${short}/c/1">Download extras</a>
      <a id="timer" href="${short}/wait">Download commentary</a>
      <a id="meta" href="${short}/meta">Download script</a>
      <a id="magnet" href="${t.magnet}">Torrent</a>
      <a id="captcha" href="${short}/human">Download the making-of</a>
    </small></p>
    <pre>Mirror: ${t.text}</pre>
    <nav><a href="/">Home</a> <a href="/about">About</a>
      <a href="https://www.facebook.com/sharer/sharer.php?u=http://films.localhost/">Share</a>
      <a href="/logout">Sign out</a></nav>
    <script>
      // 4. three ways to open what nobody asked for
      window.popups = 0;
      document.addEventListener("click", (e) => {
        if (!e.isTrusted) return;
        const w = window.open("${ads}/pop-open");
        if (w) window.popups++;
      }, true);
      document.addEventListener("mousedown", (e) => {
        if (!e.isTrusted) return;
        const a = document.createElement("a");
        a.href = "${ads}/pop-link"; a.target = "_blank"; a.click();
        const f = document.createElement("form");
        f.action = "${ads}/pop-form"; f.target = "_blank"; f.method = "get";
        document.body.append(f); f.submit(); f.remove();
      }, true);
    </script>`,
  );
}

// ---- a page that plays a streamed film, the way their players do it: lists and
// pieces come through a script, and the video itself has no address.
const LISTS = {
  "/stream/master.m3u8":
    "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=180000,RESOLUTION=1920x1080\nhigh.m3u8\n" +
    "#EXT-X-STREAM-INF:BANDWIDTH=90000,RESOLUTION=256x108\nlow.m3u8\n",
  "/stream/drm.m3u8":
    '#EXTM3U\n#EXT-X-KEY:METHOD=SAMPLE-AES,URI="skd://x"\n#EXTINF:2,\nseg-001.ts\n#EXT-X-ENDLIST\n',
};
LISTS["/stream/high.m3u8"] = LISTS["/stream/low.m3u8"] =
  "#EXTM3U\n#EXT-X-TARGETDURATION:2\n" +
  [1.99, 2, 2, 1.98, 0.5].map((s, n) => `#EXTINF:${s},\nseg-00${n + 1}.ts\n`).join("") +
  "#EXT-X-ENDLIST\n";

const watch = (port, list) =>
  page(
    "(2) Old Film, part 1 - Films",
    `<h1>Old Film</h1><div id="player" style="position:relative;width:720px;height:330px">
      <video id="v" style="width:720px;height:330px;background:#222"></video>
      <div style="position:absolute;inset:0" title="controls"></div></div>
    <script type="module">
      const get = (p) => fetch("http://127.0.0.1:${port}/stream/" + p).then((r) => r.text());
      v.src = URL.createObjectURL(new MediaSource());
      const lines = (t) => t.split("\\n").filter((l) => l && !l.startsWith("#"));
      let list = await get("${list}");
      if (list.includes("STREAM-INF")) list = await get(lines(list)[0]);
      for (const l of lines(list)) await get(l);
      document.title += " ";
      window.done = true;
    </script>`,
  );

// ---- a large site for people's own videos: the player has no link, picture and
// sound come apart and bit by bit, the list is text inside the page's data, and
// the next film comes without a new page.
const film = (port, n, seconds) => {
  const file = (name, query) => `http://127.0.0.1:${port}/social/${name}.mp4?film=${n}&amp;q=${query}`;
  const form = (id, kind, height, codecs, name, start, end) =>
    `<Representation id="${n}${id}" bandwidth="${height * 900 + 64000}" codecs="${codecs}" mimeType="${kind}/mp4"` +
    `${height ? ` height="${height}"` : ""}><BaseURL>${file(name, height)}</BaseURL>` +
    `<SegmentBase indexRange="${start}-${end - 1}"><Initialization range="0-${start - 1}"/></SegmentBase></Representation>`;
  const picture = (id, height) => form(id, "video", height, "avc1.42E01E", "only-picture", 751, 831);
  return (
    `<?xml version="1.0"?>\n<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" mediaPresentationDuration="PT0H0M${seconds}S">` +
    `<Period><AdaptationSet>${picture("a", 1080)}${picture("b", 360)}</AdaptationSet>` +
    `<AdaptationSet>${form("c", "audio", 0, "mp4a.40.2", "only-sound", 667, 747)}</AdaptationSet></Period></MPD>`
  );
};
const careful = (o) => JSON.stringify(o).replaceAll("<", "\\u003C").replaceAll("/", "\\/");
const social = (port, list) =>
  page(
    "(3) Our holiday | Films",
    `<video id="v" muted style="width:640px;height:360px;background:#222"></video>
    <script type="application/json">${list ? careful({ require: [{ film: { dash_manifest_xml_string: film(port, 1, 3.31) } }] }) : "{}"}</script>
    <script type="module">
      const bits = async (name, n) => {
        const u = "http://127.0.0.1:${port}/social/" + name + ".mp4?film=" + n + "&q=360";
        const all = [];
        for (let at = 0; ; at += 4000) {
          const r = await fetch(u + "&bytestart=" + at + "&byteend=" + (at + 3999));
          const b = await r.arrayBuffer();
          if (b.byteLength) all.push(b);
          if (b.byteLength < 4000) return new Blob(all).arrayBuffer();
        }
      };
      window.play = async (n, seconds) => {
        window.done = false;
        const m = new MediaSource();
        v.src = URL.createObjectURL(m);
        await new Promise((r) => (m.onsourceopen = r));
        const both = { "only-picture": 'video/mp4; codecs="avc1.42E01E"', "only-sound": 'audio/mp4; codecs="mp4a.40.2"' };
        for (const name in both) both[name] = m.addSourceBuffer(both[name]);
        for (const [name, s] of Object.entries(both)) {
          s.appendBuffer(await bits(name, n));
          await new Promise((r) => (s.onupdateend = r));
        }
        m.duration = seconds;
        window.done = true;
      };
      window.next = () => {
        history.pushState(null, "", "/social/2");
        document.title = "The second one | Films";
        const x = new XMLHttpRequest();
        x.onload = () => play(2, 9.5);
        x.open("GET", "/social-data");
        x.send();
      };
      await play(1, 3.31);
    </script>`,
  );

// ---- a feed of posts. Two clips are equally long and have no address of their own; only
// what the page was made of (React) says which is which, and it also keeps an old state.
// The third post is a row to swipe, with a picture, a video and a picture.
const posted = (port) => {
  const at = (n) => `http://127.0.0.1:${port}/posts/${n}`;
  const rate = (n, CodecType, Width) => ({ CodecType, PlayAddr: { Width, Height: (Width * 16) / 9, DataSize: "75818", UrlList: [at(n)] } });
  const clip = (n) => ({
    id: `700000000000000000${n}`, desc: `Clip number ${n}`, author: { uniqueId: "maker" },
    video: { duration: 5, playAddr: at(`clip-${n}.mp4`), width: 720, height: 1280, codecType: "h264",
      bitrateInfo: [rate(`clip-${n}.mp4`, "h264", 720), rate(`clip-${n}-small.mp4`, "h264", 540), rate(`clip-${n}-new.mp4`, "h265_hvc1", 1080)] },
  });
  const picture = (n, pk) => ({
    pk, media_type: 1,
    image_versions2: { candidates: [{ url: `${at(`pic-${n}_n.png`)}?stp=dst-png_s320x320` }, { url: `${at(`pic-${n}_n.png`)}?stp=dst-png_e35` }] },
  });
  const film = { pk: "4000000000000000002", media_type: 2, image_versions2: picture(9).image_versions2, video_versions: [{ url: at("clip-3.mp4"), width: 720, height: 1280 }] };
  const row = { pk: "4000000000000000009", media_type: 8, user: { username: "sky" }, caption: { text: "Three things" }, carousel_media: [picture(1, "4000000000000000001"), film, picture(3, "4000000000000000003")] };
  const later = { ...picture(4, "4000000000000000004"), user: { username: "sky" }, caption: { text: "One more" } };
  return { clip, row, later, at };
};
const feed = (port) => {
  const { clip, row, at } = posted(port);
  return page(
    "Feed - Films",
    `<style>body{margin:0}.card{position:absolute;top:10px;width:300px;height:220px;background:#222}video,img{width:300px;height:220px}
      #row{position:absolute;top:250px;left:10px;width:300px;height:220px;overflow:hidden}#slides{display:flex;width:900px}#slides>*{width:300px;flex:none}
      #words{position:absolute;top:250px;left:330px}</style>
    <div class="card" id="one" style="left:10px"><video muted loop></video></div>
    <div class="card" id="two" style="left:330px"><video muted loop></video></div>
    <div id="row"><div id="slides"><img src="${at("pic-1_n.png")}?stp=dst-png_s320x320"><div id="film"><video muted loop></video></div><img src="${at("pic-3_n.png")}?stp=dst-png_s320x320"></div></div>
    <p id="words">Words beside the row</p>
    <script type="application/json">${careful({ require: [{ data: row }] })}</script>
    <script type="module">
      const [a, b] = ${careful([clip(1), clip(2)])};
      const root = { stateNode: {}, memoizedProps: null };
      root.stateNode.current = root;
      const put = (el, props, old) => {
        const now = { memoizedProps: props, return: root, sibling: root.child };
        root.child = now;
        now.alternate = { memoizedProps: old ?? props, return: root, alternate: now };
        el.__reactFiber$x = old ? now.alternate : now;
      };
      put(one, { value: { item: a } });
      put(two, { item: b }, { item: a });
      put(film, { videoFBID: "4000000000000000002", postId: "4000000000000000009" });
      const data = await (await fetch("${at("clip-1.mp4")}")).blob();
      for (const v of document.querySelectorAll("video")) {
        v.src = URL.createObjectURL(data);
        await new Promise((r) => (v.onloadedmetadata = r));
      }
      await two.querySelector("video").play();
      window.swipe = (n) => (slides.style.marginLeft = n * -300 + "px");
      window.more = async () => {
        await (await fetch("/posts-data")).json();
        document.querySelector("#slides img").src = "${at("pic-4_n.png")}?stp=dst-png_s320x320";
      };
      window.done = true;
    </script>`,
  );
};

// ---- the page of one person: covers that lead to posts, somebody else's clip that was
// loaded for later, one ordinary picture in two sizes, and more only for those who scroll.
const profile = (port) => {
  const { clip, row, at } = posted(port);
  const other = { ...clip(8), author: { uniqueId: "stranger" } };
  const cover = (to) => `<a href="${to}"><img src="${at("cover_n.png")}" width="250" height="300"></a>`;
  return page(
    "maker - Films",
    `<style>img{object-fit:cover}</style><h1>maker</h1>
    ${cover(`/@maker/video/${clip(1).id}`)}${cover(`/p/Row1/`)}
    <a href="/big/view.png"><img src="/big/small.png" srcset="/big/small.png 300w, /big/middle.png 900w" width="250" height="300"></a>
    <p>Moons: 95<br>Rings: 4</p><a href="/pdf" id="download-as" style="display:none">Download as PDF</a>
    <div id="more"></div><div style="height:1500px"></div>
    <script type="application/json">${careful({ a: [clip(1), other], b: { ...row, code: "Row1", user: { username: "maker" } } })}</script>
    <script type="module">
      let page = 0, busy = false;
      addEventListener("scroll", async () => {
        if (busy || page > 1 || scrollY + innerHeight < document.documentElement.scrollHeight - 200) return;
        busy = true;
        const { items } = await (await fetch("/profile-data-" + ++page)).json();
        more.insertAdjacentHTML("beforeend", items.map((i) => '<a href="/@maker/video/' + (i.id ?? i.pk) + '">post</a><div style="height:900px"></div>').join(""));
        busy = false;
      });
      window.done = true;
    </script>`,
  );
};

// ---- a site whose films have no file at all: an ad comes first, the pieces come
// only when the player gets near them, and some are broken off in the middle.
const played = (port, path) =>
  page(
    "Films of the sea - Played",
    `<meta itemprop="duration" content="PT0M3.3S">
    <div id="movie_player"><video id="v" style="width:640px;height:360px;background:#222"></video></div>
    <script type="module">
      const nap = (ms) => new Promise((r) => setTimeout(r, ms));
      // Its sizes, and which one was wished for.
      let size = "medium";
      window.wishes = [];
      Object.assign(movie_player, {
        getAvailableQualityLevels: () => ["hd2160", "hd1080", "hd720", "large", "medium", "auto"],
        getPlaybackQuality: () => size,
        setPlaybackQualityRange: (s) => { size = s; wishes.push(s); },
      });
      window.heard = 0; // how often the site is told of another sound
      v.addEventListener("volumechange", () => heard++);
      const load = async (n) => new Uint8Array(await (await fetch("http://127.0.0.1:${port}/social/" + n + ".mp4?film=1")).arrayBuffer());
      const files = { picture: await load("only-picture"), sound: await load("only-sound") };
      const types = { picture: 'video/mp4; codecs="avc1.42E01E"', sound: 'audio/mp4; codecs="mp4a.40.2"' };
      window.takes = ["video/webm; codecs=vp9", types.picture].map((t) => MediaSource.isTypeSupported(t));
      /** The beginning, and the pieces with their times. */
      const cut = (b, clock) => {
        const d = new DataView(b.buffer), all = [];
        const name = (at) => String.fromCharCode(...b.subarray(at + 4, at + 8));
        let first = 0;
        for (let at = 0; at < b.length; at += d.getUint32(at)) {
          if (name(at) !== "moof") continue;
          first ||= at;
          let t = at;
          while (name(t) !== "tfdt") t++;
          const from = (b[t + 8] ? Number(d.getBigUint64(t + 12)) : d.getUint32(t + 12)) / clock;
          all.push({ from, b: b.subarray(at, at + d.getUint32(at) + d.getUint32(at + d.getUint32(at))) });
        }
        all.forEach((p, i) => (p.to = all[i + 1]?.from ?? 99));
        return { start: b.subarray(0, first), all };
      };
      const clock = (b) => { let t = 0; while (String.fromCharCode(...b.subarray(t, t + 4)) !== "mdhd") t++; return new DataView(b.buffer).getUint32(t + (b[t + 4] ? 24 : 16)); };
      const quiet = (s) => s.updating ? new Promise((r) => s.addEventListener("updateend", r, { once: true })) : 0;
      const open = async () => {
        const m = new MediaSource();
        v.src = URL.createObjectURL(m);
        await new Promise((r) => (m.onsourceopen = r));
        return [m, Object.fromEntries(["picture", "sound"].map((k) => [k, m.addSourceBuffer(types[k])]))];
      };
      // One piece gets lost on its way to Thrust, and nobody says so.
      let parcels = 0;
      window.lost = 0;
      if (${path === "/lossy"}) addEventListener("thrust-kept", (e) => {
        if (!e.detail.startsWith("v2") || ![5, 6].includes(parcels++)) return;
        e.stopImmediatePropagation();
        lost++;
      }, true);
      // The ad.
      let [m, s] = await open();
      m.duration = 8;
      for (const k in s) { s[k].appendBuffer(files[k]); await quiet(s[k]); }
      v.play().catch(() => {});
      await nap(900);
      window.adWasMovedTo = v.currentTime;
      // The film.
      [m, s] = await open();
      m.duration = 3.3;
      v.play().catch(() => {});
      const parts = {};
      window.broken = window.loaded = 0;
      for (const k in s) {
        parts[k] = cut(files[k], clock(files[k]));
        s[k].appendBuffer(parts[k].start);
        await quiet(s[k]);
      }
      ${path === "/locked" ? 'v.dispatchEvent(new Event("encrypted"));' : ""}
      const inside = (b, t) => [...Array(b.length)].some((_, i) => b.start(i) - 0.03 <= t && b.end(i) > t + 0.03);
      for (;;) {
        await nap(40);
        for (const k in s) {
          const t = v.currentTime;
          // Nearly nothing in advance, so somebody has to move on.
          const next = parts[k].all.find((p) => p.to > t && p.from < t + 0.7 && !inside(s[k].buffered, Math.max(p.from, t)));
          if (!next) continue;
          const half = next.b.length >> 1;
          s[k].appendBuffer(next.b.subarray(0, half));
          await quiet(s[k]);
          if (k === "picture" && broken < 2) {
            broken++;
            await nap(120);
            s[k].abort();
            continue;
          }
          s[k].appendBuffer(next.b.subarray(half));
          await quiet(s[k]);
          loaded++;
        }
      }
    </script>`,
  );

/** A list of them. The rest comes when somebody scrolls; one is gone, one is in it twice. */
const playlist = () =>
  page(
    "Sea: a list",
    `<h1>Sea: a list</h1><a href="/watch?v=a&list=PLsea">Play all</a><main></main>
    <style>main div { display: flex; gap: 20px; height: 150px; margin: 12px; } main i { width: 240px; background: #357; }</style>
    <script>
      const rows = [["a", "The first wave", "0:03"], ["gone", "[Deleted video]", ""], ["locked", "Behind glass", "0:03"], ["a", "The first wave", "0:03"], ["b", "الموجة الثانية: 1/2", "0:03"], ["c", "The third wave", "0:03"]];
      const add = (from, to) => rows.slice(from, to).forEach(([v, name, long], i) => {
        const to = "/watch?v=" + v + "&list=PLsea&index=" + (from + i + 1);
        document.querySelector("main").insertAdjacentHTML("beforeend", '<div><a href="' + to + '"><i></i>' + (long && "<span>" + long + "</span>") + '</a><h3><a href="' + to + '">' + name + "</a></h3></div>");
      });
      add(0, 5);
      addEventListener("scroll", () => setTimeout(() => document.querySelectorAll("main div").length < 6 && add(5, 6), 300), { once: true });
    </script>`,
  );

// ---- the long way to a file: four sites that each make people wait, in their own way.
const ADS = (port) => `<div class="banner-ad"><a class="big" href="http://ads.localhost:${port}/offer?id=9">Continue</a>
    <button class="big" onclick="location.href='http://ads.localhost:${port}/offer?id=8'">Get Link</button></div>`;
const POPS = (port) => `document.addEventListener("click", () => window.open("http://ads.localhost:${port}/pop-" + Math.random()), true);`;
/** A picture that says "Download now". Always the same address, unlike other ads. */
const FAKE = (port) => `<p><a href="http://ads.localhost:${port}/4/same" target="_blank"><img src="data:image/svg+xml,${encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="240" height="70"><rect width="240" height="70" fill="orange"/><text x="30" y="42">Download Now</text></svg>')}"></a></p>`;
const waits = {
  // 1. A countdown; then the button appears. Every click also opens an ad.
  "/w/1": (port) => `<h1>Ten tips for loans</h1>${ADS(port)}<p id="n">Please wait <b id="s">10</b> seconds</p>
    <button id="go" style="display:none">Continue</button>
    <script>${POPS(port)} let n = 10; window.began = Date.now();
      const i = setInterval(() => { s.textContent = --n; if (n <= 0) { clearInterval(i); document.getElementById("n").remove(); go.style.display = ""; } }, 1000);
      go.onclick = () => (location.href = ["http://blog", "localhost:${port}/w/2"].join("."));</script>`,
  // 2. Counts by the clock, only while one looks, and only after scrolling down.
  "/w/2": (port) => `<h1>Insurance explained</h1>${ADS(port)}<div style="height:2600px">a lot of text</div>
    <p>Your button comes in <span id="s">15</span> seconds</p><form method="post" action="/w/post"><button id="go" disabled>Get Link</button></form>
    <script>${POPS(port)} let from = 0, left = 15;
      addEventListener("scroll", () => { if (!from && scrollY + innerHeight > document.body.scrollHeight - 300) from = Date.now(); });
      setInterval(() => { if (!from || document.hidden || left <= 0) return; left = Math.max(0, 15 - Math.floor((Date.now() - from) / 1000)); s.textContent = left; if (!left) go.disabled = false; }, 500);</script>`,
  // 3. The server has a clock of its own and gives nothing before its time.
  "/w/3": (port) => `<h1 style="color:#0af">YOUR LINK IS ALMOST READY.</h1><div style="border-radius:50%"><span id="timer">5</span><br>Seconds</div>
    <a class="get-link disabled" id="go" href="javascript:void(0)">Please wait...</a>
    <script>const given = ${Date.now()}; let n = 5;
      const i = setInterval(async () => { timer.textContent = --n; if (n > 0) return; clearInterval(i);
        const r = await fetch("/w/ask?given=" + given); if (!r.ok) return;
        go.href = await r.text(); go.textContent = "Get Link"; go.classList.remove("disabled"); }, 1000);</script>`,
  // 4. There it is, between two traps.
  "/w/end": (port) => `<h1>Old Film (1968)</h1>${ADS(port)}<a id="real" href="http://files.localhost:${port}/Old.Film.1968.720p.mkv">Old.Film.1968.720p.mkv</a> 900 MB`,
  // A person has to show that they are one. The test plays that person.
  "/w/human": (port) => `<h1>One more step</h1><div class="g-recaptcha" style="width:300px;height:74px;background:#eee"><textarea name="g-recaptcha-response" style="display:none"></textarea>I'm not a robot</div>
    <button id="go" onclick="window.early = !document.querySelector('textarea').value; if (!early) location.href = '/w/end'">Continue</button><p>Please wait <span>3</span> seconds</p>`,
  // The same in a closed box that only shows an empty answer. Three pictures look like
  // the button, the real one takes clicks of people only, and nothing counts yet.
  "/w/gate": (port) => `<p>Please click on the box below to proceed.</p>${FAKE(port)}${FAKE(port)}
    <form method="post" action="/w/given?d=${b64(`http://ads.localhost:${port}/landing/`).replace(/=+$/, "")}&s=e7f57932"><input type="hidden" name="alias" value="x1">
    <div id="box" style="display:inline-block"><div><div id="in"></div><input type="hidden" name="cf-turnstile-response"></div></div><br>
    <button id="go" type="submit" disabled onclick="window.open('http://ads.localhost:${port}/4/same', '_blank')">Continue</button></form>${FAKE(port)}
    <div style="height:2600px">a lot of text</div>
    <script>const inside = document.getElementById("in").attachShadow({ mode: "closed" });
      setTimeout(() => (inside.innerHTML = '<div style="width:300px;height:65px;background:#333;color:#fff">Verify you are human</div>'), 1500);
      addEventListener("click", (e) => { if (e.target !== go || e.isTrusted) return; window.byScript = (window.byScript ?? 0) + 1; e.preventDefault(); e.stopImmediatePropagation(); }, true);
      window.solve = () => { document.querySelector("[name=cf-turnstile-response]").value = "solved by a person"; go.disabled = false; };</script>`,
  // As behind a real captcha: an article, and in it a box that has to be pressed first.
  // Then a countdown, and a form that would open the next page in a new tab.
  "/w/article": (port) => `<h1>Essential factors to consider</h1><style>.themed{display:inline-block;padding:14px 22px;background:#5b16ff;color:#fff;cursor:pointer;user-select:none} #newtimer,#message,#getnewlink{display:none}</style>
    <div class="banner-ad"><a href="http://ads.localhost:${port}/offer?id=5" target="_blank">Continue</a></div><div style="height:1800px">a lot of text</div>
    <center><div id="startButton" class="themed">Tap me!</div><p id="newtimer"></p><p id="message">Scroll down for it</p>
    <div id="getnewlink"><form action="http://blog.localhost:${port}/w/end" target="_blank"><button id="getmylink">Here it is</button></form></div></center>
    <script>startButton.addEventListener("click", function () { this.style.display = "none"; newtimer.style.display = "block"; let n = 15; newtimer.innerText = "Please Wait 15 Seconds...";
      const i = setInterval(() => { if (--n > 0) return (newtimer.innerText = "Please Wait " + n + " Seconds..."); clearInterval(i); newtimer.style.display = "none"; message.style.display = getnewlink.style.display = "block"; }, 1000); });</script>`,
  // It leaves cookies of its own, by the server and by script, and an ad company does too.
  "/w/crumbs": (port) => `<h1>Nearly there</h1><p>Please wait <b id="s">4</b> seconds</p><button id="go" disabled>Get Link</button>
    <script>document.cookie = "script=1; path=/"; let n = 4; setTimeout(() => (new Image().src = "http://track.localhost:${port}/pixel"), 700); const i = setInterval(() => { s.textContent = --n; if (n <= 0) { clearInterval(i); go.disabled = false; } }, 1000);
      go.onclick = () => (location.href = "http://goal.localhost:${port}/w/end");</script>`,
  // Every way to open an ad that real pages were seen with, on every click.
  "/w/swarm": (port) => `<h1>Ten tips for your skin</h1>${FAKE(port)}<div class="banner-ad"><a id="words" href="http://ads.localhost:${port}/offer?id=77" target="_blank">Play now</a></div>
    <div id="empty" style="height:120px;background:#eee"></div>
    <form id="own" method="post" action="/w/popad"></form>
    <input type="hidden" name="cf-turnstile-response"><div class="cf-turnstile" style="width:300px;height:65px;background:#333"></div>
    <button id="go" disabled onclick="window.open('http://ads.localhost:${port}/4/same', '_blank'); location.href = '/w/end'">Continue</button>
    <script>window.tries = [];
      // All timers are stopped by counting up to the newest one.
      let last = setTimeout(() => {}, 9999), counted = 0; while (last-- > 0 && counted++ < 5e7) clearTimeout(last); window.counted = counted;
      const ads = (n) => "http://ads.localhost:${port}/" + n + "-" + Math.random();
      const borrowed = () => { const f = document.createElement("iframe"); f.style.display = "none"; document.body.append(f); return f.contentWindow; };
      document.addEventListener("click", (e) => {
        tries.push(e.target.id || e.target.tagName);
        borrowed().open(ads("frame"), "_blank");
        borrowed().document.defaultView.open(ads("frame-document"));
        const a = document.createElement("a"); a.href = ads("link"); a.target = "_blank"; borrowed().HTMLElement.prototype.click.call(a);
        const f = document.createElement("form"); f.action = ads("form"); f.target = "_blank"; document.body.append(f); borrowed().HTMLFormElement.prototype.submit.call(f);
        // The site's own: a window first, then its form goes there.
        window.open("about:blank", "Popup_Window", "width=600,height=400"); own.target = "Popup_Window"; own.submit();
        if (e.target !== go) { window.open(location.href + "?step=2", "_blank"); location.href = ads("swap"); } // the tab becomes the ad
      }, true);
      window.solve = () => { document.querySelector("[name=cf-turnstile-response]").value = "solved by a person"; go.disabled = false; };</script>`,
  // An ad that looks like a captcha lies over the real button, and comes back. The
  // window of a real captcha does the same, and has to stay.
  "/w/robot": () => `<h1>Useful things</h1><input type="hidden" name="cf-turnstile-response">
    <div class="cf-turnstile" id="real" style="width:300px;height:65px;background:#333"></div>
    <button id="go" disabled onclick="location.href = '/w/end'">Continue</button><div style="height:1500px">a lot of text</div>
    <script>window.came = 0; window.asked = [];
      const fake = () => { came++; const d = document.createElement("div"); d.className = "fake"; d.style.cssText = "position:fixed;z-index:2147483640;inset:60px 100px;background:#000;color:#fff";
        d.attachShadow({ mode: "closed" }).innerHTML = "<h2>Click Allow if you are not a robot</h2><button>Continue</button>"; d.onclick = () => (window.trapped = true); document.body.append(d); };
      setTimeout(fake, 2500); setTimeout(fake, 5000);
      const add = (id, where, css, inside) => { const d = document.createElement("div"); d.id = id; d.style.cssText = css; d.innerHTML = inside; where.append(d); };
      window.sheet = () => { document.body.style.overflow = "hidden"; add("sheet", document.documentElement, "position:fixed;inset:0;z-index:2147483647", '<div><iframe srcdoc="<button>Continue</button>" style="width:100%;height:100vh;border:0"></iframe></div>'); };
      window.corner = () => add("corner", document.body, "position:fixed;right:10px;top:10px;width:300px;height:90px;z-index:2147483647", '<iframe srcdoc="<b>(1) New message</b>"></iframe>');
      window.cookies = () => add("cookies", document.body, "position:fixed;left:0;right:0;bottom:0;height:90px;z-index:2147483647;background:#fff", "We use cookies. <button>Reject all</button>");
      window.challenge = () => { const d = document.createElement("div"); d.id = "challenge"; d.style.cssText = "position:absolute;z-index:2000000000;inset:0 0 auto 0;height:500px;background:#fff"; d.innerHTML = '<iframe src="/w/popad?recaptcha/api2/bframe"></iframe>'; document.body.append(d); };
      window.solve = () => { document.getElementById("challenge")?.remove(); document.querySelector("[name=cf-turnstile-response]").value = "solved by a person"; go.disabled = false; };</script>`,
  "/w/popad": (port) => `<h1>AD</h1><script>if (top === window) location.href = "http://ads.localhost:${port}/popad"</script>`,
  // Its countdown goes by the time of day, and it keeps the tab busy for ever if somebody
  // has touched that.
  "/w/angry": () => `<h1>Nearly there</h1><p>Your link comes in <span id="s">12</span> seconds</p><button id="go" disabled>Get Link</button>
    <script>const from = Date.now(); const i = setInterval(() => { if (Date.prototype.constructor !== Date) for (;;) window.x = (window.x ?? 0) + 1;
      const left = Math.max(0, 12 - Math.floor((Date.now() - from) / 1000)); s.textContent = left; if (!left) { clearInterval(i); go.disabled = false; } }, 400);
      go.onclick = () => (location.href = "/w/end");</script>`,
  // "Skip ad": the button is there before its address is.
  "/w/skip": () => `<h1>Our partner</h1><p>You can go on in <span class="counter">4</span> seconds</p><div class="skip-box"></div>
    <script>let n = 4; const i = setInterval(() => { document.querySelector(".counter").textContent = --n; if (n > 0) return; clearInterval(i);
      document.querySelector(".skip-box").innerHTML = '<a href="" id="go" onclick="return false">Skip Ad</a>';
      realLater(() => { go.href = "/w/end"; go.removeAttribute("onclick"); }, 6000); }, 1000);
      const realLater = (f, ms) => { const end = performance.now() + ms; const t = () => (performance.now() > end ? f() : requestAnimationFrame(t)); t(); };</script>`,
  // What its form answers. The server has a clock, and who asks too early has to begin again.
  "/w/given": () => `<h1>Useful things</h1><p>Your link comes in <span id="timer">5</span> seconds</p>
    <a class="get-link disabled" id="go" href="javascript:void(0)">Please wait...</a>
    <script>const given = ${Date.now()}; let n = 5;
      const i = setInterval(async () => { timer.textContent = --n; if (n > 0) return; clearInterval(i);
        const r = await fetch("/w/ask?given=" + given); if (!r.ok) return (document.body.textContent = "Bad request");
        go.href = await r.text(); go.textContent = "Get Link"; go.classList.remove("disabled"); }, 1000);</script>`,
  // A sign-up is no waiting page, even with a captcha and a button that is off.
  "/w/join": () => `<h1>New here?</h1><form><input type="email" name="email" placeholder="Email">
    <div class="g-recaptcha" style="width:300px;height:74px;background:#eee">I'm not a robot</div><button disabled>Continue</button></form>`,
  // A sale with a clock, and buttons that mean something else.
  "/w/shop": () => `<h1>Sale!</h1><p>Ends in <b id="s">90</b> seconds</p><button>Continue shopping and sign in</button><a href="/w/shop?2">Next post</a>
    <script>let n = 90; setInterval(() => (s.textContent = --n), 1000)</script>`,
  // A folder of links, handed to whatever download manager listens.
  "/w/folder": (port) => `<h1>My folder</h1><iframe name="to" hidden></iframe>
    <form action="http://127.0.0.1:9666/flash/addcrypted2" target="to" method="post"><input type="hidden" name="package" value="Old Film, all parts">
    <input type="hidden" name="jk" value="function f(){ return '${KEY}';}"><input type="hidden" name="crypted" value="${locked([1, 2, 3].map((n) => `http://files.localhost:${port}/Old.Film.part${n}.rar`))}">
    <button id="go">Click'n'Load</button></form>`,
};
const KEY = "31323334353637383930393837363534";
function locked(links) {
  const k = Buffer.from(KEY, "hex");
  const t = Buffer.from(links.join("\r\n"));
  const c = createCipheriv("aes-128-cbc", k, k).setAutoPadding(false);
  return Buffer.concat([c.update(Buffer.concat([t, Buffer.alloc((16 - (t.length % 16)) % 16)])), c.final()]).toString("base64");
}

function answer(host, path, port, method) {
  const t = truth(port);
  const ok = (body, type = "text/html; charset=utf-8", more = {}) => [200, { "Content-Type": type, ...more }, body];
  const to = (url) => [302, { Location: url }, ""];
  if (path.startsWith("/stream/")) {
    const open = { "Access-Control-Allow-Origin": "*" };
    if (LISTS[path]) return ok(LISTS[path], "application/vnd.apple.mpegurl", open);
    const media = new URL(`../../crates/engine/tests/media/${path.split("/").pop()}`, import.meta.url);
    return ok(readFileSync(media), "video/mp2t", open);
  }
  if (path === "/w/post") return to("/w/3");
  if (path.startsWith("/w/given") && method !== "POST") return to("/w/gate");
  if (path.startsWith("/w/ask")) {
    const early = Date.now() - Number(path.split("=")[1]) < 4500;
    return early ? [403, {}, "too early"] : ok(`http://films.localhost:${port}/w/end`, "text/plain");
  }
  if (path === "/pixel" || path === "/used")
    return ok("x", "text/plain", { "Set-Cookie": path === "/used" ? "before=1; Path=/; Secure; SameSite=None; Max-Age=999" : ["uid=77; Path=/; Secure; SameSite=None; Max-Age=999", "here=1; Path=/; Max-Age=999"] });
  if (path === "/w/crumbs" || (host === "goal.localhost" && waits[path]))
    return ok(page("Useful things", waits[path](port)), undefined, { "Set-Cookie": "visit=1; Path=/; Max-Age=999" });
  if (waits[path.split("?")[0]]) return ok(page("Useful things", waits[path.split("?")[0]](port)));
  if (host === "played.localhost" && path.startsWith("/playlist")) return ok(playlist());
  if (host === "played.localhost")
    // One of them does not let itself be opened inside of a page.
    return path === "/alone" ? [200, { "content-type": "text/html; charset=utf-8", "x-frame-options": "DENY" }, played(port, path)] : ok(played(port, path.includes("v=locked") ? "/locked" : path));
  if (path === "/@maker") return ok(profile(port));
  if (path.startsWith("/profile-data-")) {
    const { clip, later } = posted(port);
    const items = path.endsWith("1") ? [clip(2)] : [{ ...later, user: { username: "maker" } }];
    return ok(JSON.stringify({ items }), "application/json");
  }
  if (path.startsWith("/big/")) return ok(readFileSync(new URL("../src/icon.png", import.meta.url)), "image/png");
  if (path === "/feed") return ok(feed(port));
  if (path === "/posts-data") return ok(JSON.stringify({ data: { items: [posted(port).later] } }), "application/json");
  if (path.startsWith("/posts/")) {
    const film = path.includes(".mp4");
    const file = film ? "../../crates/engine/tests/media/both.mp4" : "../src/icon.png";
    return ok(readFileSync(new URL(file, import.meta.url)), film ? "video/mp4" : "image/png", { "Access-Control-Allow-Origin": "*" });
  }
  if (path === "/social/1") return ok(social(port, true));
  if (path === "/social/loose") return ok(social(port, false));
  if (path === "/social-data") return ok("for (;;);" + careful({ data: careful({ film: film(port, 2, 9.5) }) }), "text/javascript");
  if (path.startsWith("/social/only-")) {
    const u = new URL(path, "http://x");
    const all = readFileSync(new URL(`../../crates/engine/tests/media${u.pathname.slice(7)}`, import.meta.url));
    const [a, b] = ["bytestart", "byteend"].map((k) => u.searchParams.get(k));
    return ok(a ? all.subarray(Number(a), Number(b) + 1) : all, "video/mp4", { "Access-Control-Allow-Origin": "*" });
  }
  if (path === "/watch") return ok(watch(port, "master.m3u8"));
  if (path === "/watch-drm") return ok(watch(port, "drm.m3u8"));
  if (path === "/controls")
    return ok(
      page(
        "Holiday - Films",
        `<div style="position:relative;width:560px;height:320px"><video id="v" src="/1080p.mp4" style="width:560px;height:320px;background:#777"></video>
        <div style="position:absolute;inset:0" aria-label="player"></div>
        <button onclick="pressed = 1" style="position:absolute;left:4px;top:4px;margin:0;width:48px;height:48px;border-radius:50%">Mute</button>
        <input type="range" style="position:absolute;left:56px;top:16px;width:120px">
        <button onclick="pressed = 1" style="position:absolute;right:4px;top:4px;margin:0;width:48px;height:48px">Menu</button></div>`,
      ),
    );
  if (path === "/plain")
    return ok(page("Home video - Films", `<video id="v" src="/1080p.mp4" style="width:500px;height:300px"></video>`));
  // Files of several sizes, side by side.
  if (path === "/beside")
    return ok(page("Three sizes - Films", `<video id="v" style="width:500px;height:300px;background:#777"><source src="/1080p.mp4" type="video/mp4" size="1080">
      <source src="/720p.mp4" type="video/mp4" size="720"><source src="/720p.webm" type="video/webm" size="720"><source src="/4k.webm" type="video/webm" label="2160p"></video>`));
  if (path === "/720p.mp4") return ok(Buffer.alloc(2_000_000, 7), "video/mp4");
  if (path === "/1080p.mp4") return ok(Buffer.alloc(3_000_000, 7), "video/mp4");
  if (path.startsWith("/slow/")) return ok(Buffer.alloc(6_000_000, 7), "application/zip");
  if (host === "films.localhost") return path === "/" ? ok(main(port)) : ok(page("Films", `<p>${path}`));
  if (host === "files.localhost")
    return ok(Buffer.alloc(3_000_000, 7), "application/octet-stream", { "Accept-Ranges": "bytes" });
  if (host === "short.localhost") {
    if (path === "/c/1") return to("/c/2");
    if (path === "/c/2") return to(`http://ads.localhost:${port}/count?then=/c/3`);
    if (path === "/c/3") return to(t.chain);
    if (path === "/wait")
      // The button appears after 15 seconds; the address was there all along.
      return ok(
        page(
          "Please wait",
          `<h1>Your link is almost ready</h1><a class="big" href="http://ads.localhost:${port}/offer?id=2">DOWNLOAD</a>
           <p id="n">15</p><a id="go" style="display:none">Get link</a>
           <script>const real = atob("${b64(t.timer)}"); let n = 15;
           setInterval(() => { if (--n <= 0) { go.href = real; go.style.display = ""; } }, 1000)</script>`,
        ),
      );
    if (path === "/meta") return ok(`<meta http-equiv="refresh" content="3; url=${t.meta}">` + page("Moving", "…"));
    if (path === "/human")
      return ok(page("One more step", `<div class="h-captcha" data-sitekey="test"></div><button>Continue</button>`));
  }
  if (host === "ads.localhost") {
    if (path.startsWith("/count")) return to(`http://short.localhost:${port}/c/3`);
    if (path === "/frame") return ok(page("ad", `<a class="big" href="/offer?id=3">Download (fast)</a>`));
    if (path.endsWith(".exe")) return ok(Buffer.from("MZ not a program"), "application/x-msdownload");
    return ok(page("You won!", `<h1>AD ${path}</h1>`));
  }
  return [404, {}, "nothing"];
}

/** Port 0: any free one. */
export function serve(port = 0) {
  const seen = [];
  const server = http.createServer((q, r) => {
    const host = (q.headers.host ?? "").split(":")[0];
    seen.push(`${host}${q.url}`);
    // A link that works only once, like many sites give out.
    const again = q.url.includes("once") && seen.filter((s) => s === `${host}${q.url}`).length > 1;
    if (again) return r.writeHead(403).end("used");
    const [code, head, body] = answer(host, q.url, server.address().port, q.method);
    // Parts of files, as Thrust asks for them.
    const part = /^bytes=(\d+)-(\d*)$/.exec(q.headers.range ?? "");
    if (part && code === 200 && q.url.startsWith("/social/only-")) {
      const from = Number(part[1]);
      const to = Math.min(part[2] ? Number(part[2]) + 1 : body.length, body.length);
      r.writeHead(206, { ...head, "Content-Range": `bytes ${from}-${to - 1}/${body.length}`, "Content-Length": to - from });
      return r.end(body.subarray(from, to));
    }
    r.writeHead(code, { ...head, "Content-Length": Buffer.byteLength(body) });
    if (q.method !== "HEAD" && q.url.startsWith("/slow/")) {
      // Half a megabyte at a time, so that there is a "while it downloads".
      let at = 0;
      const more = setInterval(() => {
        if (r.destroyed) return clearInterval(more);
        r.write(body.subarray(at, (at += 500_000)));
        if (at >= body.length) r.end(clearInterval(more));
      }, 350);
      return;
    }
    r.end(q.method === "HEAD" ? undefined : body);
  });
  return new Promise((done) =>
    server.listen(port, "127.0.0.1", () => done({ port: server.address().port, seen, close: () => server.close() })),
  );
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  const s = await serve(Number(process.argv[2] ?? 8477));
  console.log(`http://films.localhost:${s.port}/`);
}
