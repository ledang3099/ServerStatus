#!/usr/bin/env python3
"""
A14: one group install command executed in parallel on 30 Debian 13 amd64 systemd instances.

Instances are systemd containers built from scripts/build/Dockerfile.deb13-systemd
(`docker build --platform linux/amd64 -t ssr-deb13:amd64 ...`). The server is deployed from
the release tarball into its own systemd container, reachable by the test domain
`probe.a14.test` (Docker network alias). Two instances share the hostname `dup-host`.

Usage:  python3 -I scripts/test/a14.py [--count 30]
Evidence: docs/evidence/A14/
"""
import argparse
import concurrent.futures as cf
import json
import os
import re
import secrets
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import acceptance as A  # noqa: E402

ROOT = A.ROOT
EVID = os.path.join(ROOT, "docs", "evidence", "A14")
NET = "ssr-net"
SRV = "a14-srv"
DOMAIN = "probe.a14.test"
PORT = 18110
IMAGE = "ssr-deb13:amd64"
SCRATCH = "/private/tmp/claude-501/s/913124637393/scratchpad"


def sh(*a, check=True):
    r = subprocess.run(a, capture_output=True, text=True)
    if check and r.returncode:
        raise RuntimeError(f"{a}: {r.stderr}")
    return r.stdout


