// Installs, updates and removes Thrust for real, in a folder of its own: nothing of
// yours is touched. Its window opens for a moment.
//   node crates/app/setup.mjs <thrust-gui.exe>
import assert from "node:assert/strict";
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { appendFileSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const exe = resolve(process.argv[2] ?? "target/release/thrust-gui.exe");
const place = mkdtempSync(join(tmpdir(), "thrust-place-"));
const home = join(place, "home");
const app = join(place, "app", "Thrust.exe");
const setup = join(place, "Thrust-Setup.exe");
const env = { ...process.env, THRUST_PLACE: place, THRUST_HOME: home, THRUST_ALONE: "1" };
const nap = (ms) => new Promise((r) => setTimeout(r, ms));
const until = async (what, f, ms = 25_000) => {
  for (const end = Date.now() + ms; Date.now() < end; await nap(150)) if (f()) return;
  throw new Error(`waited too long for: ${what}`);
};
const running = () =>
  execFileSync("powershell", ["-NoProfile", "-Command", `Get-Process | Where-Object { $_.Path -like '${place}*' } | ForEach-Object Id`])
    .toString().split(/\s+/).filter(Boolean);
const key = `HKCU\\Software\\ThrustTest\\${place.split(/[\\/]/).pop()}`;
// What the program takes of the disk, by Windows. Setup keeps it compressed.
const onDisk = () => {
  const ask = `$t = Add-Type -PassThru -Name D -Namespace T '[DllImport("kernel32.dll", CharSet = CharSet.Unicode)] public static extern uint GetCompressedFileSizeW(string f, out uint h);'; $h = 0; $t::GetCompressedFileSizeW('${app}', [ref]$h)`;
  return Number(execFileSync("powershell", ["-NoProfile", "-Command", ask]).toString());
};
const packed = () => {
  const [is, was] = [onDisk(), statSync(app).size];
  assert.ok(is > 0 && is < was * 0.6, `${is} of ${was} bytes on the disk`);
  const told = spawnSync("reg", ["query", key, "/v", "EstimatedSize"]).stdout.toString().match(/0x\w+/)[0];
  assert.equal(Number(told), is >> 10, "Windows lists what it really takes");
  assert.ok(readFileSync(app).equals(readFileSync(setup)), "the same bytes");
  return `${(was / 1e6).toFixed(1)} MB take ${(is / 1e6).toFixed(1)}`;
};
const listed = () => spawnSync("reg", ["query", key, "/v", "DisplayName"]).status === 0;

let failed = false;
try {
  mkdirSync(home);
  writeFileSync(join(home, "state.json"), JSON.stringify({ settings: { dir: place, watch_clipboard: false }, list: { next_id: 0, items: [] } }));
  copyFileSync(exe, setup);

  const began = Date.now();
  spawnSync(setup, { env, stdio: "ignore", timeout: 40_000 });
  const took = Date.now() - began;
  assert.ok(existsSync(app) && existsSync(join(place, "menu", "Thrust.lnk")) && listed());
  await until("the window", () => running().length === 1 && existsSync(join(home, "lock")));
  await nap(2500);
  const [first] = running();
  console.log("ok   one double-click: installed, in the Start menu, and open");
  console.log(`ok   ${packed()}; the setup took ${(took / 1000).toFixed(1)} s`);

  // The "new version": the same program with a few more bytes at its end.
  appendFileSync(setup, "newer");
  spawnSync(setup, { env, stdio: "ignore", timeout: 40_000 });
  await until("the new window", () => running().length === 1 && running()[0] !== first);
  assert.equal(statSync(app).size, statSync(setup).size);
  assert.deepEqual(readdirSync(join(place, "app")), ["Thrust.exe"]);
  assert.ok(readFileSync(join(home, "state.json")).length > 10);
  await nap(2500);
  console.log("ok   an update closes the open one, takes its place and opens again");
  console.log(`ok   ${packed()} after the update, too`);

  const link = `(New-Object -ComObject WScript.Shell).CreateShortcut('${join(place, "menu", "Thrust.lnk")}').TargetPath`;
  assert.equal(execFileSync("powershell", ["-NoProfile", "-Command", link]).toString().trim().toLowerCase(), app.toLowerCase());
  console.log("ok   the Start menu leads to it");

  const command = spawnSync("reg", ["query", `${key}\\with\\shell\\open\\command`, "/ve"]).stdout.toString();
  assert.ok(command.toLowerCase().includes(`"${app.toLowerCase()}" "%1"`), command);
  for (const e of [".mkv", ".mp4", ".mp3"]) assert.equal(spawnSync("reg", ["query", `${key}\\with\\SupportedTypes`, "/v", e]).status, 0, e);
  console.log("ok   Windows can offer it under Open with");

  await new Promise((r) => spawn(app, ["--uninstall", "--silent"], { env }).on("exit", r));
  await until("the end", () => running().length === 0);
  assert.ok(!existsSync(join(place, "app")) && !existsSync(join(place, "menu", "Thrust.lnk")) && !listed());
  assert.notEqual(spawnSync("reg", ["query", `${key}\\with`]).status, 0, "nothing is offered any more");
  assert.ok(existsSync(join(home, "state.json")), "the list stays unless somebody says no");
  console.log("ok   removed: program, shortcut and entry are gone, the list is kept");
} catch (e) {
  failed = true;
  console.log("FAIL", e.stack);
  for (const id of running()) spawnSync("taskkill", ["/PID", id, "/F"]);
}
spawnSync("reg", ["delete", key, "/f"]);
await nap(500);
rmSync(place, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
process.exit(failed ? 1 : 0);
