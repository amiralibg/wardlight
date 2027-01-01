// End to end: a real browser with the extension, the real helper, and the
// Wardlight demo. Nobody's keyboard, focus, profile or vault is touched.
//
//   node scripts/browser-e2e/run.mjs chrome|ardia|zen [--pictures <folder>] [--only <name>]
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import net from "node:net";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";

import * as browsers from "./browsers.mjs";
import { start as startSites } from "./sites.mjs";

const { until } = browsers;
const repo = fileURLToPath(new URL("../..", import.meta.url));
const [which, ...rest] = process.argv.slice(2);
const flag = (n) => (rest.includes(n) ? rest[rest.indexOf(n) + 1] : null);
const pictures = flag("--pictures");
const only = flag("--only");
const exe = process.env.WARDLIGHT ?? `${repo}target/debug/wardlight`;
const dir = mkdtempSync("/tmp/wl-e2e-");

// ----------------------------------------------------------------- the demo
let app, demo, lines;
function launch() {
  app = spawn(exe, ["--demo", "--drive", "--open", "passwords", "--theme", flag("--theme") ?? "dark", ...(flag("--window") ? ["--window", flag("--window")] : [])], { stdio: ["pipe", "pipe", "inherit"] });
  demo = `${process.env.TMPDIR.replace(/\/$/, "")}/wardlight-demo-${app.pid}`;
  lines = createInterface({ input: app.stdout })[Symbol.asyncIterator]();
  // The same place to find it, whichever demo is running.
  rmSync(`${dir}/socket`, { force: true });
  symlinkSync(`${demo}/browser.sock`, `${dir}/socket`);
  tell("unlock");
  return when("the demo to open", (s) => s.open);
}
async function quit() {
  const gone = new Promise((r) => app.on("exit", r));
  app.kill();
  await gone;
  rmSync(demo, { recursive: true, force: true });
}
const tell = (l) => app.stdin.write(`${l}\n`);
async function state() {
  tell("state");
  return JSON.parse((await lines.next()).value);
}
const when = (what, test) => until(what, async () => { const s = await state(); return test(s) ? s : null; });

// ------------------------------------------------------------- the extension
// The helper as browsers start it, pointed at the demo's socket. `exec`
// keeps the browser its parent, which is what the app checks.
const host = `${dir}/helper`;
writeFileSync(host, `#!/bin/sh\nexec "${exe}" --browser-socket "${dir}/socket" "$@"\n`, { mode: 0o755 });
const home = `${dir}/home`;
mkdirSync(home);

const sites = await startSites(dir);
let b;
let failed = 0;
let n = 0;

const values = (sel = "input") => b.run(`[...document.querySelectorAll(${JSON.stringify(sel)})].map((i) => i.value)`);
const lantern = () => until("the lantern", () => b.lantern());
async function fresh(url) {
  await b.go(url);
  const l = await lantern();
  // Long enough in plain sight to be clicked.
  await new Promise((r) => setTimeout(r, 700));
  return b.lantern() ?? l;
}
const nothingFilled = async () => {
  await new Promise((r) => setTimeout(r, 500));
  assert.ok((await values()).every((v) => v === ""), "a field was filled");
};
const lit = async (want) => b.lit && assert.equal(await until("the light", async () => ((await b.lit()) === want ? "yes" : null)), "yes");
/** The app's own windows, newest first: `WID` prints a process's window ids. */
const snap = async (name) => {
  if (!pictures || !process.env.WID) return;
  await new Promise((r) => setTimeout(r, 900));
  const [id] = execFileSync(process.env.WID, [String(app.pid)], { encoding: "utf8" }).split(/\s+/);
  execFileSync("screencapture", ["-x", "-o", "-l", id, `${pictures}/${name}.png`]);
};
const shoot = async (name) => pictures && b.picture(`${pictures}/${which}-${name}.png`);

