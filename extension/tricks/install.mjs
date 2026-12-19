// The life of the extension in a real browser: an old version, the update to this
// one, sleep, removing it, and installing it again. A new start of the browser
// cannot be tried: what DevTools install is gone then, unlike by hand.
//   node extension/tricks/install.mjs            CHROME=<brave.exe> for Brave
//   THRUST_REAL=1 ...                              also hands a file to the installed Thrust
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { nap, start, until } from "./drive.mjs";
import { serve } from "./serve.mjs";

const here = fileURLToPath(new URL("..", import.meta.url));
const version = JSON.parse(readFileSync(join(here, "manifest.json"))).version;
/** The first version that people could have installed. */
const FIRST = "42758b6";

const web = await serve();
const home = mkdtempSync(join(tmpdir(), "thrust-extension-"));
const folder = join(home, "extension");
const b = start();
let failed = false;

async function step(name, f) {
  if (failed) return; // each one stands on the one before
  try {
    await f();
    console.log(`ok   ${name}`);
  } catch (e) {
    failed = true;
    console.log(`FAIL ${name}\n     ${e.stack}`);
  }
}

const install = async () => (await b.send("Extensions.loadUnpacked", { path: folder })).id;
const popup = (id) => b.Tab.at(`chrome-extension://${id}/popup.html`);
const film = `http://films.localhost:${web.port}/watch`;

/** The whole of it: a page plays a film, and the button is there. */
async function works(id) {
  const p = await popup(id);
  assert.equal(await p.run("chrome.runtime.getManifest().version"), version);
  // A moment after the update; nobody opens a page in the same instant.
  await until("its scripts", () => p.run("chrome.scripting.getRegisteredContentScripts().then((a) => a.length >= 2)"));
  const t = await b.Tab.at(film);
  await until("the player", () => t.run("window.done === true"));
  const ask = (m) => p.run(`chrome.runtime.sendMessage(${JSON.stringify(m)})`);
  const tab = await p.run(`chrome.tabs.query({}).then((a) => a.find((t) => t.url === ${JSON.stringify(film)}).id)`);
  const found = await until("the video", async () => {
    const v = await ask({ do: "videos", tab });
    return v.length && v;
  });
  assert.deepEqual(found.map((v) => v.save), ["Old Film, part 1"]);
  await until("the button", async () => {
    await t.move(300 + Math.random() * 50, 250);
    await nap(250);
    return hasButton(t);
  });
  return { p, t };
}
const hasButton = (t) =>
  t.run("[...document.documentElement.children].some((e) => e.style.zIndex === '2147483647' && e.style.display === 'block')");

/** Make this copy of the extension a newer one. */
function raise(place, to) {
  for (const [f, a, b] of [["background.js", `VERSION = "${version}"`, `VERSION = "${to}"`], ["manifest.json", `"version": "${version}"`, `"version": "${to}"`]]) {
    const text = readFileSync(join(place, f), "utf8");
    assert.ok(text.includes(a), f);
    writeFileSync(join(place, f), text.replace(a, b));
  }
}

let id, page;
await step("the first version of all installs", async () => {
  const old = spawnSync("git", ["archive", "--format=tar", FIRST, "extension"], { cwd: join(here, ".."), maxBuffer: 1 << 26 });
  assert.equal(old.status, 0, "this needs the history of the project");
  assert.equal(spawnSync("tar", ["-xf", "-"], { cwd: home, input: old.stdout }).status, 0);
  id = await install();
  const p = await popup(id);
  assert.notEqual(await p.run("chrome.runtime.getManifest().version"), version);
  // Somebody has changed a setting.
  await p.run("chrome.storage.local.set({ minSize: 8388608 })");
  await p.close();
});

await step("the update keeps the settings, and everything new works at once", async () => {
  rmSync(folder, { recursive: true });
  cpSync(here, folder, { recursive: true, filter: (f) => !f.includes("tricks") });
  assert.equal(await install(), id, "it must stay the same extension");
  const { p, t } = await works(id);
  assert.equal(await p.run("chrome.storage.local.get('minSize').then((s) => s.minSize)"), 8388608);
  await t.close();
  await p.close();
});

// Who loads it from a folder has this switch on. Without it a browser would not start it again.
const developer = async (c) =>
  (await c.Tab.at("chrome://extensions/")).run(
    "new Promise((r) => chrome.developerPrivate.updateProfileConfiguration({ inDeveloperMode: true }, () => r(1)))",
  );
await developer(b);
await step("a newer version in its folder: it takes that by itself, but not while it is in use", async () => {
  const now = async (p) => p.run("chrome.runtime.getManifest().version");
  const wake = async () => {
    const w = (await b.targets()).find((t) => t.type === "service_worker" && t.url.includes(id));
    if (w) await b.send("Target.closeTarget", { targetId: w.targetId });
    return b.Tab.at(film); // it hears of the film
  };
  raise(folder, "99.0");
  let p = await popup(id);
  let t = await wake();
  await nap(22_000);
  assert.equal(await now(p), version, "a page of ours is open");
  await p.close();
  await t.close();
  t = await wake();
  await nap(22_500);
  await until("the new version", async () => {
    p = await popup(id);
    if ((await now(p).catch(() => "")) === "99.0") return true;
    await p.close();
  });
  await p.close();
  await t.close();
  cpSync(here, folder, { recursive: true, filter: (f) => !f.includes("tricks") });
  assert.equal(await install(), id);
});

