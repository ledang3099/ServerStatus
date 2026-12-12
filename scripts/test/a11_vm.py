#!/usr/bin/env python3
"""
A11 (rerun): the whole "nezha-style" flow on a real Debian 13 amd64 VM, with the speed-test
DNS broken inside the VM.

1. Deploy the release package into a Debian 13 systemd container (docs §2).
2. In the admin API do only what the admin UI does: set the public address to
   http://10.0.2.2:18100/report and tick "also change the listen port" (8080 -> 18100), then
   restart the server as the page asks.
3. Copy the default-group command from the install page (no group configured by hand).
4. In the VM (reached over SSH on 127.0.0.1:2222; the host is 10.0.2.2 from inside), point the
   resolver at 192.0.2.1 so every DNS lookup fails, uninstall any previous client, paste the
   command, then reboot and check the node comes back with the same id.

Usage:  python3 -I scripts/test/a11_vm.py   (VM already running, see .work/vm)
Evidence: docs/evidence/A11-r2/
"""
import json
import os
import re
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import acceptance as A  # noqa: E402

ROOT = A.ROOT
SRV = "a11-srv"
EVID = os.path.join(ROOT, "docs", "evidence", "A11-r2")
VMSSH = os.path.join(ROOT, ".work", "vm", "vmssh")
os.makedirs(EVID, exist_ok=True)
out = open(os.path.join(EVID, "run.log"), "w")
res = []
KEY = [None]


def mask(t):
    return t.replace(KEY[0], "******") if KEY[0] else t


def log(msg):
    line = f"[{time.strftime('%H:%M:%S')}] {mask(msg)}"
    print(line, flush=True)
    out.write(line + "\n")
    out.flush()


def sh(*a, check=True, timeout=600):
    r = subprocess.run(a, capture_output=True, text=True, timeout=timeout)
    if check and r.returncode:
        raise RuntimeError(f"{a}: {r.stdout}{r.stderr}")
    return r.stdout + r.stderr


def vm(cmd, check=False, timeout=600):
    r = subprocess.run([VMSSH, cmd], capture_output=True, text=True, timeout=timeout)
    return r.returncode, re.sub(r"\x1b\[[0-9;]*m", "", r.stdout + r.stderr)


def save(name, text):
    with open(os.path.join(EVID, name), "w") as f:
        f.write(mask(A.scrub(text)))