async function test(name, f) {
  if (only && !name.includes(only)) return;
  n++;
  try {
    await f();
    console.log(`  ok  ${name}`);
  } catch (e) {
    failed++;
    console.log(`FAIL  ${name}\n      ${String(e.stack).split("\n").slice(0, 4).join("\n      ")}\n      ${JSON.stringify(await state())}`);
    await b.picture(`${dir}/fail-${n}.png`).catch(() => {});
  }
}

try {
  await launch();
  tell("add Google|sam@gmail.example|https://accounts.google.com");
  const named = { ardia: "com.ardia.browser/Chromium", chrome: "Google/Chrome", zen: "Mozilla" }[which];
  const manifest = `${demo}/home/Library/Application Support/${named}/NativeMessagingHosts/dev.wardlight.browser.json`;
  assert.ok(!existsSync(manifest));
  // Copied out, because the demo's folder goes with it.
  const [ext, xpi] = [`${dir}/extension`, `${dir}/wardlight.xpi`];
  tell(`set-up ${which}`);
  await until("setting up", () => existsSync(`${demo}/browser/version`));
  cpSync(`${demo}/browser/Wardlight extension`, ext, { recursive: true });
  cpSync(`${demo}/browser/Wardlight for Zen.xpi`, xpi);
  const m = JSON.parse(readFileSync(manifest, "utf8"));
  assert.equal(m.path, realpathSync(exe));
  if (pictures) {
    tell("show settings");
    await new Promise((r) => setTimeout(r, 500));
    tell("show settings at 1150");
    await snap("settings-waiting");
  }
  b = await browsers[which]({ dir, ext, xpi, host, sites, home });
  await b.tab("https://github.com/login");
  const asked = await when("the question", (s) => s.asks);
  assert.match(asked.asks, /^Fill logins in (Ardia|Chrome|Zen)\?$/);
  // How quick access knows which browser is in front.
  assert.deepEqual(asked.browsers, [b.child.pid]);
  const l = await lantern();
  await lit(false);
  await shoot("before");
  await snap("allow");
  const unlitDom = (await b.lantern()).html;
  tell("allow");
  await when("the answer", (s) => !s.asks);

  await test("the page can't tell whether there's a login", async () => {
    await lit(true);
    const now = await b.lantern();
    assert.equal(now.html, unlitDom);
    assert.equal(now.shadow, null);
    assert.ok(l);
  });
  await test("one click fills", async () => {
    const at = await fresh("https://github.com/login");
    await shoot("lantern");
    await b.click(at);
    await until("the password", async () => (await values("#password"))[0]);
    const [user, pass] = await values();
    assert.equal(user, "octo-dev");
    assert.equal(pass.length, 20);
    assert.equal(await b.run("document.activeElement.id"), "password");
    assert.equal((await state()).quick, null);
    await shoot("filled");
  });
  await test("the code, and the login it belongs to", async () => {
    await b.click(await fresh("https://github.com/2fa"));
    await until("the code", async () => /^\d{6}$/.test((await values())[0]));
    await shoot("code");
  });
  await test("one box per digit", async () => {
    await b.click(await fresh("https://github.com/boxes"));
    await until("the code", async () => /^\d{6}$/.test((await values()).join("")));
  });
  await test("the password follows to the next page", async () => {
    await b.click(await fresh("https://accounts.google.com/identifier"));
    await until("the user name", async () => (await values())[0] === "sam@gmail.example");
    await b.go("https://accounts.google.com/pwd");
    await until("the password", async () => (await values())[0] === "pw-sam@gmail.example");
  });
  await test("fields in shadow roots", async () => {
    await b.click(await fresh("https://www.figma.com/login"));
    await until("both", () => b.run(`[...document.querySelectorAll("x-field")].every((x) => x.shadowRoot.querySelector("input").value)`));
  });
  await test("a page with a strict content policy", async () => {
    await b.click(await fresh("https://github.com/strict"));
    await until("the password", async () => (await values())[1]);
    await shoot("strict");
  });
  await test("a Persian page", async () => {
    const at = await fresh("https://bank.example/login");
    const field = await b.run(`(() => { const r = document.querySelector("#u").getBoundingClientRect(); return [r.left, r.right]; })()`);
    assert.ok(at.x < (field[0] + field[1]) / 2, "on the left, where the text isn't");
    await shoot("persian");
    await b.click(at);
    await until("both", async () => (await values()).every(Boolean));
    assert.equal((await values())[0], "sam.rivera");
  });
  await test("a frame of the same site", async () => {
    await b.go("https://gist.github.com/login");
    await new Promise((r) => setTimeout(r, 1500));
    tell("quick");
    const s = await when("quick access", (s) => s.quick);
    assert.deepEqual(s.quick.rows[0].slice(1), ["GitHub", "octo-dev", "Fill"]);
    tell("choose 0");
    await when("it to close", (s) => !s.quick);
  });

  await test("quick access offers the site in front, and Return fills", async () => {
    await fresh("https://linear.app/login");
    tell("quick");
    const s = await when("quick access", (s) => s.quick);
    assert.deepEqual(s.quick.rows[0], ["", "Linear", "sam@northwind.dev", "Fill"]);
    assert.equal(s.quick.rows[1][0], "Servers");
    await snap("quick");
    tell("choose 0");
    await until("both", async () => (await values()).every(Boolean));
    await when("it to close", (s) => !s.quick);
  });
  await test("nothing to fill: the login is still first, and Return copies", async () => {
    await b.go("https://github.com/home");
    tell("quick");
    const s = await when("quick access", (s) => s.quick);
    assert.deepEqual(s.quick.rows[0], ["", "GitHub", "octo-dev", null]);
    tell("choose 0");
    await when("the copy", (s) => s.copied);
  });
  tell("add GitHub bot|northwind-bot|https://github.com");
  for (let i = 0; i < Number(flag("--times") ?? 1); i++) await test("several logins open quick access to choose", async () => {
    await b.click(await fresh("https://github.com/login"));
    const s = await when("quick access", (s) => s.quick);
    // The one used last comes first.
    assert.deepEqual(s.quick.rows.slice(0, 2).map((r) => r[1]), i ? ["GitHub bot", "GitHub"] : ["GitHub", "GitHub bot"]);
    assert.deepEqual([s.quick.rows[0][0], s.quick.rows[1][0], s.quick.rows[1][3]], ["", "More for this site", "Fill"]);
    await nothingFilled();
    await snap("quick-several");
    tell(`choose ${i ? 0 : 1}`);
    await until("the bot", async () => (await values())[0] === "northwind-bot");
  });
  await test("open and fill", async () => {
    tell("expect Bank of Example");
    await b.go("https://github.com/login");
    await nothingFilled();
    await b.go("https://bank.example/login");
    await until("both", async () => (await values()).every(Boolean));
    await b.go("https://bank.example/login");
    await nothingFilled();
  });
  await test("locked: the click waits, and unlocking carries on", async () => {
    tell("lock");
    await when("the lock", (s) => !s.open);
    const at = await fresh("https://linear.app/login");
    await lit(false);
    await b.click(at);
    const s = await when("the lock screen", (s) => s.waiting);
    assert.match(s.waiting, /^(Ardia|Chrome|Zen) is waiting to sign in to linear\.app$/);
    await nothingFilled();
    await snap("locked");
    tell("unlock");
    await until("both", async () => (await values()).every(Boolean));
  });

  if (pictures) {
    tell("show settings");
    await new Promise((r) => setTimeout(r, 500));
    tell("show settings at 1150");
    await snap("settings");
    tell("show passwords");
    await snap("login");
  }
  for (const [name, url] of [["a lookalike", "https://github.com.evil.example/login"], ["a neighbour on a shared host", "https://octo.github.io/login"], ["plain http", "http://bank.example/login"]]) {
    await test(`${name} gets nothing`, async () => {
      const at = await fresh(url);
      await lit(false);
      await b.click(at);
      await nothingFilled();
      const s = await state();
      if (s.quick) {
        assert.ok(s.quick.rows.every((r) => r[3] === null), "offered to fill");
        assert.match(s.quick.nothing, /^No login for /);
        tell("quick");
        await when("it to close", (s) => !s.quick);
      }
    });
  }
  await test("a frame on somebody else's page gets nothing", async () => {
    await b.go("https://evil.example/login");
    await new Promise((r) => setTimeout(r, 1200));
    tell("quick");
    const s = await when("quick access", (s) => s.quick);
    assert.ok(s.quick.rows.every((r) => r[3] === null), "offered to fill");
    tell("quick");
    await when("it to close", (s) => !s.quick);
  });
  for (const trick of ["covered", "faded"]) {
    for (let i = 0; i < Number(flag("--times") ?? 1); i++) await test(`a click on a ${trick} lantern asks instead`, async () => {
      await b.click(await fresh(`https://linear.app/${trick}`));
      await when("quick access", (s) => s.quick);
      await nothingFilled();
      tell("quick");
      await when("it to close", (s) => !s.quick);
    });
  }
  await test("a field that was hidden since gets nothing", async () => {
    await b.go("https://linear.app/hides");
    tell("quick");
    await when("quick access", (s) => s.quick);
    tell("choose 0");
    await nothingFilled();
  });
  await test("no lantern where you choose a new password", async () => {
    await b.go("https://github.com/join");
    await new Promise((r) => setTimeout(r, 900));
    assert.equal(await b.lantern(), null);
  });

  const listen = (c) => new Promise((r) => { let got = Buffer.alloc(0); c.on("data", (d) => (got = Buffer.concat([got, d]))); c.on("close", () => r(got)); c.on("error", () => r(got)); setTimeout(() => r(got), 1500); });
  const frame = (o) => { const t = Buffer.from(JSON.stringify(o)); const h = Buffer.alloc(4); h.writeUInt32LE(t.length); return Buffer.concat([h, t]); };
  await test("a program on the socket hears nothing", async () => {
    const c = net.connect(`${demo}/browser.sock`);
    c.write(frame({ say: "hello", token: "" }));
    assert.equal((await listen(c)).length, 0);
  });
  await test("the helper, started by something that isn't a browser, hears nothing", async () => {
    const c = spawn(host, ["chrome-extension://fbbnobbbhjmfgdiojggplijlplibdmpe/"], { stdio: ["pipe", "pipe", "ignore"] });
    c.stdin.write(frame({ say: "hello", token: "" }));
    const got = (await Promise.race([listen(c.stdout)])).toString();
    c.kill();
    assert.ok(got.includes("closed") && !got.includes("hello"), got);
  });
  await test("Wardlight quits, and comes back", async () => {
    await fresh("https://linear.app/login");
    await quit();
    await until("the lantern to go", async () => !(await b.lantern()));
    await launch();
    // Another vault, which hasn't allowed this browser.
    await when("the question", (s) => s.asks);
    tell("allow");
    await when("the answer", (s) => !s.asks);
    await b.click(await fresh("https://linear.app/login"));
    await until("both", async () => (await values()).every(Boolean));
  });
} catch (e) {
  failed++;
  console.log(`FAIL  ${e.stack}`);
  await b?.picture(`${dir}/fail.png`).catch(() => {});
} finally {
  const gone = b && new Promise((r) => b.child.on("exit", r));
  b?.kill();
  app?.kill();
  await Promise.race([gone, new Promise((r) => setTimeout(r, 5000))]);
  sites.stop();
  rmSync(demo, { recursive: true, force: true });
}
console.log(failed ? `${failed} of ${n} failed; look in ${dir}` : `all ${n} passed in ${which}`);
if (!failed) {
  // macOS protects the Downloads folder Zen made in its pretend home.
  if (which === "zen") execFileSync("chmod", ["-RN", home]);
  rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
}
process.exit(failed ? 1 : 0);
