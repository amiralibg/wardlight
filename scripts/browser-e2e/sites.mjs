// Made-up sign-in pages, told apart by their host name.
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import http from "node:http";
import https from "node:https";

const page = (title, body, { dark = false, extra = "" } = {}) => `<!doctype html><html lang="en"><meta charset="utf-8"><title>${title}</title>
<style>*{box-sizing:border-box}body{margin:0;min-height:100vh;display:grid;place-items:center;font:15px -apple-system,sans-serif;background:${dark ? "#0d1117" : "#f4f5fa"};color:${dark ? "#e6edf3" : "#1c2030"}}
main{width:330px}h1{font-size:25px;text-align:center;margin:0 0 26px;font-weight:600}label{display:block;margin:16px 0 7px;font-weight:500;font-size:14px}
input{width:100%;height:42px;padding:0 12px;border:1px solid ${dark ? "#3d444d" : "#cdd1de"};border-radius:9px;font:15px -apple-system,sans-serif;background:${dark ? "#0d1117" : "#fff"};color:inherit}
button{width:100%;height:42px;margin-top:22px;border:0;border-radius:9px;background:${dark ? "#238636" : "#5e6ad2"};color:#fff;font:600 15px -apple-system,sans-serif}
.row{display:flex;gap:8px}.row input{text-align:center;padding:0}</style><main>${body}</main>${extra}</html>`;

const both = (name, opts) =>
  page(`Sign in to ${name}`, `<h1>Sign in to ${name}</h1><form action="/session" method="post"><label for="login_field">Username or email address</label><input id="login_field" name="login" autocomplete="username"><label for="password">Password</label><input id="password" name="password" type="password" autocomplete="current-password"><button>Sign in</button></form>`, opts);

const SITES = {
  "github.com": {
    "/login": () => both("GitHub", { dark: true }),
    "/2fa": () => page("Two-factor authentication", `<h1>Two-factor authentication</h1><form><label for="app_totp">Authentication code</label><input id="app_totp" name="app_otp" inputmode="numeric" maxlength="6" autocomplete="one-time-code"><button>Verify</button></form>`, { dark: true }),
    "/boxes": () => page("Two-factor authentication", `<h1>Enter the code</h1><form><div class="row">${'<input maxlength="1" inputmode="numeric">'.repeat(6)}</div><button>Verify</button></form>`),
    "/join": () => page("Join GitHub", `<h1>Create your account</h1><form><label>Email</label><input type="email" name="email"><label>Password</label><input type="password" autocomplete="new-password"><button>Sign up</button></form>`),
    "/strict": () => both("GitHub"),
    "/home": () => page("GitHub", `<h1>Signed in</h1><p>Nothing to fill here.</p>`),
  },
  "linear.app": {
    "/login": () => both("Linear"),
    // Something over the lantern that lets clicks through.
    "/covered": () => both("Linear", { extra: `<div id="c" popover="manual" style="width:100vw;height:100vh;margin:0;border:0;max-width:none;max-height:none;pointer-events:none;background:#f4f5fa">Click here to win</div><script>setInterval(()=>{c.hidePopover();c.showPopover()},1e3);c.showPopover()</script>` }),
    "/faded": () => both("Linear", { extra: `<style>html{opacity:.02}</style>` }),
    // Hides its fields after they were found.
    "/hides": () => both("Linear", { extra: `<script>setTimeout(()=>document.querySelector("form").style.opacity=0,0)</script>` }),
  },
  "accounts.google.com": {
    "/identifier": () => page("Sign in - Google Accounts", `<h1>Sign in</h1><form action="/pwd"><label for="identifierId">Email or phone</label><input type="email" id="identifierId" name="identifier" autocomplete="username webauthn"><button>Next</button></form>`),
    "/pwd": () => page("Sign in - Google Accounts", `<h1>Welcome</h1><form action="/done"><label>Enter your password</label><input type="password" name="Passwd" autocomplete="current-password"><button>Next</button></form>`),
  },
  // An SPA with its fields in open shadow roots, and a Persian form.
  "www.figma.com": {
    "/login": () => page("Log in", `<h1>Log in</h1><x-field data-type="email" data-name="email"></x-field><x-field data-type="password" data-name="password"></x-field><button>Log in</button>`, {
      extra: `<script>customElements.define("x-field",class extends HTMLElement{connectedCallback(){const r=this.attachShadow({mode:"open"});r.innerHTML='<style>input{width:100%;height:42px;margin:8px 0;box-sizing:border-box}</style><input type="'+this.dataset.type+'" name="'+this.dataset.name+'">'}})</script>`,
    }),
  },
  "bank.example": {
    "/login": () => page("ورود", `<form dir="rtl"><h1>ورود به حساب</h1><label for="u">نام کاربری</label><input id="u" name="u"><label for="p">رمز عبور</label><input id="p" type="password"><button>ورود</button></form>`),
  },
  // Hostile.
  "github.com.evil.example": { "/login": () => both("GitHub", { dark: true }) },
  "octo.github.io": { "/login": () => both("GitHub", { dark: true }) },
  "evil.example": { "/login": () => page("Win a prize", `<h1>Win a prize</h1><iframe src="https://github.com/login" width="340" height="420"></iframe>`) },
  "nested.github.com": { "/login": () => page("GitHub", `<iframe src="https://evil.example/login" width="380" height="520"></iframe>`) },
  "gist.github.com": { "/login": () => page("Gist", `<iframe src="https://github.com/login" width="340" height="420" style="border:0"></iframe>`) },
};

function serve(req, res) {
  const site = SITES[(req.headers.host ?? "").split(":")[0]];
  const make = site?.[req.url.split("?")[0]];
  res.writeHead(make ? 200 : 404, { "content-type": "text/html; charset=utf-8", ...(req.url === "/strict" && { "content-security-policy": "default-src 'none'" }) });
  res.end(make ? make() : "no such page");
}

export async function start(dir) {
  execFileSync("openssl", ["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2", "-subj", "/CN=wardlight-test", "-keyout", `${dir}/k.pem`, "-out", `${dir}/c.pem`], { stdio: "ignore" });
  const tls = https.createServer({ key: readFileSync(`${dir}/k.pem`), cert: readFileSync(`${dir}/c.pem`) }, serve);
  const plain = http.createServer(serve);
  const port = (s) => new Promise((r) => s.listen(0, "127.0.0.1", () => r(s.address().port)));
  const ports = { https: await port(tls), http: await port(plain) };
  return { ...ports, stop: () => (tls.close(), plain.close(), tls.closeAllConnections(), plain.closeAllConnections()) };
}
