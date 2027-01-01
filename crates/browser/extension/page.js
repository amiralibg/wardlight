// In the page: finds the sign-in fields, puts the lantern in one, and types
// what the app sends.
//
// The page can tell that Wardlight is installed, because an element appears.
// It can't tell whether there's a login for it: the lantern is there either
// way, and its light is inside a closed shadow root. Nothing is typed until
// the person clicks the lantern or asks for it in Wardlight.
(() => {
  "use strict";
  // The page itself, and frames directly in it. Deeper ones could have
  // somebody else's page around them, which the browser doesn't tell us.
  if (window !== window.top && window.parent !== window.top) return;

  const api = globalThis.browser ?? globalThis.chrome;
  const ask = (m) => {
    try {
      return Promise.resolve(api.runtime.sendMessage(m)).catch(() => null);
    } catch {
      // Updated or removed: this copy of the script is an orphan.
      stop();
      return Promise.resolve(null);
    }
  };

  // ------------------------------------------------------------ the fields

  const USER = /user|login|e-?mail|account|identifier|phone|mobile|member|customer|نام.?کاربری|کاربر|ایمیل|موبایل|تلفن/i;
  const CODE = /otp|totp|2fa|mfa|two.?factor|one.?time|verif|authenticat|security.?code|passcode|token|کد.?(تا[یئ]ید|ورود|یکبار)|رمز.?(پویا|یکبار)/i;
  const NOT_CODE = /zip|postal|promo|coupon|gift|discount|cvc|cvv|card|country|captcha|search|کد.?(پستی|تخفیف)/i;
  const SIGN_IN = /sign.?in|log.?in|signon|sso|auth|session|welcome.?back|ورود|وارد/i;
  const TYPED = new Set(["text", "email", "tel", "number", "url", "search", ""]);

  /** Every input, in open shadow roots too. */
  function inputs(root = document, out = [], left = { n: 20_000 }) {
    for (const el of root.querySelectorAll("*")) {
      if (--left.n < 0) break;
      if (el.localName === "input") out.push(el);
      else if (el.shadowRoot) inputs(el.shadowRoot, out, left);
    }
    return out;
  }

  /** Something the person can see and type in. Hidden fields get nothing. */
  function usable(el) {
    if (!el.isConnected || el.disabled || el.readOnly) return false;
    if (!(el.type === "password" || TYPED.has(el.type))) return false;
    if (el.checkVisibility && !el.checkVisibility({ opacityProperty: true, visibilityProperty: true, contentVisibilityAuto: true })) return false;
    const r = el.getBoundingClientRect();
    return r.width >= 12 && r.height >= 12 && r.right > 0 && r.bottom + scrollY > 0;
  }

  const auto = (el) => (el.getAttribute("autocomplete") ?? "").toLowerCase().split(/\s+/);
  const hint = (el) => [el.name, el.id, el.placeholder, el.getAttribute("aria-label"), ...[...(el.labels ?? [])].map((l) => l.textContent)].join(" ").slice(0, 400);

  function isCode(el) {
    if (auto(el).includes("one-time-code")) return true;
    const h = hint(el);
    if (!CODE.test(h) || NOT_CODE.test(h)) return false;
    return (el.maxLength >= 4 && el.maxLength <= 10) || el.inputMode === "numeric" || el.type === "number" || el.type === "tel";
  }

  /** One box per digit. */
  function boxes(all) {
    for (const first of all) {
      if (first.maxLength !== 1) continue;
      let around = first.parentElement;
      for (let up = 0; around && up < 4; up++, around = around.parentElement) {
        const row = all.filter((i) => i.maxLength === 1 && around.contains(i));
        if (row.length >= 4 && row.length <= 8) return row;
        if (row.length > 8) break;
      }
    }
    return null;
  }

  function signInPage(el) {
    const f = el.form;
    const around = f ?? document.body;
    const buttons = [...around.querySelectorAll("button, input[type=submit], h1, h2")].slice(0, 12).map((b) => b.value || b.textContent);
    return SIGN_IN.test([location.hostname, location.pathname, f?.getAttribute("action"), f?.id, f?.getAttribute("name"), document.title, ...buttons].join(" ").slice(0, 2000));
  }

  /** The page's sign-in fields, or null. */
  function find(near) {
    const all = inputs().filter(usable);
    const split = boxes(all);
    const code = split ?? all.filter(isCode).slice(0, 1);
    const passwords = all.filter((i) => i.type === "password" && !code.includes(i));
    // A field for a new password is for choosing one, not for an old one.
    const current = passwords.filter((i) => !auto(i).includes("new-password"));
    const pass = current.find((i) => i === near) ?? current.find((i) => auto(i).includes("current-password")) ?? (current.length === 1 ? current[0] : null);
    const names = all.filter((i) => i.type !== "password" && i.type !== "search" && !code.includes(i));
    let user = null;
    if (pass) {
      const before = names.filter((i) => i.form === pass.form && pass.getRootNode().compareDocumentPosition && earlier(i, pass));
      user = before.findLast((i) => auto(i).includes("username")) ?? before.findLast((i) => USER.test(hint(i))) ?? before.at(-1) ?? null;
    } else if (passwords.length === 0) {
      user = names.find((i) => auto(i).includes("username")) ?? names.find((i) => (i.type === "email" || auto(i).includes("email") || USER.test(hint(i))) && signInPage(i)) ?? null;
    }
    if (!pass && !user && code.length === 0) return null;
    return { user, pass, code };
  }

  /** Document order, across shadow roots. */
  function earlier(a, b) {
    const out = (el) => {
      const path = [el];
      for (let r = el.getRootNode(); r.host; r = r.host.getRootNode()) path.unshift(r.host);
      return path;
    };
    const [x, y] = [out(a), out(b)];
    const i = x.findIndex((el, n) => el !== y[n]);
    return i >= 0 && y[i] ? Boolean(x[i].compareDocumentPosition(y[i]) & Node.DOCUMENT_POSITION_FOLLOWING) : false;
  }

  const has = (f) => ({ user: Boolean(f?.user), pass: Boolean(f?.pass), code: Boolean(f?.code.length) });

  // ----------------------------------------------------------- the lantern

  // Set on the elements rather than in a stylesheet: a page's rules can't
  // outrank them, and a strict content policy can't refuse them.
  const wear = (el, styles) => {
    for (const [k, v] of Object.entries(styles)) if (el.style.getPropertyValue(k) !== v) el.style.setProperty(k, v, "important");
  };
  const INK = { light: { rim: "#4a5aa8", core: "#f0921b", off: "#7d86a6" }, dark: { rim: "#aebbff", core: "#ffb547", off: "#9aa3c4" } };
  const SVG = "http://www.w3.org/2000/svg";

  let fields = null;
  let anchor = null;
  let lantern = null;
  let looks = 0;

  function make() {
    const host = document.createElement("div");
    wear(host, { all: "initial", position: "fixed", "z-index": "2147483647" });
    const root = host.attachShadow({ mode: "closed" });
    const button = document.createElement("button");
    wear(button, { all: "unset", "box-sizing": "border-box", width: "100%", height: "100%", display: "grid", "place-items": "center", cursor: "pointer", "border-radius": "7px" });
    button.type = "button";
    button.tabIndex = -1;
    button.title = "Fill with Wardlight";
    const svg = document.createElementNS(SVG, "svg");
    svg.setAttribute("viewBox", "0 0 64 64");
    wear(svg, { width: "82%", height: "82%", display: "block" });
    const draw = (d) => {
      const p = document.createElementNS(SVG, "path");
      p.setAttribute("d", d);
      svg.append(p);
      return p;
    };
    const rim = draw("M32 6C39 9.5 46 11 53 11.5V29C53 43 44 52.5 32 58C20 52.5 11 43 11 29V11.5C18 11 25 9.5 32 6Z");
    rim.setAttribute("fill", "none");
    rim.setAttribute("stroke-width", "6");
    rim.setAttribute("stroke-linejoin", "round");
    const core = draw("M32 20C35.6 20 38.8 22.4 39.6 25.9C40.5 29.3 39 32.9 36 34.7L38.4 44H25.6L28 34.7C25 32.9 23.5 29.3 24.4 25.9C25.2 22.4 28.4 20 32 20Z");
    button.append(svg);
    root.append(button);
    // The field keeps the focus.
    button.addEventListener("pointerdown", (e) => e.preventDefault());
    button.addEventListener("mousedown", (e) => e.preventDefault());
    button.addEventListener("click", (e) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.isTrusted && fields) ask({ ask: "want", fields: has(fields), sure: inPlainSight() });
    });
    const l = { host, button, rim, core, seenSince: 0, tracks: false, lit: false, dark: false, over: false };
    for (const [type, over] of [["pointerenter", true], ["pointerleave", false]]) button.addEventListener(type, () => ((l.over = over), paint(l)));
    watchSight(l);
    return l;
  }

  function paint({ button, rim, core, lit, dark, over }) {
    const ink = INK[dark ? "dark" : "light"];
    rim.setAttribute("stroke", lit ? ink.rim : ink.off);
    core.setAttribute("fill", lit ? ink.core : ink.off);
    const glow = `radial-gradient(circle at 50% 52%, rgba(255, 181, 71, ${over ? 0.62 : 0.42}), rgba(255, 181, 71, ${over ? 0.12 : 0}) 70%)`;
    wear(button, { background: lit ? glow : over ? "rgba(128, 138, 180, 0.18)" : "none" });
  }

  // A page could lay something over the lantern, or fade it out, to get a
  // click meant for something else. A click that might be one of those opens
  // Wardlight to confirm instead of filling.
  function watchSight(l) {
    const seen = new IntersectionObserver(
      (es) => {
        const e = es.at(-1);
        l.tracks = typeof e.isVisible === "boolean" && seen.trackVisibility === true;
        if (!e.isVisible) l.seenSince = 0;
        else l.seenSince ||= performance.now();
      },
      { threshold: 1, trackVisibility: true, delay: 100 },
    );
    seen.observe(l.button);
    l.sight = seen;
  }

  function inPlainSight() {
    if (lantern.tracks) return lantern.seenSince > 0 && performance.now() - lantern.seenSince > 300;
    // Firefox can't say, so look for the two usual tricks.
    const at = lantern.host.getBoundingClientRect();
    for (let el = lantern.host.parentElement; el; el = el.parentElement) {
      const s = getComputedStyle(el);
      if (Number(s.opacity) < 0.95 || s.filter !== "none" || s.mixBlendMode !== "normal") return false;
    }
    for (const el of document.querySelectorAll("*")) {
      if (el === lantern.host || el.contains(lantern.host)) continue;
      const r = el.getBoundingClientRect();
      if (r.left < at.right && r.right > at.left && r.top < at.bottom && r.bottom > at.top && getComputedStyle(el).pointerEvents === "none" && el !== anchor && !el.contains(anchor)) return false;
    }
    return true;
  }

  function isDark(el) {
    for (let e = el; e; e = e.parentElement) {
      const m = getComputedStyle(e).backgroundColor.match(/[\d.]+/g)?.map(Number);
      if (m && (m[3] ?? 1) > 0.5) return 0.3 * m[0] + 0.59 * m[1] + 0.11 * m[2] < 128;
    }
    return matchMedia("(prefers-color-scheme: dark)").matches;
  }

  function place() {
    if (!lantern || !anchor) return;
    if (!usable(anchor)) return update();
    const r = anchor.getBoundingClientRect();
    const size = Math.max(16, Math.min(26, r.height - 8));
    const rtl = getComputedStyle(anchor).direction === "rtl";
    const y = r.top + (r.height - size) / 2;
    // Some fields have a button of their own there already.
    let x = 0;
    for (let n = 0; n < 4; n++) {
      const inset = 6 + n * (size + 4);
      x = rtl ? r.left + inset : r.right - size - inset;
      const top = anchor.getRootNode().elementsFromPoint(x + size / 2, y + size / 2).find((e) => e !== lantern.host);
      if (!top || top === anchor || top.contains(anchor) || top.localName === "label") break;
    }
    const px = (v) => `${Math.round(v)}px`;
    wear(lantern.host, { left: px(x), top: px(y), width: px(size), height: px(size) });
  }

  function remove() {
    lantern?.sight.disconnect();
    lantern?.host.remove();
    lantern = null;
  }

  function show(lit) {
    lantern ??= make();
    Object.assign(lantern, { lit, dark: isDark(anchor) });
    paint(lantern);
    // Everything outside an open modal dialog is out of reach.
    const home = anchor.closest("dialog[open]") ?? document.documentElement;
    if (lantern.host.parentNode !== home) home.append(lantern.host);
    place();
  }

  async function update(again = false) {
    const was = JSON.stringify(has(fields));
    const focus = deepFocus();
    fields = find(focus);
    const mine = fields ? [fields.user, fields.pass, ...fields.code].filter(Boolean) : [];
    const next = mine.includes(focus) ? focus : mine.includes(anchor) ? anchor : (mine[0] ?? null);
    const moved = next !== anchor;
    anchor = next;
    if (!anchor) return remove();
    if (!again && !moved && lantern && was === JSON.stringify(has(fields))) return place();
    const n = ++looks;
    const r = await ask({ ask: "look", fields: has(fields) });
    if (n !== looks || !anchor) return;
    r?.show ? show(r.lit) : remove();
  }

  function deepFocus() {
    let el = document.activeElement;
    while (el?.shadowRoot?.activeElement) el = el.shadowRoot.activeElement;
    return el;
  }

  // ------------------------------------------------------------- filling in

  const setValue = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;

  function type(el, text) {
    el.focus();
    // Past any `value` the page's framework put on the element, which then
    // notices the change from the events.
    setValue.call(el, text);
    el.dispatchEvent(new InputEvent("input", { bubbles: true, composed: true, inputType: "insertReplacementText", data: text }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
  }

  function fill({ origin, user, pass, code }) {
    if (location.origin !== origin) return false;
    const f = find(anchor);
    if (!f) return false;
    let done = false;
    if (user && f.user) {
      // Typed already, and some sites clear the password when it changes.
      if (f.user.value !== user) type(f.user, user);
      done = true;
    }
    if (pass && f.pass?.isConnected) {
      type(f.pass, pass);
      done = true;
    }
    if (code && f.code.length > 1) {
      [...code].slice(0, f.code.length).forEach((c, i) => f.code[i].isConnected && type(f.code[i], c));
      done = true;
    } else if (code && f.code[0]) {
      type(f.code[0], code);
      done = true;
    }
    return done;
  }

  // ------------------------------------------------------------------ watch

  api.runtime.onMessage.addListener((m, sender, reply) => {
    if (sender.id !== api.runtime.id) return false;
    if (m.do === "again") update(true);
    if (m.do === "where") {
      fields = find(deepFocus());
      if (!fields) return false;
      ask({ ask: "here", fields: has(fields) });
      reply(true);
    }
    if (m.do === "fill") reply({ ok: fill(m) });
    return false;
  });

  let due = 0;
  const soon = () => {
    if (!due) due = setTimeout(() => ((due = 0), update()), 250);
  };
  const changes = new MutationObserver(soon);
  const beat = setInterval(() => lantern && place(), 400);
  const follow = () => lantern && requestAnimationFrame(place);

  function stop() {
    changes.disconnect();
    clearInterval(beat);
    clearTimeout(due);
    remove();
  }

  changes.observe(document, { childList: true, subtree: true, attributes: true, attributeFilter: ["type", "class", "style", "hidden", "disabled", "open"] });
  addEventListener("focusin", () => update(), true);
  addEventListener("scroll", follow, { capture: true, passive: true });
  addEventListener("resize", follow, { passive: true });
  document.addEventListener("visibilitychange", () => document.visibilityState === "visible" && update(true));
  update();
})();
