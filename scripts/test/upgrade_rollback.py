#!/usr/bin/env python3
"""
Upgrade and rollback exactly as written in docs/部署与运维.md §4 and §5.

The bash blocks of those two sections are extracted from the document and run unchanged
(only the package path / backup directory placeholders are filled in) inside a Debian 13
systemd container, on a server deployed from an OLD release package that already has state:
a registered group node, a renamed node with a note, nodes_state.json, and a plaintext-era
backup. Checks: version, config untouched, existing credentials still valid, node profile and
registry kept, permissions, then the same after rollback.

Usage:  python3 -I scripts/test/upgrade_rollback.py OLD_PKG NEW_PKG
        (aarch64 server packages; e.g. .work/old5b/dist/... and dist/...)
Evidence: docs/evidence/T6/upgrade-rollback.txt
"""
import hashlib
import os
import re
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import acceptance as A  # noqa: E402

ROOT = A.ROOT
SRV, CLI = "up-srv", "up-cli"
PORT = 18400
DOC = os.path.join(ROOT, "docs", "部署与运维.md")
EVID = os.path.join(ROOT, "docs", "evidence", "T6", "upgrade-rollback.txt")
out = open(EVID, "w")
res = []


def log(msg):
    line = f"[{time.strftime('%H:%M:%S')}] {msg}"
    print(line, flush=True)
    out.write(line + "\n")
    out.flush()


def sh(*a, check=True):
    r = subprocess.run(a, capture_output=True, text=True)
    if check and r.returncode:
        raise RuntimeError(f"{a}: {r.stdout}{r.stderr}")
    return r.stdout + r.stderr


def bash(script, check=True):
    return sh("docker", "exec", SRV, "bash", "-ec", script, check=check)


def version(text):
    return text.splitlines()[0].strip()


def doc_block(heading):
    text = open(DOC, encoding="utf-8").read()
    sec = text[text.index(heading):]
    return re.search(r"```bash\n(.*?)```", sec, re.S).group(1)


def state(tag):
    s = bash("cd /opt/ServerStatus && /opt/ServerStatus/stat_server --version; sha256sum config.toml | cut -c1-16; "
             "stat -c '%a %n' config.toml config.toml.bak-* nodes_state.json 2>/dev/null; "
             "grep -c UMask /etc/systemd/system/stat_server.service || true; systemctl is-active stat_server", check=False)
    log(f"--- {tag}\n{s.rstrip()}")
    return s


def nodes(h):
    s, d = h.req("GET", "/admin/api/nodes")
    return {x["id"]: x for x in d["nodes"] if x["kind"] == "group"}


