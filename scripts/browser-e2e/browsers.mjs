// Real browsers on throwaway profiles, hidden, each behind the same few
// functions: open, run, click, find the lantern, take a picture.
import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import net from "node:net";

const wait = (ms) => new Promise((r) => setTimeout(r, ms));

export async function until(what, test, ms = 8000) {
  const end = Date.now() + ms;
  for (;;) {
    const v = await test();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`);
    await wait(60);
  }
}

/** Where the page itself would find the lantern: an element it can't look into. */
const LANTERN = `(() => { const e = [...document.querySelectorAll("div")].find((d) => getComputedStyle(d).zIndex === "2147483647" && getComputedStyle(d).pointerEvents !== "none"); if (!e) return null; const r = e.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2, html: e.outerHTML, shadow: e.shadowRoot }; })()`;

function manifest(dir, host, body) {
  mkdirSync(dir, { recursive: true });
  writeFileSync(`${dir}/dev.wardlight.browser.json`, JSON.stringify({ name: "dev.wardlight.browser", description: "Wardlight", path: host, type: "stdio", ...body }));
}

const CHROMIUM = { allowed_origins: ["chrome-extension://fbbnobbbhjmfgdiojggplijlplibdmpe/"] };
const PLAIN = "HttpsUpgrades,HttpsFirstBalancedMode,HttpsFirstBalancedModeAutoEnable";
const rules = (s) => `--host-resolver-rules=MAP *:443 127.0.0.1:${s.https}, MAP *:80 127.0.0.1:${s.http}`;

class Chromium {
  #n = 0;
  #open = new Map();
  constructor(send, child, kill) {
    Object.assign(this, { send, child, kill });
  }
  hear(text) {
    const m = JSON.parse(text);
    const [ok, no] = this.#open.get(m.id) ?? [];
    this.#open.delete(m.id);
    m.error ? no?.(new Error(m.error.message)) : ok?.(m.result);
  }
  cmd(method, params = {}, sessionId = undefined) {
    const id = ++this.#n;
    this.send(JSON.stringify({ id, method, params, sessionId }));
    return new Promise((ok, no) => this.#open.set(id, [ok, no]));
  }
  on(method, params) {
    return this.cmd(method, params, this.session);
  }
  async tab(url) {
    const { targetId } = await this.cmd("Target.createTarget", { url: "about:blank" });
    ({ sessionId: this.session } = await this.cmd("Target.attachToTarget", { targetId, flatten: true }));
    await this.on("Page.enable");
    await this.on("Runtime.enable");
    await this.go(url);
  }
  async go(url) {
    await this.on("Page.navigate", { url });
    await until(`${url} to load`, () => this.run(`location.href.startsWith(${JSON.stringify(url)}) && document.readyState === "complete"`));
  }
  async run(expression) {
    const r = await this.on("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
    return r.result.value;
  }
  lantern() {
    return this.run(LANTERN);
  }
  /** Only the debugger can see into the closed root. */
  async lit() {
    const { root } = await this.on("DOM.getDocument", { depth: -1, pierce: true });
    const find = (n) => (n.localName === "button" && n.attributes?.includes("Fill with Wardlight") ? n : [...(n.children ?? []), ...(n.shadowRoots ?? []), ...(n.contentDocument ? [n.contentDocument] : [])].map(find).find(Boolean));
    const b = find(root);
    return b ? /255, 181, 71/.test(b.attributes[b.attributes.indexOf("style") + 1]) : null;
  }
  async click({ x, y }) {
    for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await this.on("Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" ? "none" : "left", clickCount: 1 });
  }
  async picture(file) {
    const { data } = await this.on("Page.captureScreenshot", { format: "png" });
    writeFileSync(file, Buffer.from(data, "base64"));
  }
}

/** Chrome, headless, over a pipe (the only way it still takes an unpacked extension by itself). */
export async function chrome({ dir, ext, host, sites }) {
  const profile = `${dir}/chrome`;
  manifest(`${profile}/NativeMessagingHosts`, host, CHROMIUM);
  const child = spawn("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", ["--headless=new", `--user-data-dir=${profile}`, "--no-first-run", "--use-mock-keychain", "--remote-debugging-pipe", "--enable-unsafe-extension-debugging", "--ignore-certificate-errors", `--disable-features=${PLAIN}`, "--window-size=1100,760", rules(sites), "about:blank"], { stdio: ["ignore", "ignore", "ignore", "pipe", "pipe"] });
  const b = new Chromium((t) => child.stdio[3].write(`${t}\0`), child, () => child.kill());
  let rest = "";
  child.stdio[4].on("data", (d) => {
    const parts = (rest + d).split("\0");
    rest = parts.pop();
    parts.forEach((p) => b.hear(p));
  });
  await b.cmd("Extensions.loadUnpacked", { path: ext });
  return b;
}

/** Ardia's own hidden test mode: a second copy with its own data folder that never takes focus. */
export async function ardia({ dir, ext, host, sites }) {
  const data = `${dir}/ardia`;
  const port = 9300 + Math.floor(Math.random() * 600);
  manifest(`${data}/Chromium/NativeMessagingHosts`, host, CHROMIUM);
  const child = spawn("/Applications/Ardia.app/Contents/MacOS/Ardia", ["--background", "--no-onboarding", "--no-ipc", "--use-mock-keychain", "--ignore-certificate-errors", `--load-extension=${ext}`, `--disable-features=DisableLoadExtensionCommandLineSwitch,${PLAIN}`, rules(sites)], {
    env: { ...process.env, ARDIA_BACKGROUND: "1", ARDIA_DATA_DIR: data, ARDIA_REMOTE_DEBUGGING_PORT: String(port) },
    stdio: "ignore",
  });
  const at = await until("Ardia's debugger", () => fetch(`http://127.0.0.1:${port}/json/version`).then((r) => r.json()).catch(() => null), 30_000);
  const ws = new WebSocket(at.webSocketDebuggerUrl);
  await new Promise((r) => (ws.onopen = r));
  const b = new Chromium((t) => ws.send(t), child, () => child.kill());
  ws.onmessage = (e) => b.hear(e.data);
  return b;
}

