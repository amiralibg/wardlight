// The extension's middle: pages on one side, the Wardlight app on the other.
//
// It decides nothing. It tells the app which page is asking, taking the
// address from the browser and never from the page, and carries back a yes or
// no, or the one login the person just asked for. Nothing is kept but the
// token the app gave this browser when it was allowed.
"use strict";

const api = globalThis.browser ?? globalThis.chrome;
const HELPER = "dev.wardlight.browser";
const PATIENCE = 3000;

let port = null;
let status = "closed";
let retry = 1000;
let asked = 0;
/** Questions to the app that haven't been answered: id → resolve. */
const open = new Map();
/** Where a tab's sign-in fields are, while the app waits to hear: resolve. */
let here = null;

// ------------------------------------------------------------------ the app

function connect() {
  if (port) return;
  port = api.runtime.connectNative(HELPER);
  port.onMessage.addListener((m) => {
    retry = 1000;
    hear(m).catch((e) => console.warn("wardlight:", e));
  });
  port.onDisconnect.addListener(() => {
    // Reading it keeps Chrome from logging an error: the helper may simply
    // not be set up yet.
    void api.runtime.lastError;
    port = null;
    change("closed");
    setTimeout(connect, retry);
    retry = Math.min(retry * 2, 60_000);
  });
}

const say = (m) => port?.postMessage(m);

function ask(m) {
  const id = ++asked;
  return new Promise((resolve) => {
    open.set(id, resolve);
    setTimeout(() => answer(id, null), PATIENCE);
    say({ ...m, id });
  });
}

function answer(id, value) {
  open.get(id)?.(value);
  open.delete(id);
}

async function hear(m) {
  switch (m.tell) {
    case "hello": {
      const { token = "" } = await api.storage.local.get("token");
      say({ say: "hello", token, version: api.runtime.getManifest().version });
      break;
    }
    case "status":
      change(m.status);
      break;
    case "welcome":
      await api.storage.local.set({ token: m.token });
      break;
    case "lit":
      answer(m.id, m.lit);
      break;
    case "front":
      say({ say: "front", id: m.id, ...(await front()) });
      break;
    case "fill":
      say({ say: "filled", id: m.id, ok: await fill(m) });
      break;
    // The app was updated and put a newer extension in our folder.
    case "reload":
      api.runtime.reload();
      break;
  }
}

/** Pages in front look again when the app opens, locks or unlocks. */
async function change(to) {
  if (to === status) return;
  status = to;
  for (const resolve of open.values()) resolve(null);
  open.clear();
  for (const t of await api.tabs.query({ active: true })) tell(t.id, { do: "again" });
}

// ---------------------------------------------------------------- the pages

/** Messages to pages without our script (settings, the store) just fail. */
const tell = (tab, m, where) => api.tabs.sendMessage(tab, m, where).catch(() => null);

/** A frame as the browser describes it. */
const formOf = (sender, fields) => ({
  url: sender.url ?? "",
  top: sender.tab?.url ?? "",
  fields,
  at: { tab: sender.tab?.id, frame: sender.frameId, doc: sender.documentId },
});

async function front() {
  const [tab] = await api.tabs.query({ active: true, lastFocusedWindow: true });
  if (!tab) return {};
  const { focused } = await api.windows.get(tab.windowId);
  const form = await new Promise((resolve) => {
    here = { tab: tab.id, resolve };
    setTimeout(() => resolve(null), 80);
    tell(tab.id, { do: "where" }).then((r) => r ?? resolve(null));
  });
  here = null;
  return { focused, url: tab.url ?? "", form };
}

async function fill({ at, origin, user, pass, code }) {
  const tab = await api.tabs.get(at.tab).catch(() => null);
  if (!tab?.active) return false;
  // Chrome can name the very document that asked; a page that took its place
  // gets nothing. Elsewhere the page's origin is checked again in the frame.
  const where = at.doc ? { documentId: at.doc } : { frameId: at.frame };
  const r = await tell(at.tab, { do: "fill", origin, user, pass, code }, where);
  return r?.ok === true;
}

api.runtime.onMessage.addListener((m, sender, reply) => {
  if (sender.id !== api.runtime.id || !sender.tab) return false;
  connect();
  switch (m.ask) {
    case "look":
      look(m, sender).then(reply);
      return true;
    case "want":
      if (sender.tab.active) say({ say: "want", form: formOf(sender, m.fields), sure: m.sure === true });
      return false;
    case "here":
      if (here?.tab === sender.tab.id) here.resolve(formOf(sender, m.fields));
      return false;
  }
  return false;
});

/** Is there a login here? Shown only as a light, in the same lantern. */
async function look({ fields }, sender) {
  if (status === "closed") return { show: false, lit: false };
  const lit = status === "open" && (await ask({ say: "look", form: formOf(sender, fields), active: sender.tab.active }));
  return { show: true, lit: lit === true };
}

connect();
// Registered so the browser starts us with it.
api.runtime.onStartup.addListener(connect);
api.runtime.onInstalled.addListener(connect);
