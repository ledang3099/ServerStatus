#!/usr/bin/env python3
"""
A14: the admin's default-group install command, executed unchanged and in parallel on 30
Debian 13 amd64 systemd instances; no --disable-ping, no per-machine parameters.

Instances are systemd containers built from scripts/build/Dockerfile.deb13-systemd
(`docker build --platform linux/amd64 -t ssr-deb13:amd64 ...`). The server is deployed from
the release tarball into its own systemd container, reachable by the test domain
`probe.a14.test` (Docker network alias). Two instances share the hostname `dup-host`.

--dns normal   instances use the normal resolver (speed-test domains resolve)
--dns timeout  instances forward every external lookup to 192.0.2.1 (TEST-NET, no answer):
               the speed-test domains and the package mirror time out; only the Docker-internal
               test domain resolves
--dns refused  external lookups go to 127.0.0.1 inside the instance, where nothing listens:
               lookups fail at once (the error path of the original crash)

Usage:  python3 -I scripts/test/a14.py [--count 30] [--dns normal|timeout|refused] [--scheme grpc|http]
Evidence: docs/evidence/A14/<dns>/   (a report is written even when a step fails)
"""
import argparse
import concurrent.futures as cf
import json
import os
import re
import subprocess
import sys
import time
import traceback

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import acceptance as A  # noqa: E402

ROOT = A.ROOT
NET = "ssr-net"
SRV = "a14-srv"
DOMAIN = "probe.a14.test"
PORT = 18110
IMAGE = "ssr-deb13:amd64"
PROBES = ["cu.tz.cloudcpp.com", "ct.tz.cloudcpp.com", "cm.tz.cloudcpp.com"]
DNS_ARGS = {"normal": [], "timeout": ["--dns", "192.0.2.1"], "refused": ["--dns", "127.0.0.1"]}


def sh(*a, check=True, timeout=None):
    r = subprocess.run(a, capture_output=True, text=True, timeout=timeout)
    if check and r.returncode:
        raise RuntimeError(f"{a}: {r.stderr}")
    return r.stdout


def strip_ansi(t):
    return re.sub(r"\x1b\[[0-9;]*m", "", t)


class Run:
    def __init__(self, evid):
        self.evid = evid
        self.res = []
        self.out = open(os.path.join(evid, "run.log"), "w")

    def log(self, msg):
        line = f"[{time.strftime('%H:%M:%S')}] {msg}"
        print(line, flush=True)
        self.out.write(line + "\n")
        self.out.flush()

    def chk(self, cond, text):
        A.chk(self.res, bool(cond), text)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--count", type=int, default=30)
    ap.add_argument("--dns", choices=list(DNS_ARGS), default="normal")
    ap.add_argument("--scheme", choices=["grpc", "http"], default="grpc")
    args = ap.parse_args()
    n = args.count
    evid = os.path.join(ROOT, "docs", "evidence", "A14", args.dns)
    os.makedirs(os.path.join(evid, "nodes"), exist_ok=True)
    R = Run(evid)
    names = [f"a14-n{i:02d}" for i in range(1, n + 1)]
    hostnames = {nm: f"node-{i:02d}" for i, nm in enumerate(names, 1)}
    if n >= 8:
        hostnames[names[6]] = hostnames[names[7]] = "dup-host"   # two instances, same hostname
    ids = {}
    info = {"dns": args.dns, "scheme": args.scheme, "count": n}
    key = None
    try:
        key = scenario(R, args, names, hostnames, ids, info)
    except Exception as e:  # noqa: BLE001 - any failure still produces a report
        R.chk(False, f"测试中断：{type(e).__name__}: {e}")
        R.log(traceback.format_exc())
    finally:
        for x in R.res:
            R.log("  " + x)
        passed = bool(R.res) and all(x.startswith("✔") for x in R.res)
        R.log(f"A14（DNS {args.dns}）" + ("通过" if passed else "失败"))
        mask = (lambda t: t.replace(key, "******")) if key else (lambda t: t)
        with open(os.path.join(evid, "result.json"), "w") as f:
            f.write(mask(json.dumps({"id": "A14", "status": "通过" if passed else "失败", **info, "details": R.res,
                                     "instances": {nm: {"hostname": hostnames[nm], "id": ids.get(nm)} for nm in names}},
                                    ensure_ascii=False, indent=1)))
        journal = sh("docker", "exec", SRV, "journalctl", "-u", "stat_server", "--no-pager", check=False)
        with open(os.path.join(evid, "server-journal.txt"), "w") as f:
            f.write(mask(A.scrub(strip_ansi(journal))))
        if not os.environ.get("KEEP"):
            A.docker_rm(SRV, *names)
    sys.exit(0 if passed else 1)