/** Zen, headless, over Marionette. The extension goes in unsigned and for good, as the person would install it. */
export async function zen({ dir, xpi, host, sites, home }) {
  const profile = `${dir}/zen`;
  const port = 2900 + Math.floor(Math.random() * 600);
  mkdirSync(profile, { recursive: true });
  manifest(`${home}/Library/Application Support/Mozilla/NativeMessagingHosts`, host, { allowed_extensions: ["autofill@wardlight.dev"] });
  const prefs = {
    "marionette.port": port,
    "xpinstall.signatures.required": false,
    "network.dns.forceResolve": "127.0.0.1",
    "network.socket.forcePort": `443=${sites.https};80=${sites.http}`,
    "dom.security.https_first": false,
    "dom.security.https_only_mode": false,
    "browser.shell.checkDefaultBrowser": false,
    "zen.welcome-screen.seen": true,
    "app.update.enabled": false,
    "network.stricttransportsecurity.preloadlist": false,
    "security.cert_pinning.enforcement_level": 0,
  };
  writeFileSync(`${profile}/user.js`, Object.entries(prefs).map(([k, v]) => `user_pref(${JSON.stringify(k)}, ${JSON.stringify(v)});`).join("\n"));
  const child = spawn("/Applications/Zen.app/Contents/MacOS/zen", ["--headless", "--marionette", "--no-remote", "--profile", profile, "--width=1100", "--height=760"], { env: { ...process.env, HOME: home, CFFIXED_USER_HOME: home, MOZ_REMOTE_ALLOW_SYSTEM_ACCESS: "1" }, stdio: ["ignore", "ignore", "pipe"] });
  const s = await until("Zen's Marionette", () => new Promise((r) => { const c = net.connect(port, "127.0.0.1", () => r(c)); c.on("error", () => r(null)); }), 30_000);
  let buf = Buffer.alloc(0);
  let n = 0;
  const open = new Map();
  s.on("data", (d) => {
    buf = Buffer.concat([buf, d]);
    for (;;) {
      const i = buf.indexOf(":");
      const len = Number(buf.subarray(0, i));
      if (i < 0 || buf.length < i + 1 + len) return;
      const m = JSON.parse(buf.subarray(i + 1, i + 1 + len));
      buf = buf.subarray(i + 1 + len);
      if (!Array.isArray(m)) continue;
      const [ok, no] = open.get(m[1]) ?? [];
      m[2] ? no?.(new Error(`${m[2].error}: ${m[2].message} ${String(m[2].stacktrace).slice(0, 300)}`)) : ok?.(m[3]);
    }
  });
  const cmd = (name, params = {}) => {
    const t = JSON.stringify([0, ++n, name, params]);
    s.write(`${Buffer.byteLength(t)}:${t}`);
    return new Promise((ok, no) => open.set(n, [ok, no]));
  };
  await cmd("WebDriver:NewSession", { acceptInsecureCerts: true, capabilities: { alwaysMatch: { acceptInsecureCerts: true } } });
  await cmd("Addon:Install", { path: xpi, temporary: false });
  const b = {
    child,
    kill: () => child.kill(),
    cmd,
    async tab(url) {
      // Zen starts on a placeholder tab that extensions aren't told about.
      const { handle } = await cmd("WebDriver:NewWindow", { type: "tab", focus: true });
      await cmd("WebDriver:SwitchToWindow", { handle, focus: true });
      await b.go(url);
    },
    go: (url) => cmd("WebDriver:Navigate", { url }),
    run: async (e) => (await cmd("WebDriver:ExecuteScript", { script: `return (${e})`, args: [] })).value,
    lantern: () => b.run(LANTERN),
    async click({ x, y }) {
      const move = { type: "pointerMove", duration: 0, x: Math.round(x), y: Math.round(y), origin: "viewport" };
      await cmd("WebDriver:PerformActions", { actions: [{ type: "pointer", id: "m", parameters: { pointerType: "mouse" }, actions: [move, { type: "pointerDown", button: 0 }, { type: "pointerUp", button: 0 }] }] });
    },
    async picture(file) {
      writeFileSync(file, Buffer.from((await cmd("WebDriver:TakeScreenshot", { full: false })).value, "base64"));
    },
  };
  return b;
}
