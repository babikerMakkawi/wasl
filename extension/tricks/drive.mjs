// A browser to test with: a real one, with a profile of its own. Set CHROME to the
// program of another one, Brave for example. SHOW=1 opens real windows.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const program = [
  process.env.CHROME,
  "C:/Program Files/Google/Chrome/Application/chrome.exe",
  "/usr/bin/google-chrome",
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
].find((p) => p && existsSync(p));
assert.ok(program, "no Chrome here; set CHROME");
export const language = process.env.THRUST_LANG ?? "en";
export const pictures = process.argv[2];
export const nap = (ms) => new Promise((r) => setTimeout(r, ms));
export async function until(what, f, ms = 15_000) {
  const end = Date.now() + ms;
  for (;;) {
    const v = await f().catch(() => null);
    if (v) return v;
    if (Date.now() > end) throw new Error(`waited too long for: ${what}`);
    await nap(100);
  }
}

/** `profile`: an old one, to start the same browser again. */
export function start(profile = mkdtempSync(join(tmpdir(), "thrust-chrome-")), more = []) {
  const browser = spawn(
    program,
    [
      ...(process.env.SHOW ? [] : ["--headless=new"]),
      "--remote-debugging-pipe",
      "--enable-unsafe-extension-debugging",
      `--user-data-dir=${profile}`,
      "--no-first-run",
      "--mute-audio", // the test films have a tone, and somebody may sit at this computer
      ...more,
      "--no-default-browser-check",
      "--disable-background-networking",
      "--disable-popup-blocking", // the shield has to do it, not Chrome
      "--window-size=1200,900",
      `--lang=${language}`,
      "about:blank",
    ],
    {
      stdio: ["ignore", "ignore", "ignore", "pipe", "pipe"],
      // If Thrust is connected here, it must use a list of its own, not yours.
      env: { ...process.env, THRUST_HOME: join(profile, "thrust"), LANGUAGE: language },
    },
  );
  // ---- the DevTools protocol, over the pipe
  let last = 0;
  const open = new Map();
  let rest = "";
  browser.stdio[4].on("data", (d) => {
    rest += d;
    const all = rest.split("\0");
    rest = all.pop();
    for (const one of all) {
      const m = JSON.parse(one);
      const w = open.get(m.id);
      if (!w) continue;
      open.delete(m.id);
      m.error ? w.no(new Error(`${w.method}: ${m.error.message}`)) : w.yes(m.result);
    }
  });
  const send = (method, params = {}, sessionId) =>
    new Promise((yes, no) => {
      open.set(++last, { yes, no, method });
      browser.stdio[3].write(`${JSON.stringify({ id: last, method, params, sessionId })}\0`);
    });
  const targets = async () => (await send("Target.getTargets")).targetInfos;

  class Tab {
    static async of(targetId) {
      const t = new Tab();
      t.id = targetId;
      t.session = (await send("Target.attachToTarget", { targetId, flatten: true })).sessionId;
      return t;
    }
    static async at(url) {
      const t = await Tab.of((await send("Target.createTarget", { url })).targetId);
      await until(url, () => t.run("document.readyState === 'complete' && location.href !== 'about:blank'"));
      return t;
    }
    async run(expression) {
      const r = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true }, this.session);
      if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
      return r.result.value;
    }
    async click(x, y) {
      for (const type of ["mousePressed", "mouseReleased"])
        await send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 }, this.session);
    }
    async move(x, y) {
      await send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y }, this.session);
    }
    async middle(selector) {
      return this.run(`(() => { const r = document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
    }
    async picture(name) {
      if (!pictures) return;
      const { data } = await send("Page.captureScreenshot", { captureBeyondViewport: true }, this.session);
      writeFileSync(join(pictures, `${name}.png`), Buffer.from(data, "base64"));
    }
    close = () => send("Target.closeTarget", { targetId: this.id });
  }

  async function stop() {
    await Promise.race([send("Browser.close").catch(() => {}), nap(3000)]);
    browser.kill();
    await nap(500);
  }
  const forget = () => {
    try {
      rmSync(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
    } catch {
      console.log(`     (still in use, left behind: ${profile})`);
    }
  };
  return { profile, send, targets, Tab, stop, forget };
}
