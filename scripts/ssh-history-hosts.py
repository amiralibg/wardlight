#!/usr/bin/env python3
"""Turns the ssh commands in your shell history into an SSH config that
`wardlight import` reads as SSH hosts.

    python3 scripts/ssh-history-hosts.py > history-hosts.conf
    wardlight import history-hosts.conf

It reads zsh history (~/.zsh_history, $ZDOTDIR/.zsh_history and
$XDG_STATE_HOME/zsh/history), bash and fish history, or the files you name.
Terminals like Ghostty, iTerm or Terminal.app don't keep their own command
history; the shell does, so this covers whatever terminal you typed into.

For each host it keeps the users you connect as at least --min-uses times
(default 2), or the one you use most when none reaches that. A host typed
without a user gets the user `ssh -G` resolves (your config or login name);
nothing connects anywhere. Only the parsed host, user, port, key and jump
host are written, never the rest of the command line.
"""

import argparse
import collections
import os
import re
import shlex
import subprocess
import sys

OPTS_WITH_ARG = set("BbcDEeFIiJLlmOoPpQRSWw")


def history_files():
    home = os.path.expanduser("~")
    state = os.environ.get("XDG_STATE_HOME", os.path.join(home, ".local/state"))
    zdot = os.environ.get("ZDOTDIR", os.path.join(home, ".config/zsh"))
    candidates = [
        os.path.join(home, ".zsh_history"),
        os.path.join(zdot, ".zsh_history"),
        os.path.join(state, "zsh/history"),
        os.path.join(home, ".bash_history"),
        os.path.join(home, ".local/share/fish/fish_history"),
    ]
    seen, out = set(), []
    for c in candidates:
        r = os.path.realpath(c)
        if os.path.isfile(r) and r not in seen:
            seen.add(r)
            out.append(c)
    return out


def commands(path):
    """Yields each command line (zsh extended history, plain, or fish)."""
    text = open(path, "rb").read().decode("utf-8", "replace")
    fish = path.endswith("fish_history")
    cur = None
    for line in text.split("\n"):
        if fish:
            if line.startswith("- cmd: "):
                yield line[7:]
            continue
        m = re.match(r"^: \d+:\d+;(.*)$", line)
        if m:
            if cur is not None:
                yield cur
            cur = m.group(1)
        elif cur is not None and cur.endswith("\\"):
            cur = cur[:-1] + "\n" + line
        else:
            if cur is not None:
                yield cur
            cur = line if line.strip() else None
    if cur is not None:
        yield cur


def ssh_targets(cmd):
    """(user, host, port, identity, jump) for each `ssh` call in a command."""
    for part in re.split(r"&&|\|\||;|\|", cmd):
        try:
            toks = shlex.split(part)
        except ValueError:
            continue
        idx = next((i for i, t in enumerate(toks) if t == "ssh" or t.endswith("/ssh")), None)
        if idx is None:
            continue
        user = port = key = jump = dest = None
        args, i = toks[idx + 1 :], 0
        while i < len(args):
            a = args[i]
            if a.startswith("-") and len(a) > 1 and dest is None:
                flag = a[1]
                val = None
                if flag in OPTS_WITH_ARG:
                    val = a[2:] or (args[i + 1] if i + 1 < len(args) else None)
                    if not a[2:]:
                        i += 1
                if flag == "p":
                    port = val
                elif flag == "l":
                    user = val
                elif flag == "i":
                    key = val
                elif flag == "J":
                    jump = val
            elif dest is None:
                dest = a
            else:
                break  # the rest is the remote command
            i += 1
        if not dest:
            continue
        m = re.match(r"^ssh://(?:([^@/]+)@)?([^:/]+)(?::(\d+))?", dest)
        if m:
            user, host, port = user or m.group(1), m.group(2), port or m.group(3)
        elif "@" in dest:
            u, host = dest.rsplit("@", 1)
            user = user or u
        else:
            host = dest
        if not re.match(r"^[A-Za-z0-9._\-]+$", host) or (port and not port.isdigit()):
            continue
        yield user, host, int(port or 22), key, jump


def resolved_user(host):
    try:
        out = subprocess.run(["ssh", "-G", host], capture_output=True, text=True, timeout=5, stdin=subprocess.DEVNULL).stdout
    except (OSError, subprocess.TimeoutExpired):
        return None
    for line in out.splitlines():
        if line.startswith("user "):
            return line[5:].strip()
    return None


def alias_for(host):
    return host.replace(".", "-") if re.match(r"^[\d.]+$", host) else host


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("files", nargs="*", help="history files (default: the usual zsh, bash and fish ones)")
    ap.add_argument("--min-uses", type=int, default=2, help="keep a user seen at least this often (default 2)")
    a = ap.parse_args()
    files = a.files or history_files()
    if not files:
        sys.exit("No shell history found. Name the file: ssh-history-hosts.py ~/.zsh_history")

    uses = collections.Counter()
    extra = {}
    for f in files:
        for cmd in commands(f):
            for user, host, port, key, jump in ssh_targets(cmd):
                k = (user, host, port)
                uses[k] += 1
                e = extra.setdefault(k, {})
                e["key"] = key or e.get("key")
                e["jump"] = jump or e.get("jump")

    # Fill in missing users, then fold (user, host, port) duplicates together.
    folded = collections.Counter()
    info = {}
    cache = {}
    for typed, n in uses.items():
        user, host, port = typed
        if not user:
            if host not in cache:
                cache[host] = resolved_user(host)
            user = cache[host] or ""
        k = (user, host, port)
        folded[k] += n
        e = info.setdefault(k, {})
        for f in ("key", "jump"):
            e[f] = e.get(f) or extra[typed].get(f)

    by_host = collections.defaultdict(list)
    for (user, host, port), n in folded.items():
        by_host[host].append((n, user, port))

    print(f"# SSH hosts from shell history ({', '.join(files)}).")
    print("# Import with: wardlight import <this file>")
    skipped = []
    for host in sorted(by_host, key=lambda h: -max(n for n, _, _ in by_host[h])):
        rows = sorted(by_host[host], key=lambda r: -r[0])
        keep = [r for r in rows if r[0] >= a.min_uses] or rows[:1]
        skipped += [f"{u or '?'}@{host} ({n}×)" for n, u, _ in rows if (n, u, _) not in keep]
        for i, (n, user, port) in enumerate(keep):
            base = alias_for(host)
            alias = base if i == 0 else f"{user}-{base}"
            e = info.get((user, host, port), {})
            print(f"\n# used {n}×")
            print(f"Host {alias}")
            print(f"  HostName {host}")
            if user:
                print(f"  User {user}")
            if port != 22:
                print(f"  Port {port}")
            if e.get("key"):
                print(f"  IdentityFile {e['key']}")
            if e.get("jump"):
                print(f"  ProxyJump {e['jump']}")
    if skipped:
        print("\n# Left out (used less than --min-uses):")
        for s in skipped:
            print(f"#   {s}")


if __name__ == "__main__":
    main()