def main():
    old_pkg, new_pkg = sys.argv[1], sys.argv[2]
    for p in (old_pkg, new_pkg):
        log(f"{os.path.relpath(p, ROOT)}  sha256 {hashlib.sha256(open(p, 'rb').read()).hexdigest()}")
    A.docker_rm(SRV, CLI)
    sh("docker", "run", "-d", "--name", SRV, "--hostname", "probe", "--network", "ssr-net", "-p", f"{PORT}:8080",
       "--privileged", "--cgroupns=host", "-v", "/sys/fs/cgroup:/sys/fs/cgroup:rw", "ssr-deb13")
    time.sleep(3)
    sh("docker", "cp", old_pkg, f"{SRV}:/root/old.tar.gz")
    sh("docker", "cp", new_pkg, f"{SRV}:/root/new.tar.gz")

    # ------------------------------------------------ old deployment with state (docs §2 of the old release)
    bash("umask 022; mkdir -p /opt/ServerStatus && cd /opt/ServerStatus && tar xzf /root/old.tar.gz && "
         "cp stat_server.service /etc/systemd/system/ && systemctl daemon-reload && systemctl enable --now stat_server")
    base = f"http://localhost:{PORT}"
    A.wait_until(lambda: A.Http(base).req("GET", "/json/stats.json", raw=True)[0] == 200, 30, 1)
    pw = bash("sed -n 's/^初始密码: //p' /opt/ServerStatus/admin_initial_password.txt").strip()
    sh("docker", "run", "-d", "--name", CLI, "--hostname", "old-node", "--network", "ssr-net", "-v", f"{os.path.dirname(os.path.abspath(old_pkg))}:/p:ro",
       "ssr-builder", "sh", "-c", "mkdir /c && cd /c && tar xzf /p/stat_client-aarch64-unknown-linux-musl.tar.gz && "
       "exec ./stat_client -a http://up-srv:8080/report -g g1 -p pp --disable-ping")
    h = A.Http(base)
    h.login(pw=pw)
    A.wait_until(lambda: len(nodes(h)) == 1, 30, 1)
    nid = next(iter(nodes(h)))
    s, _ = h.req("POST", "/admin/api/node", {"id": nid, "display_name": "旧版节点", "note": "upgrade-test-note"})
    # the registry is flushed to nodes_state.json periodically
    A.wait_until(lambda: subprocess.run(["docker", "exec", SRV, "test", "-s", "/opt/ServerStatus/nodes_state.json"]).returncode == 0, 120, 3)
    before = state("旧版运行中（已有节点、改名与备注）")
    cfg_before = bash("cat /opt/ServerStatus/config.toml")
    A.chk(res, "旧版节点" in cfg_before and "nodes_state.json" in before, "旧版已产生配置改动与 nodes_state.json")

    # ------------------------------------------------ upgrade: docs §4, verbatim
    up = doc_block("## 4. 升级").replace("/path/to/stat_server-x86_64-unknown-linux-musl.tar.gz", "/root/new.tar.gz")
    log("按文档 §4 执行：\n" + up)
    r = bash(up)
    log("输出（末尾）：\n" + "\n".join(r.rstrip().splitlines()[-12:]))
    bdir = r.strip().splitlines()[-1]
    A.chk(res, bdir.startswith("/root/ssr-backup-"), f"升级命令完整执行，备份目录 {bdir}")
    ls = bash(f"stat -c '%a %n' {bdir} {bdir}/*")
    log("备份目录：\n" + ls.rstrip())
    A.chk(res, ls.splitlines()[0].startswith("700 "), "备份目录为 0700")
    A.wait_until(lambda: A.Http(base).req("GET", "/json/stats.json", raw=True)[0] == 200, 30, 1)
    after = state("升级后")
    cfg_after = bash("cat /opt/ServerStatus/config.toml")
    A.chk(res, version(after) != version(before), f"程序已换成新版本：{version(after)}")
    A.chk(res, cfg_after == cfg_before, "config.toml 内容未被升级改动（含原有组口令与节点资料）")
    A.chk(res, all(l.startswith("600 ") for l in after.splitlines() if l.endswith(("config.toml", "nodes_state.json")) or ".bak-" in l),
          "升级后首次启动把配置、备份和 nodes_state.json 收紧为 0600")
    A.chk(res, "\n1\n" in after, "unit 已更新，含 UMask=0077")
    h = A.Http(base)
    h.login(pw=pw)
    A.wait_until(lambda: nodes(h).get(nid, {}).get("status") == "online", 30, 1)
    n = nodes(h).get(nid, {})
    A.chk(res, n.get("status") == "online" and n.get("display_name") == "旧版节点", f"旧凭证（g1 原口令）继续有效，节点在线且保留名称：{n.get('status')} / {n.get('display_name')}")
    s, inst = h.req("GET", "/admin/api/install")
    A.chk(res, "default" not in inst["groups"], f"已有部署不新增 default 组（注册组 {inst['groups']}）")

    # ------------------------------------------------ rollback: docs §5, verbatim
    rb = doc_block("## 5. 回滚").replace("/root/ssr-backup-<升级时记下的时间>", bdir)
    log("按文档 §5 执行：\n" + rb)
    bash(rb)
    A.wait_until(lambda: A.Http(base).req("GET", "/json/stats.json", raw=True)[0] == 200, 30, 1)
    back = state("回滚后")
    A.chk(res, version(back) == version(before), f"程序已回到旧版本：{version(back)}")
    A.chk(res, bash("cat /opt/ServerStatus/config.toml") == cfg_before, "config.toml 与升级前一致")
    h = A.Http(base)
    h.login(pw=pw)
    A.wait_until(lambda: nodes(h).get(nid, {}).get("status") == "online", 30, 1)
    n = nodes(h).get(nid, {})
    A.chk(res, n.get("status") == "online" and n.get("display_name") == "旧版节点" and n.get("note") == "upgrade-test-note",
          "回滚后节点在线，名称与备注保留")

    for x in res:
        log("  " + x)
    ok = all(x.startswith("✔") for x in res)
    log("升级/回滚 " + ("通过" if ok else "失败"))
    if not os.environ.get("KEEP"):
        A.docker_rm(SRV, CLI)
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