def log(msg, fh=None):
    line = f"[{time.strftime('%H:%M:%S')}] {msg}"
    print(line, flush=True)
    if fh:
        fh.write(line + "\n")
        fh.flush()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--count", type=int, default=30)
    args = ap.parse_args()
    n = args.count
    os.makedirs(os.path.join(EVID, "nodes"), exist_ok=True)
    out = open(os.path.join(EVID, "run.log"), "w")
    names = [f"a14-n{i:02d}" for i in range(1, n + 1)]
    hostnames = {nm: f"node-{i:02d}" for i, nm in enumerate(names, 1)}
    hostnames[names[6]] = hostnames[names[7]] = "dup-host"   # two instances, same hostname

    # ---------------------------------------------------------------- server (release tarball)
    A.docker_rm(SRV, *names)
    pkg = os.path.join(ROOT, "dist", "stat_server-aarch64-unknown-linux-musl.tar.gz")
    sh("docker", "run", "-d", "--name", SRV, "--hostname", "probe", "--network", NET, "--network-alias", DOMAIN,
       "-p", f"{PORT}:8080", "--privileged", "--cgroupns=host", "-v", "/sys/fs/cgroup:/sys/fs/cgroup:rw", "ssr-deb13")
    time.sleep(3)
    sh("docker", "cp", pkg, f"{SRV}:/root/srv.tar.gz")
    sh("docker", "exec", SRV, "bash", "-c",
       "mkdir -p /opt/ServerStatus && cd /opt/ServerStatus && tar xzf /root/srv.tar.gz && "
       "cp stat_server.service /etc/systemd/system/ && systemctl daemon-reload && systemctl enable --now stat_server")
    A.wait_until(lambda: A.Http(f"http://localhost:{PORT}").req("GET", "/json/stats.json", raw=True)[0] == 200, 30, 1)
    log(f"服务端（发布包 {os.path.basename(pkg)}）已在 {SRV} 以 systemd 运行：" + sh("docker", "exec", SRV, "/opt/ServerStatus/stat_server", "--version").strip(), out)
    init_pw = sh("docker", "exec", SRV, "sed", "-n", "s/^初始密码: //p", "/opt/ServerStatus/admin_initial_password.txt").strip()
    h = A.Http(f"http://localhost:{PORT}")
    h.login(pw=init_pw)
    admin_pw = "A14-" + secrets.token_urlsafe(10)
    h.req("POST", "/admin/api/password", {"current": init_pw, "new": admin_pw, "confirm": admin_pw})
    h = A.Http(f"http://localhost:{PORT}")
    h.login(pw=admin_pw)

    # ---------------------------------------------------------------- one-time configuration
    s, nodes = h.req("GET", "/admin/api/nodes")
    dyn = [x for x in nodes["nodes"] if x["kind"] == "group"]
    log(f"初始节点清单：动态节点 {len(dyn)} 个（空）", out)
    gpass = secrets.token_hex(8)
    s, cfg = h.req("GET", "/admin/api/config")
    h.req("POST", "/admin/api/config", {"version": cfg["version"], "arrays": [{"path": ["hosts_group"], "items": [
        {"gid": "batch", "password": gpass, "location": "🇩🇪", "type": "kvm", "notify": False, "labels": ""}]}]})
    s, ad = h.req("GET", "/admin/api/addr")
    s, r = h.req("POST", "/admin/api/addr", {"version": ad["version"], "mode": "explicit", "scheme": "grpc",
                                             "domain": DOMAIN, "port": 9394, "panel_url": f"http://{DOMAIN}:8080"})
    log(f"一次性配置：注册组 batch（口令随机），上报地址 grpc://{DOMAIN}:9394，安装入口 http://{DOMAIN}:8080 -> HTTP {s}", out)
    s, inst = h.req("GET", "/admin/api/install?target=group:batch")
    cmd = inst["commands"]["wget"]
    masked = cmd.replace(gpass, "******")
    log(f"后台生成的命令（脱敏）：{masked}", out)
    with open(os.path.join(EVID, "command.txt"), "w") as f:
        f.write(masked + "\n")

    # ---------------------------------------------------------------- 30 instances
    def boot(nm):
        sh("docker", "run", "-d", "--platform", "linux/amd64", "--name", nm, "--hostname", hostnames[nm], "--network", NET,
           "--privileged", "--cgroupns=host", "-v", "/sys/fs/cgroup:/sys/fs/cgroup:rw", IMAGE)
    with cf.ThreadPoolExecutor(10) as ex:
        list(ex.map(boot, names))
    A.wait_until(lambda: all(sh("docker", "exec", nm, "systemctl", "is-system-running", check=False).strip() in ("running", "degraded") for nm in names), 180, 3)
    arch = sh("docker", "exec", names[0], "uname", "-m").strip()
    deb = sh("docker", "exec", names[0], "cat", "/etc/debian_version").strip()
    log(f"{n} 个 Debian {deb} {arch} systemd 实例就绪（其中 {names[6]}、{names[7]} 主机名均为 dup-host）", out)

    def install(nm):
        t = time.time()
        r = subprocess.run(["docker", "exec", nm, "bash", "-c", cmd + '; echo "[exit code: ${PIPESTATUS[1]}]"'], capture_output=True, text=True)
        text = re.sub(r"\x1b\[[0-9;]*m", "", (r.stdout + r.stderr)).replace(gpass, "******")
        with open(os.path.join(EVID, "nodes", f"{nm}.log"), "w") as f:
            f.write(f"# {nm} hostname={hostnames[nm]}\n$ {masked}\n{text}# 用时 {time.time() - t:.0f} 秒\n")
        m = re.search(r"节点标识: (\w+)", text)
        return nm, ("[exit code: 0]" in text and "服务端已接收本机上报" in text), (m.group(1) if m else None)

    t0 = time.time()
    log(f"并行执行同一条命令（{n} 路并发）…", out)
    with cf.ThreadPoolExecutor(n) as ex:
        results = list(ex.map(install, names))
    ok = [r for r in results if r[1]]
    log(f"执行完成，用时 {time.time() - t0:.0f} 秒；{len(ok)}/{n} 台确认首次上报", out)
    ids = {nm: nid for nm, _, nid in results}
    for nm, good, nid in results:
        log(f"  {nm:8} {hostnames[nm]:9} {nid} {'✔' if good else '✘'}", out)

    def node_table():
        s, d = h.req("GET", "/admin/api/nodes")
        return {x["id"]: x for x in d["nodes"] if x["kind"] == "group"}

    def snapshot(tag):
        tab = node_table()
        pub = A.public_json(f"http://localhost:{PORT}")["servers"]
        with open(os.path.join(EVID, f"nodes-{tag}.json"), "w") as f:
            f.write(A.scrub(json.dumps({"time": time.strftime("%F %T %z"), "admin_nodes": list(tab.values()),
                                        "public": [{k: p[k] for k in ("name", "alias", "gid", "online4", "latest_ts")} for p in pub]},
                                       ensure_ascii=False, indent=1)))
        return tab, pub

    tab, pub = snapshot("1-first")
    online = [x for x in tab.values() if x["status"] == "online"]
    res = []
    A.chk(res, len(tab) == n and len(online) == n, f"首次上报后后台同时列出 {len(online)} 个在线动态节点（共 {len(tab)} 个，期望 {n}）")
    A.chk(res, len(set(ids.values())) == n and set(ids.values()) == set(tab), "节点标识与各实例 .server_status_sys_id 一一对应，无重复")
    A.chk(res, ids[names[6]] != ids[names[7]] and {tab[ids[names[6]]]["host_name"], tab[ids[names[7]]]["host_name"]} == {"dup-host"}, f"两台 dup-host 获得不同标识 {ids[names[6]][:8]}… / {ids[names[7]][:8]}…")

    # ---------------------------------------------------------------- rerun / reboot / stop
    rerun, reboot, stop = names[2], names[4], names[8]
    nm, good, nid = install(rerun)
    A.chk(res, good and nid == ids[rerun], f"{rerun} 重跑同一命令：身份保持 {nid}")
    sh("docker", "restart", reboot)
    A.wait_until(lambda: sh("docker", "exec", reboot, "systemctl", "is-active", "stat_client", check=False).strip() == "active", 120, 2)
    A.chk(res, sh("docker", "exec", reboot, "cat", "/opt/ServerStatus/.server_status_sys_id").strip() == ids[reboot], f"{reboot} 重启实例后 stat_client 自动启动，身份不变")
    sh("docker", "exec", stop, "systemctl", "stop", "stat_client")
    log(f"{stop} 已停止 stat_client，等待超过离线阈值（30 秒）…", out)
    time.sleep(45)
    tab, pub = snapshot("2-after")
    off = [x["id"] for x in tab.values() if x["status"] != "online"]
    A.chk(res, len(tab) == n, f"重跑、重启后节点总数仍为 {len(tab)}")
    A.chk(res, off == [ids[stop]], f"停服超过阈值后仅 {stop} 离线（离线列表 {off}）")
    now = max(p["latest_ts"] for p in pub)
    fresh = [p for p in pub if p["name"] != ids[stop] and now - p["latest_ts"] <= 5]
    A.chk(res, len(fresh) == n - 1, f"其余 {len(fresh)} 台持续更新（latest_ts 距最新 ≤5 秒）")
    for x in res:
        log("  " + x, out)
    passed = all(x.startswith("✔") for x in res)
    log("A14 " + ("通过" if passed else "失败"), out)
    with open(os.path.join(EVID, "result.json"), "w") as f:
        json.dump({"id": "A14", "status": "通过" if passed else "失败", "details": res, "instances": {nm: {"hostname": hostnames[nm], "id": ids[nm]} for nm in names}}, f, ensure_ascii=False, indent=1)
    with open(os.path.join(EVID, "server-journal.txt"), "w") as f:
        f.write(A.scrub(re.sub(r"\x1b\[[0-9;]*m", "", sh("docker", "exec", SRV, "journalctl", "-u", "stat_server", "--no-pager", check=False))))
    if not os.environ.get("KEEP"):
        A.docker_rm(SRV, *names)
    sys.exit(0 if passed else 1)


if __name__ == "__main__":
    main()
