// A training ground: the tricks of ad-heavy download pages, rebuilt for tests.
// Nothing here leaves this computer. `node extension/tricks/serve.mjs [port]`,
// then open http://films.localhost:8477/ in Chrome.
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

function answer(host, path, port) {
  const t = truth(port);
  const ok = (body, type = "text/html; charset=utf-8", more = {}) => [200, { "Content-Type": type, ...more }, body];
  const to = (url) => [302, { Location: url }, ""];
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
    const [code, head, body] = answer(host, q.url, server.address().port);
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
