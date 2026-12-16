#!/usr/bin/env python3
"""Install entry address (「对外地址」→ 安装入口地址) checks.

A server container listens on HTTP 8080 and is reachable on the docker network as
`probe.test` (standing in for a public domain resolving to the server's IP). Another
container acts as a target machine. Covers:
  * `http://domain` without a port: the generated command goes to port 80 and cannot be
    opened; the admin now shows a warning and the reachability check explains why
  * a bare `domain` is completed to http://domain:<listen port>; the command then works and
    the derived report address follows the install entry
  * the reachability check: own server confirmed, another ServerStatus instance, unknown domain
Run: python3 scripts/test/panel_addr.py   (needs the dev build in volume ssr-target-dev)
"""
import os
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import acceptance as A  # noqa: E402

ROOT = A.ROOT
EVID = os.path.join(ROOT, "docs", "evidence", "panel-addr")
B = "/t/aarch64-unknown-linux-musl/release"
SRV, OTHER, PORT = "pa-srv", "pa-other", 18800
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


def start(name, alias, host_port=None):
    sh(f"docker rm -f {name}", check=False)
    pub = f"-p 127.0.0.1:{host_port}:8080" if host_port else ""
    sh(f"docker run -d --name {name} --network ssr-net --network-alias {alias} {pub} "
       f"-v {ROOT}:/src:ro -v ssr-target-dev:/t:ro --entrypoint sh ssr-builder -c "
       f"'mkdir /d; cp /src/config.toml /d/; cd /d; exec {B}/stat_server -c /d/config.toml'")


def from_target(url):
    """HTTP status a separate machine on the network gets for `url` (000 = no connection)."""
    return sh(f"docker run --rm --network ssr-net ssr-builder curl -s -o /dev/null -w '%{{http_code}}' --max-time 5 '{url}'",
              check=False) or "000"


def main():
    os.makedirs(EVID, exist_ok=True)
    start(SRV, "probe.test", PORT)
    start(OTHER, "other.test")
    A.wait_until(lambda: A.Http(f"http://127.0.0.1:{PORT}").req("GET", "/json/stats.json", raw=True)[0] == 200, 30, 1)
    log("服务端：" + sh(f"docker exec {SRV} {B}/stat_server --version"))
    pw = sh(f"docker exec {SRV} sed -n 's/^初始密码: //p' /d/admin_initial_password.txt")
    h = A.Http(f"http://127.0.0.1:{PORT}")
    h.login(pw=pw)

    def save_panel(v):
        _, d = h.req("GET", "/admin/api/addr")
        return h.req("POST", "/admin/api/addr", {"version": d["version"], "mode": "auto", "domain": "", "port": None,
                                                 "panel_url": v, "sync_listen": False})

    def install():
        _, i = h.req("GET", "/admin/api/install?target=group:default")
        return i

    def probe():
        _, r = h.req("POST", "/admin/api/addr/probe", {})
        return r["results"]

    def masked(u):
        return u.split("pass=")[0] + "pass=******&" + u.split("&", 2)[-1] if "pass=" in u else u

    log("== 1. 安装入口填 http://probe.test（不带端口），服务端监听 8080")
    s, r = save_panel("http://probe.test")
    i = install()
    url = i["commands"]["install_url"]
    log(f"  保存 HTTP {s}；命令地址 {masked(url)}")
    code = from_target(url)
    log(f"  另一台机器访问：{code}")
    A.chk(res, code == "000", "复现：命令访问 80 端口，目标机器无法打开（原问题）")
    w = [x for x in i["commands"]["warnings"] if "安装入口地址" in x]
    log(f"  安装页警告：{w}")
    A.chk(res, any("80 端口" in x and "8080" in x and "http://probe.test:8080" in x for x in w),
          "安装页明确提示端口 80 与监听 8080 不一致，并给出正确写法")
    _, d = h.req("GET", "/admin/api/addr")
    A.chk(res, bool(d.get("panel_warnings")) and d.get("http_port") == 8080, "对外地址页返回同样的警告与监听端口")
    p = probe()
    log(f"  可达性检测：{p}")
    A.chk(res, not p[0]["ok"] and "无法连接 80 端口" in p[0]["detail"] and "8080" in p[0]["detail"],
          "可达性检测：域名已解析，但 80 端口连不上，并提示改用 8080")
    A.chk(res, i["addrs"]["report_url"] == "http://probe.test/report",
          "上报地址按安装入口推导（与 Client 实际得到的一致），显示同一问题")

    log("== 2. 只填域名 probe.test")
    s, r = save_panel("probe.test")
    log(f"  保存 HTTP {s}，存为 {r.get('panel_url')}")
    A.chk(res, s == 200 and r.get("panel_url") == "http://probe.test:8080", "只填域名时自动补成 http://probe.test:8080（监听端口）")
    i = install()
    url = i["commands"]["install_url"]
    code = from_target(url)
    log(f"  命令地址 {masked(url)}；另一台机器访问：{code}")
    A.chk(res, code == "200", "目标机器可以打开安装命令")
    body = sh(f"docker run --rm --network ssr-net ssr-builder curl -s --max-time 5 '{url}'")
    A.chk(res, "PANEL_URL='http://probe.test:8080'" in body and "REPORT_URL='http://probe.test:8080/report'" in body,
          "安装脚本中的上报地址与下载地址都使用 probe.test:8080")
    A.chk(res, not [x for x in i["commands"]["warnings"] if "安装入口地址" in x], "端口一致时没有端口警告")
    p = probe()
    log(f"  可达性检测：{p}")
    A.chk(res, p[0]["ok"] and "已确认是本服务端" in p[0]["detail"], "可达性检测确认地址指向本服务端")
    A.chk(res, from_target("http://probe.test:8080/i/ping") == "200", "目标机器可用 /i/ping 自查")

    log("== 3. 指向另一台服务端 / 不存在的域名")
    save_panel("http://other.test:8080")
    p = probe()
    log(f"  other.test：{p[0]['detail']}")
    A.chk(res, not p[0]["ok"] and "另一个 ServerStatus" in p[0]["detail"], "解析到另一台服务端时指出不是本机")
    save_panel("http://nx-domain.invalid:8080")
    p = probe()
    log(f"  nx-domain.invalid：{p[0]['detail']}")
    A.chk(res, not p[0]["ok"] and "无法解析" in p[0]["detail"], "域名未解析时提示检查 DNS")
    s, r = save_panel("https://probe.test")
    i = install()
    A.chk(res, s == 200 and not [x for x in i["commands"]["warnings"] if "80 端口" in x],
          "https 地址（反向代理）照常保存，不误报端口警告")
    p = probe()
    log(f"  https://probe.test：{p[0]['detail']}")
    A.chk(res, not p[0]["ok"] and "反向代理" in p[0]["detail"], "https 无代理时检测提示需要反向代理")
    save_panel("")
    i = install()
    A.chk(res, i["addrs"]["panel_url_source"] == "derived", "清空后恢复按访问后台的地址推导")

    for c in (SRV, OTHER):
        sh(f"docker rm -f {c}", check=False)
    for x in res:
        log("  " + x)
    ok = all(x.startswith("✔") for x in res)
    log("安装入口地址测试 " + ("通过" if ok else "失败"))
    with open(os.path.join(EVID, "run.log"), "w") as f:
        f.write(A.scrub("\n".join(out)) + "\n")
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