def scenario(R, args, names, hostnames, ids, info):
    n = len(names)
    evid = R.evid

    # ---------------------------------------------------------------- server (release tarball, docs §2)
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
    ver = sh("docker", "exec", SRV, "/opt/ServerStatus/stat_server", "--version").strip()
    info["server"] = ver
    R.log(f"服务端（发布包 {os.path.basename(pkg)}）已在 {SRV} 以 systemd 运行：{ver}")
    perms = sh("docker", "exec", SRV, "bash", "-c", "cd /opt/ServerStatus && stat -c '%a %U %n' config.toml config.toml.bak-* admin_initial_password.txt 2>/dev/null")
    R.log("首次启动后的文件权限：\n" + perms.rstrip())
    R.chk(all(l.split()[0] == "600" for l in perms.split("\n") if l.strip()), "配置、备份和初始密码文件均为 0600")

    init_pw = sh("docker", "exec", SRV, "sed", "-n", "s/^初始密码: //p", "/opt/ServerStatus/admin_initial_password.txt").strip()
    h = A.Http(f"http://localhost:{PORT}")
    h.login(pw=init_pw)
    import secrets
    admin_pw = "A14-" + secrets.token_urlsafe(10)
    h.req("POST", "/admin/api/password", {"current": init_pw, "new": admin_pw, "confirm": admin_pw})
    h = A.Http(f"http://localhost:{PORT}")
    h.login(pw=admin_pw)

    # ---------------------------------------------------------------- only the address is configured
    s, nodes = h.req("GET", "/admin/api/nodes")
    statics = [x for x in nodes["nodes"] if x["kind"] != "group"]
    s, inst0 = h.req("GET", "/admin/api/install")
    R.log(f"初始清单：静态节点 {len(statics)} 个，注册组 {inst0['groups']}，默认安装对象 {inst0['target']}")
    R.chk(not statics and inst0["groups"] == ["default"] and inst0["target"] == "group:default",
          "新部署无示例节点，只有首次启动生成的注册组 default，且为安装页默认对象")
    port = 9394 if args.scheme == "grpc" else 8080
    s, ad = h.req("GET", "/admin/api/addr")
    s, r = h.req("POST", "/admin/api/addr", {"version": ad["version"], "mode": "explicit", "scheme": args.scheme,
                                             "domain": DOMAIN, "port": port, "panel_url": f"http://{DOMAIN}:8080"})
    R.log(f"对外地址：{args.scheme}://{DOMAIN}:{port}，安装入口 http://{DOMAIN}:8080 -> HTTP {s}")
    s, inst = h.req("GET", "/admin/api/install")
    cmd = inst["commands"]["wget"]
    key = re.search(r"pass=([0-9a-f]+)", cmd).group(1)
    masked = cmd.replace(key, "******")
    R.chk(len(key) == 32 and "--disable-ping" not in cmd, f"默认组命令使用 32 位随机密钥，不含 --disable-ping：{masked}")
    with open(os.path.join(evid, "command.txt"), "w") as f:
        f.write(masked + "\n")

    # ---------------------------------------------------------------- instances
    dns = DNS_ARGS[args.dns]

    def boot(nm):
        sh("docker", "run", "-d", "--platform", "linux/amd64", "--name", nm, "--hostname", hostnames[nm], "--network", NET,
           *dns, "--privileged", "--cgroupns=host", "-v", "/sys/fs/cgroup:/sys/fs/cgroup:rw", IMAGE)
    with cf.ThreadPoolExecutor(10) as ex:
        list(ex.map(boot, names))
    A.wait_until(lambda: all(sh("docker", "exec", nm, "systemctl", "is-system-running", check=False).strip() in ("running", "degraded") for nm in names), 180, 3)
    arch = sh("docker", "exec", names[0], "uname", "-m").strip()
    deb = sh("docker", "exec", names[0], "cat", "/etc/debian_version").strip()
    R.log(f"{n} 个 Debian {deb} {arch} systemd 实例就绪（DNS 模式 {args.dns}；{names[6]}、{names[7]} 主机名均为 dup-host）")

    # resolver state seen by an instance, before installing
    t = time.time()
    lookups = []
    for host in PROBES + ["deb.debian.org", DOMAIN]:
        t1 = time.time()
        r = subprocess.run(["docker", "exec", names[0], "getent", "ahostsv4", host], capture_output=True, text=True)
        lookups.append((host, r.returncode == 0, time.time() - t1))
    for host, good, dt in lookups:
        R.log(f"  {names[0]} 解析 {host:22} {'成功' if good else '失败'}（{dt:.1f} 秒）")
    probe_ok = [g for h_, g, _ in lookups if h_ in PROBES]
    if args.dns == "normal":
        R.chk(all(probe_ok), "正常模式：三个测速域名均可解析")
    else:
        R.chk(not any(probe_ok), f"故障模式：三个测速域名均解析失败（{args.dns}）")
    R.chk(lookups[-1][1], f"上报域名 {DOMAIN} 可解析")

    def install(nm):
        t = time.time()
        r = subprocess.run(["docker", "exec", nm, "bash", "-c", cmd + '; echo "[exit code: ${PIPESTATUS[1]}]"'], capture_output=True, text=True)
        text = strip_ansi(r.stdout + r.stderr).replace(key, "******")
        with open(os.path.join(evid, "nodes", f"{nm}.log"), "w") as f:
            f.write(f"# {nm} hostname={hostnames[nm]} dns={args.dns}\n$ {masked}\n{text}# 用时 {time.time() - t:.0f} 秒\n")
        m = re.search(r"节点标识: (\w+)", text)
        code = re.search(r"\[exit code: (\d+)\]", text)
        return nm, (code.group(1) if code else "?") == "0" and "服务端已接收本机上报" in text, (m.group(1) if m else None), (code.group(1) if code else "?"), time.time() - t

    t0 = time.time()
    R.log(f"并行执行同一条命令（{n} 路并发）…")
    with cf.ThreadPoolExecutor(n) as ex:
        results = list(ex.map(install, names))
    ok = [r for r in results if r[1]]
    R.log(f"执行完成，用时 {time.time() - t0:.0f} 秒；{len(ok)}/{n} 台退出码 0 并确认首次上报")
    for nm, good, nid, code, dt in results:
        ids[nm] = nid
        R.log(f"  {nm:8} {hostnames[nm]:9} exit={code} {dt:4.0f}s {nid} {'✔' if good else '✘'}")
    R.chk(len(ok) == n, f"{len(ok)}/{n} 台安装命令退出码 0 并确认首次上报")

    def node_table():
        s, d = h.req("GET", "/admin/api/nodes")
        return {x["id"]: x for x in d["nodes"] if x["kind"] == "group"}

    def snapshot(tag):
        tab = node_table()
        pub = A.public_json(f"http://localhost:{PORT}")["servers"]
        keep = ("name", "alias", "gid", "online4", "online6", "latest_ts", "ping_10010", "ping_189", "ping_10086", "cpu")
        with open(os.path.join(evid, f"nodes-{tag}.json"), "w") as f:
            f.write(A.scrub(json.dumps({"time": time.strftime("%F %T %z"), "admin_nodes": list(tab.values()),
                                        "public": [{k: p.get(k) for k in keep} for p in pub]},
                                       ensure_ascii=False, indent=1)))
        return tab, pub

    tab, pub = snapshot("1-first")
    online = [x for x in tab.values() if x.get("status") == "online"]
    got = [v for v in ids.values() if v]
    R.chk(len(tab) == n and len(online) == n, f"后台列出 {len(online)} 个在线动态节点（共 {len(tab)} 个，期望 {n}）")
    R.chk(len(got) == n and len(set(got)) == n and set(got) == set(tab), f"节点标识与各实例 .server_status_sys_id 一一对应，无重复（取得 {len(set(got))} 个）")
    a, b = ids.get(names[6]), ids.get(names[7])
    R.chk(a and b and a != b and {tab.get(a, {}).get("host_name"), tab.get(b, {}).get("host_name")} == {"dup-host"},
          f"两台 dup-host 获得不同标识 {str(a)[:8]}… / {str(b)[:8]}…")
    restarts = {nm: sh("docker", "exec", nm, "systemctl", "show", "stat_client", "-p", "NRestarts", "--value", check=False).strip() for nm in names}
    R.chk(all(v == "0" for v in restarts.values()), f"30 台 stat_client 均未发生重启（NRestarts：{sorted(set(restarts.values()))}）")
    unit = sh("docker", "exec", names[0], "bash", "-c", "grep ^ExecStart= /etc/systemd/system/stat_client.service", check=False).replace(key, "******").strip()
    R.log("Client 启动参数：" + unit)
    R.chk("--disable-ping" not in unit and "--cu" not in unit and "--ct" not in unit and "--cm" not in unit,
          "Client 使用默认测速线路，未加 --disable-ping 或逐机参数")
    pings = sorted({(p.get("ping_10010"), p.get("ping_189"), p.get("ping_10086")) for p in pub})
    R.log(f"公开数据中的测速丢包率组合：{pings[:6]}")

    # ---------------------------------------------------------------- rerun / reboot / stop
    rerun, reboot, stop = names[2], names[4], names[8]
    _, good, nid, code, _ = install(rerun)
    R.chk(good and nid == ids.get(rerun), f"{rerun} 重跑同一命令：exit={code}，身份保持 {nid}")
    sh("docker", "restart", reboot)
    A.wait_until(lambda: sh("docker", "exec", reboot, "systemctl", "is-active", "stat_client", check=False).strip() == "active", 120, 2)
    sid = sh("docker", "exec", reboot, "cat", "/opt/ServerStatus/.server_status_sys_id", check=False).strip()
    R.chk(sid and sid == ids.get(reboot), f"{reboot} 重启实例后 stat_client 自动启动，身份不变")
    sh("docker", "exec", stop, "systemctl", "stop", "stat_client")
    R.log(f"{stop} 已停止 stat_client，等待超过离线阈值（30 秒）…")
    time.sleep(45)
    tab, pub = snapshot("2-after")
    off = [x["id"] for x in tab.values() if x.get("status") != "online"]
    R.chk(len(tab) == n, f"重跑、重启后节点总数仍为 {len(tab)}，未重复建档")
    R.chk(off == [ids.get(stop)], f"停服超过阈值后仅 {stop} 离线（离线列表 {off}）")
    now = max((p.get("latest_ts", 0) for p in pub), default=0)
    fresh = [p for p in pub if p.get("name") != ids.get(stop) and now - p.get("latest_ts", 0) <= 5]
    R.chk(len(fresh) == n - 1, f"其余 {len(fresh)} 台持续更新（latest_ts 距最新 ≤5 秒）")
    live = [p for p in pub if p.get("name") != ids.get(stop)]
    pings = sorted({(p.get("ping_10010"), p.get("ping_189"), p.get("ping_10086")) for p in live})
    R.log(f"稳定后（首报约 1 分钟后）测速丢包率组合：{pings}")
    if args.dns != "normal":
        # before the first lookup has finished a line reports 0 (original behaviour); a resolver
        # that answers SERVFAIL can take one musl timeout (5-10 s) to give up
        R.chk(all(p.get("ping_10010") == 100 and p.get("ping_189") == 100 and p.get("ping_10086") == 100 and p.get("memory_total", 0) > 0 for p in live),
              "测速线路不可用的节点显示 100% 丢包，内存等其他指标正常上报")
    else:
        R.chk(all(max(p.get("ping_10010", 100), p.get("ping_189", 100), p.get("ping_10086", 100)) < 100 for p in live),
              "测速 DNS 正常时三条线路都有测量值（丢包率 < 100%）")
    return key


if __name__ == "__main__":
    main()
