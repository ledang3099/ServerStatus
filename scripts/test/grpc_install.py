#!/usr/bin/env python3
"""批量安装 Client：gRPC 上报模式的安装命令。

A server container (HTTP 8080 + gRPC 9394) is reachable on the docker network as `grpc.test`
and serves the dev-build client package. A Debian 13 systemd container plays the target
machine and runs the commands from the install page. Covers:
  * install page `mode=grpc`: report address grpc://<domain>:<grpc listen port>, the command
    carries `mode=grpc`, the reachability check speaks gRPC to the port
  * running that command installs a client reporting over gRPC; the node comes online
  * running the HTTP command on the same machine switches it to HTTP, same node identity
  * commands without `mode` (issued before this change) keep their old behaviour
  * a gRPC address pointing at the HTTP port is caught by the check; grpcs/TLS is refused
    with an explanation instead of a client that cannot connect
Run: python3 scripts/test/grpc_install.py   (needs the dev build in volume ssr-target-dev)
"""
import os
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import acceptance as A  # noqa: E402

ROOT = A.ROOT
EVID = os.path.join(ROOT, "docs", "evidence", "grpc-install")
B = "/t/aarch64-unknown-linux-musl/release"
SRV, TGT, PORT = "gi-srv", "gi-tgt", 18810
WS = "/opt/ServerStatus"
res = []
out = []


def log(s):
    print(s, flush=True)
    out.append(s)


def sh(cmd, check=True):
    r = subprocess.run(cmd, shell=True, capture_output=True, text=True)
    if check and r.returncode:
        raise RuntimeError(f"{cmd}: {r.stdout}{r.stderr}")
    return r.stdout.strip()


def masked(u):
    import re
    u = re.sub(r"pass=[^&\"]*", "pass=******", u)
    return re.sub(r"-p '[^']*'", "-p '******'", u)


def make_dist(d):
    """Client package for /dl, built from the dev build (aarch64 target container)."""
    sh(f"docker run --rm -v ssr-target-dev:/t:ro -v {d}:/out ssr-builder sh -c "
       f"'cd {B} && tar -czf /out/stat_client-aarch64-unknown-linux-musl.tar.gz stat_client && "
       f"cd /out && sha256sum stat_client-aarch64-unknown-linux-musl.tar.gz > stat_client-aarch64-unknown-linux-musl.tar.gz.sha256'")