def main():
    pkg = os.path.join(ROOT, "dist", "stat_server-aarch64-unknown-linux-musl.tar.gz")
    A.docker_rm(SRV)
    sh("docker", "run", "-d", "--name", SRV, "--hostname", "probe", "--network", "ssr-net", "-p", "18101:8080", "-p", "18100:18100",
       "--privileged", "--cgroupns=host", "-v", "/sys/fs/cgroup:/sys/fs/cgroup:rw", "ssr-deb13")
    time.sleep(3)
    sh("docker", "cp", pkg, f"{SRV}:/root/srv.tar.gz")
    sh("docker", "exec", SRV, "bash", "-c", "mkdir -p /opt/ServerStatus && cd /opt/ServerStatus && tar xzf /root/srv.tar.gz && "
       "cp stat_server.service /etc/systemd/system/ && systemctl daemon-reload && systemctl enable --now stat_server")
    A.wait_until(lambda: A.Http("http://localhost:18101").req("GET", "/json/stats.json", raw=True)[0] == 200, 30, 1)
    log("服务端：" + sh("docker", "exec", SRV, "/opt/ServerStatus/stat_server", "--version").strip())
    pw = sh("docker", "exec", SRV, "sed", "-n", "s/^初始密码: //p", "/opt/ServerStatus/admin_initial_password.txt").strip()
    h = A.Http("http://localhost:18101")
    h.login(pw=pw)

    # ---------------------------------------------------------------- only the address
    s, ad = h.req("GET", "/admin/api/addr")
    s, r = h.req("POST", "/admin/api/addr", {"version": ad["version"], "mode": "explicit", "scheme": "http", "domain": "10.0.2.2",
                                             "port": 18100, "panel_url": "http://10.0.2.2:18100", "sync_listen": True})
    log(f"对外地址 http://10.0.2.2:18100/report，勾选同步监听端口 -> HTTP {s}，待重启：{r.get('restart_pending')}")
    A.chk(res, s == 200 and any(p["field"] == "http_addr" and p["saved"].endswith(":18100") for p in r.get("restart_pending", [])),
          "保存地址时同步把 http_addr 改为 18100，页面提示重启后生效")
    s, inst = h.req("GET", "/admin/api/install")
    log("重启前安装页提示：" + " / ".join(inst["commands"]["warnings"]))
    A.chk(res, any("仍在监听" in w for w in inst["commands"]["warnings"]), "重启前安装页提醒先重启服务端")
    sh("docker", "exec", SRV, "systemctl", "restart", "stat_server")
    A.wait_until(lambda: A.Http("http://localhost:18100").req("GET", "/json/stats.json", raw=True)[0] == 200, 30, 1)
    h = A.Http("http://localhost:18100")
    h.login(pw=pw)
    s, inst = h.req("GET", "/admin/api/install")
    cmd = inst["commands"]["curl"]
    KEY[0] = re.search(r"pass=([0-9a-f]+)", cmd).group(1)
    log(f"重启后安装对象 {inst['target']}，提示 {inst['commands']['warnings'] or '无'}")
    log("复制的命令：" + cmd)
    A.chk(res, inst["target"] == "group:default" and not any("监听" in w for w in inst["commands"]["warnings"]),
          "重启后监听 18100，与对外端口一致；默认安装对象为自动生成的 default 组")
    save("01-command.txt", cmd + "\n")

    # ---------------------------------------------------------------- VM: break DNS, clean, install
    code, txt = vm("uname -a; cat /etc/debian_version; systemd-detect-virt")
    log("虚拟机：" + txt.strip().replace("\n", " | "))
    code, txt = vm("sudo systemctl disable --now stat_client 2>/dev/null; sudo rm -rf /etc/systemd/system/stat_client.service /opt/ServerStatus; "
                   "sudo systemctl daemon-reload; "
                   "sudo cp -P /etc/resolv.conf /etc/resolv.conf.a11bak; sudo systemctl disable --now systemd-resolved 2>/dev/null; "
                   "sudo rm -f /etc/resolv.conf; echo 'nameserver 192.0.2.1' | sudo tee /etc/resolv.conf >/dev/null; "
                   "grep ^hosts: /etc/nsswitch.conf; cat /etc/resolv.conf; "
                   "for h in cu.tz.cloudcpp.com ct.tz.cloudcpp.com cm.tz.cloudcpp.com ipv4.google.com deb.debian.org; do "
                   "  s=$(date +%s); if getent ahostsv4 $h >/dev/null; then r=ok; else r=FAIL; fi; echo \"$h $r $(( $(date +%s)-s ))s\"; done")
    save("02-dns-broken.txt", txt)
    log("虚拟机 DNS 已指向 192.0.2.1：\n" + txt.rstrip())
    A.chk(res, txt.count("FAIL") == 5, "虚拟机内测速域名、探测域名和软件源全部解析失败")
    t = time.time()
    code, txt = vm(f"{cmd.replace('| bash', '| sudo bash')}; echo \"[exit code: ${{PIPESTATUS[1]}}]\"", timeout=900)
    save("03-install.log", txt + f"\n# 用时 {time.time() - t:.0f} 秒\n")
    log(f"安装用时 {time.time() - t:.0f} 秒，输出末尾：\n" + "\n".join(txt.rstrip().splitlines()[-8:]))
    nid = (re.search(r"节点标识: (\w+)", txt) or [None, None])[1]
    A.chk(res, "[exit code: 0]" in txt and "服务端已接收本机上报" in txt, "测速 DNS 全部失败时，默认组命令退出码 0 并确认首次上报")
    code, txt = vm("systemctl is-enabled stat_client; systemctl is-active stat_client; systemctl show stat_client -p NRestarts --value; "
                   "sudo grep ^ExecStart= /etc/systemd/system/stat_client.service; sudo journalctl -u stat_client --no-pager | tail -5")
    save("04-service.txt", txt)
    log("服务状态：\n" + mask(txt).rstrip())
    A.chk(res, txt.startswith("enabled\nactive\n0\n") and "--disable-ping" not in txt, "服务 enabled/active，未重启过，未加 --disable-ping")

    def node():
        s, d = h.req("GET", "/admin/api/nodes")
        return {x["id"]: x for x in d["nodes"] if x["kind"] == "group"}
    time.sleep(3)
    nodes = node()
    pub = A.public_json("http://localhost:18100")["servers"]
    save("05-server.json", json.dumps({"admin_nodes": list(nodes.values()), "public": pub}, ensure_ascii=False, indent=1))
    p = next((x for x in pub if x["name"] == nid), {})
    A.chk(res, list(nodes) == [nid] and nodes[nid]["status"] == "online", f"后台只有 1 个动态节点 {nid}，在线")
    A.chk(res, p.get("ping_10010") == 100 and p.get("memory_total", 0) > 0 and p.get("online4"),
          f"公开数据：测速线路 100% 丢包，内存 {p.get('memory_total')} KB、IPv4 在线等其他指标正常")

    # ---------------------------------------------------------------- reboot
    vm("sudo systemctl reboot")
    log("虚拟机重启中…")
    time.sleep(20)
    A.wait_until(lambda: vm("true", timeout=15)[0] == 0, 300, 5)
    A.wait_until(lambda: node().get(nid, {}).get("status") == "online", 120, 3)
    code, txt = vm("journalctl --list-boots --no-pager | tail -2; systemctl is-active stat_client; cat /opt/ServerStatus/.server_status_sys_id; cat /etc/resolv.conf")
    save("06-reboot.txt", txt)
    nodes = node()
    A.chk(res, nid in txt and len(nodes) == 1 and nodes[nid]["status"] == "online", "重启后 stat_client 自启，同一标识重新在线，未重复建档")

    vm("sudo rm -f /etc/resolv.conf; sudo mv /etc/resolv.conf.a11bak /etc/resolv.conf; sudo systemctl enable --now systemd-resolved")
    for x in res:
        log("  " + x)
    ok = all(x.startswith("✔") for x in res)
    log("A11 复测 " + ("通过" if ok else "失败"))
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