await step("a newer version that came while the browser was closed", async () => {
  const place = join(home, "closed");
  cpSync(here, place, { recursive: true, filter: (f) => !f.includes("tricks") });
  // The worker says which of them runs. The browser's own word is not enough.
  writeFileSync(join(place, "background.js"), `${readFileSync(join(place, "background.js"), "utf8")}\nchrome.storage.local.set({ ran: VERSION });\n`);
  const more = [`--load-extension=${place}`, "--disable-features=DisableLoadExtensionCommandLineSwitch"];
  const ran = async (c) => {
    const p = await c.Tab.at(`chrome-extension://${id}/popup.html`);
    const v = await p.run("chrome.storage.local.get('ran').then((s) => s.ran)").catch(() => null);
    await p.close();
    return v;
  };
  let c = start(undefined, more);
  await nap(1500);
  await nap(1500);
  const first = await ran(c);
  await c.stop();
  if (!first) return console.log("     (not tried: this browser takes no extension from its command line)");
  assert.equal(first, version);
  raise(place, "99.0");
  c = start(c.profile, more);
  await nap(3000);
  const old = await ran(c);
  await developer(c); // a browser without a window forgets this switch when it closes
  await nap(21_000);
  await until("the new worker", async () => (await ran(c)) === "99.0");
  console.log(`     (the browser itself went on with ${old})`);
  await c.stop();
  c.forget();
});

await step("the browser puts it to sleep, and it wakes up with what it knew", async () => {
  const { p, t } = await works(id);
  const tab = await p.run(`chrome.tabs.query({}).then((a) => a.find((t) => t.url === ${JSON.stringify(film)}).id)`);
  const worker = async () => (await b.targets()).find((t) => t.type === "service_worker" && t.url.includes(id));
  const before = await until("the worker", worker);
  await b.send("Target.closeTarget", { targetId: before.targetId });
  await until("its sleep", async () => (await worker())?.targetId !== before.targetId);
  const found = await p.run(`chrome.runtime.sendMessage({ do: "videos", tab: ${tab} })`);
  assert.deepEqual(found.map((v) => v.save), ["Old Film, part 1"]);
  await p.close();
  page = t;
});

await step("removed, it leaves nothing behind", async () => {
  await b.send("Extensions.uninstall", { id });
  await nap(500);
  // The old script is still in the open page. It must do no harm there.
  await page.run("window.trouble = []; addEventListener('error', (e) => trouble.push(e.message)); addEventListener('unhandledrejection', (e) => trouble.push(String(e.reason)))");
  for (let i = 0; i < 4; i++) {
    await page.move(300 + i * 20, 250);
    await nap(200);
  }
  await page.click(90, 115);
  await nap(300);
  assert.deepEqual(await page.run("trouble"), []);
  await page.close();
  const t = await b.Tab.at(film);
  await until("the player", () => t.run("window.done === true"));
  for (let i = 0; i < 4; i++) {
    await t.move(300 + i * 20, 250);
    await nap(200);
  }
  assert.equal(await hasButton(t), false);
  await t.close();
  const all = (await b.targets()).filter((t) => t.url.includes(id));
  assert.deepEqual(all, []);
});

await step("installed again, it is like new", async () => {
  assert.equal(await install(), id);
  const { p, t } = await works(id);
  assert.deepEqual(await p.run("chrome.storage.local.get('minSize')"), {});
  if (process.env.THRUST_REAL) {
    assert.equal(await p.run("chrome.runtime.sendMessage({ do: 'hello' })"), true, "Thrust is not connected here");
    await b.send("Browser.setDownloadBehavior", { behavior: "allow", downloadPath: join(home, "files") });
    const url = `http://127.0.0.1:${web.port}/slow/holiday.zip`;
    await t.run(`location.href = ${JSON.stringify(url)}`);
    const list = join(b.profile, "thrust", "state.json");
    await until("Thrust has the file", async () => {
      const items = existsSync(list) ? JSON.parse(readFileSync(list)).list.items : [];
      return items.some((i) => i.link === url && i.path);
    }, 30_000);
  }
});

await b.stop();
web.close();
// The window that was opened for this test alone.
if (process.env.THRUST_REAL && process.platform === "win32") {
  const mine = `Get-CimInstance Win32_Process -Filter "Name='thrust-gui.exe'" | Where-Object { $_.CommandLine -match '--quiet' -and $_.CreationDate -gt (Get-Date).AddSeconds(-${Math.ceil(process.uptime())}) } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force }`;
  spawnSync("powershell", ["-NoProfile", "-Command", mine]);
  await nap(500);
}
b.forget();
rmSync(home, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
process.exit(failed ? 1 : 0);