def main():
    os.makedirs(EVID, exist_ok=True)
    dist = tempfile.mkdtemp(prefix="gi-dist-", dir=os.environ.get("TMPDIR"))
    make_dist(dist)
    sh(f"docker rm -f {SRV} {TGT}", check=False)
    sh(f"docker run -d --name {SRV} --network ssr-net --network-alias grpc.test -p 127.0.0.1:{PORT}:8080 "
       f"-v {ROOT}:/src:ro -v ssr-target-dev:/t:ro -v {dist}:/dist:ro --entrypoint sh ssr-builder -c "
       f"'mkdir /d; cp /src/config.toml /d/; cd /d; exec {B}/stat_server -c /d/config.toml --dist-dir /dist'")
    sh(f"docker run -d --name {TGT} --hostname gi-node --network ssr-net --privileged --cgroupns=host "
       f"-v /sys/fs/cgroup:/sys/fs/cgroup:rw ssr-deb13")
    A.wait_until(lambda: A.Http(f"http://127.0.0.1:{PORT}").req("GET", "/json/stats.json", raw=True)[0] == 200, 30, 1)
    log("服务端：" + sh(f"docker exec {SRV} {B}/stat_server --version"))
    pw = sh(f"docker exec {SRV} sed -n 's/^初始密码: //p' /d/admin_initial_password.txt")
    h = A.Http(f"http://127.0.0.1:{PORT}")
    h.login(pw=pw)

    def save(**kw):
        _, d = h.req("GET", "/admin/api/addr")
        body = {"version": d["version"], "mode": "auto", "domain": "", "port": None, "panel_url": "http://grpc.test:8080",
                "sync_listen": False}
        body.update(kw)
        return h.req("POST", "/admin/api/addr", body)

    def install(mode=None):
        _, i = h.req("GET", "/admin/api/install?target=group:default" + (f"&mode={mode}" if mode else ""))
        return i

    def probe(mode):
        _, r = h.req("POST", f"/admin/api/addr/probe?mode={mode}", {})
        return r["results"]

    def run_cmd(cmd):
        r = subprocess.run(["docker", "exec", TGT, "bash", "-c", cmd], capture_output=True, text=True, timeout=240)
        return r.returncode, r.stdout + r.stderr

    def exec_start():
        return sh(f"docker exec {TGT} systemctl cat stat_client | grep ^ExecStart")

    def node(nid):
        _, d = h.req("GET", "/admin/api/nodes")
        return [n for n in d["nodes"] if n["id"] == nid]

    log("== 1. 安装入口 http://grpc.test:8080，上报方式选 gRPC")
    s, _ = save()
    i = install("grpc")
    c = i["commands"]
    log(f"  上报地址 {c['report_url']}（{c['report_url_source']}）；gRPC 端口 {i['grpc_port']}")
    log(f"  命令 {masked(c['wget'])}")
    A.chk(res, s == 200 and i["mode"] == "grpc" and c["report_url"] == "grpc://grpc.test:9394",
          "gRPC 上报地址按安装入口域名 + gRPC 监听端口推导为 grpc://grpc.test:9394")
    A.chk(res, "&mode=grpc" in c["install_url"] and c["install_url"].startswith("http://grpc.test:8080/i?"),
          "命令仍从 HTTP 安装入口下载，并带 mode=grpc")
    A.chk(res, not c["warnings"], f"无警告：{c['warnings']}")
    p = probe("grpc")
    log(f"  可达性：{[(x['name'], x['ok'], x['detail']) for x in p]}")
    A.chk(res, len(p) == 2 and all(x["ok"] for x in p) and "gRPC 服务应答正常" in p[1]["detail"],
          "可达性检测：安装入口确认是本机，gRPC 端口完成 gRPC 握手")
    hi = install()
    A.chk(res, hi["mode"] == "http" and hi["commands"]["report_url"] == "http://grpc.test:8080/report"
          and "mode=" not in hi["commands"]["install_url"],
          "HTTP 方式（默认）命令不变：不带 mode，上报 http://grpc.test:8080/report")

    log("== 2. 目标机执行 gRPC 命令")
    rc, o = run_cmd(c["wget"])
    log("  " + "\n  ".join(masked(x) for x in o.strip().splitlines()[-6:]))
    es = exec_start()
    log("  " + masked(es))
    nid = sh(f"docker exec {TGT} cat {WS}/.server_status_sys_id")
    A.chk(res, rc == 0 and "-a 'grpc://grpc.test:9394'" in es, "安装成功，systemd 启动参数为 -a 'grpc://grpc.test:9394'")
    A.chk(res, A.wait_until(lambda: (node(nid) or [{}])[0].get("status") == "online", 30, 1),
          f"节点 {nid[:8]}… 经 gRPC 上报在线")
    # /proc/net/tcp: rem_address ends in :24B2 (9394), state 01 = ESTABLISHED
    conn = sh(f"docker exec {TGT} sh -c 'cat /proc/net/tcp /proc/net/tcp6 | grep -ci \":24B2 01 \"'", check=False)
    A.chk(res, conn not in ("", "0"), f"目标机存在到服务端 9394 的已建立连接（{conn} 条）")

    log("== 3. 同一台机器改用 HTTP 命令")
    rc, o = run_cmd(hi["commands"]["wget"])
    es = exec_start()
    log("  " + masked(es))
    nid2 = sh(f"docker exec {TGT} cat {WS}/.server_status_sys_id")
    A.chk(res, rc == 0 and "-a 'http://grpc.test:8080/report'" in es, "改为 HTTP 上报：-a 'http://grpc.test:8080/report'")
    A.chk(res, nid2 == nid and len(node(nid)) == 1, "节点身份不变，节点列表无重复")
    time.sleep(3)
    A.chk(res, (node(nid) or [{}])[0].get("status") == "online", "HTTP 上报在线")

    log("== 4. 上报地址显式配置为 gRPC 时")
    s, r = save(mode="explicit", scheme="grpc", domain="grpc.test", port=9394)
    i = install()
    A.chk(res, s == 200 and i["mode"] == "grpc" and i["commands"]["report_url"] == "grpc://grpc.test:9394"
          and "mode=" not in i["commands"]["install_url"],
          "安装页默认选中 gRPC（与已配置地址一致），命令与旧版相同，不加 mode 参数")
    i = install("grpc")
    A.chk(res, i["commands"]["report_url_source"] == "config" and "mode=" not in i["commands"]["install_url"],
          "选 gRPC 时使用已配置地址")
    hi = install("http")
    A.chk(res, hi["commands"]["report_url"] == "http://grpc.test:8080/report" and "&mode=http" in hi["commands"]["install_url"],
          "选 HTTP 时推导 HTTP 地址，并带 mode=http")
    body = sh(f"docker run --rm --network ssr-net ssr-builder curl -s --max-time 5 '{hi['commands']['install_url'].replace('$(hostname)', 'x')}'")
    A.chk(res, "REPORT_URL='http://grpc.test:8080/report'" in body, "mode=http 的脚本写入 HTTP 上报地址")

    log("== 5. gRPC 地址填错端口 / grpcs")
    save(mode="explicit", scheme="grpc", domain="grpc.test", port=8080)
    p = probe("grpc")
    log(f"  grpc://grpc.test:8080：{p[-1]['detail']}")
    A.chk(res, not p[-1]["ok"] and "不是 gRPC 服务" in p[-1]["detail"], "gRPC 地址指向 HTTP 端口时，检测指出该端口不是 gRPC 服务")
    save(mode="explicit", scheme="grpcs", domain="grpc.test", port=9394)
    i = install("grpc")
    log(f"  grpcs：{i['commands'].get('blocked')}")
    A.chk(res, bool(i["commands"].get("blocked")) and "curl" not in i["commands"], "grpcs 不生成命令，说明一键安装不支持 gRPC TLS")
    _, gi = h.req("GET", "/admin/api/install?target=group:default&mode=http")
    real = gi["commands"]["install_url"].split("&alias")[0] + "&alias=a&mode=grpc"
    rc, o = run_cmd(f"wget -qO- '{real}' | bash")
    log(f"  直接执行 mode=grpc 脚本：rc={rc} {o.strip()[:120]}")
    A.chk(res, rc == 1 and "一键安装不支持" in o, "直接执行 mode=grpc 命令时给出原因并以失败退出，不改动已安装的 Client")
    A.chk(res, "-a 'http://grpc.test:8080/report'" in exec_start(), "目标机原有 HTTP 配置保持不变")
    save(mode="auto")

    for x in (SRV, TGT):
        sh(f"docker rm -f {x}", check=False)
    for x in res:
        log("  " + x)
    ok = all(x.startswith("✔") for x in res)
    log("gRPC 安装命令测试 " + ("通过" if ok else "失败"))
    with open(os.path.join(EVID, "run.log"), "w") as f:
        f.write(A.scrub("\n".join(masked(x) for x in out)) + "\n")
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
