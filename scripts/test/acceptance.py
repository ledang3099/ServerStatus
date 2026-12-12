#!/usr/bin/env python3
"""
Automated acceptance run (A03–A10, A12, A13) against Docker containers.

Prerequisites (see docs/验收报告.md):
  * docker, network `ssr-net`
  * volume ssr-target-dev  : this repo built (debug stat_server + musl release stat_client)
  * volume ssr-target-base : upstream 255ff339 built (target/release/stat_server, stat_client)
  * .work/t1/dist          : client packages (only used by /dl)

Usage:  python3 -I scripts/test/acceptance.py [--only A04,A05]
Writes docs/evidence/acceptance/result.json and result.md.
"""
import argparse
import hashlib
import http.cookiejar
import json
import os
import re
import shutil
import subprocess
import sys
import time
import tomllib
import urllib.error
import urllib.request

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
WORK = os.path.join(ROOT, ".work", "acc")
EVID = os.path.join(ROOT, "docs", "evidence", "acceptance")
NET = "ssr-net"
PORT = 18090
BASE = f"http://localhost:{PORT}"
SRV = "acc-srv"
NEW_SERVER = "/src/target/aarch64-unknown-linux-musl/release/stat_server"  # the binary shipped in dist/
NEW_CLIENT = "/t/aarch64-unknown-linux-musl/release/stat_client"
OLD_SERVER = "/b/release/stat_server"
OLD_CLIENT = "/b/release/stat_client"
ADMIN_PW = "Acc-Plain-1"
ADMIN_PW2 = "Acc-NewPass-2"

RESULTS = []
LOG = []


def log(msg):
    line = f"[{time.strftime('%H:%M:%S')}] {msg}"
    LOG.append(line)
    print(line, flush=True)


def sh(*args, check=True, capture=True):
    r = subprocess.run(args, capture_output=capture, text=True)
    if check and r.returncode != 0:
        raise RuntimeError(f"{' '.join(args)} -> {r.returncode}: {r.stderr.strip()}")
    return r.stdout.strip() if capture else ""


def docker_rm(*names):
    for n in names:
        subprocess.run(["docker", "rm", "-f", n], capture_output=True)


def wait_until(fn, timeout=30, step=1.0):
    end = time.time() + timeout
    last = None
    while time.time() < end:
        try:
            last = fn()
            if last:
                return last
        except Exception as e:  # noqa: BLE001
            last = e
        time.sleep(step)
    return None


# --------------------------------------------------------------------------- http
class Http:
    def __init__(self, base=BASE):
        self.base = base
        self.jar = http.cookiejar.CookieJar()
        self.op = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(self.jar))
        self.csrf = None

    def req(self, method, path, body=None, headers=None, raw=False):
        data = None
        h = dict(headers or {})
        if body is not None:
            data = json.dumps(body).encode()
            h["Content-Type"] = "application/json"
        if self.csrf and method != "GET":
            h.setdefault("X-CSRF-Token", self.csrf)
        r = urllib.request.Request(self.base + path, data=data, method=method, headers=h)
        try:
            resp = self.op.open(r, timeout=20)
            status, text = resp.status, resp.read().decode("utf-8", "replace")
        except urllib.error.HTTPError as e:
            status, text = e.code, e.read().decode("utf-8", "replace")
        if raw:
            return status, text
        try:
            return status, json.loads(text) if text else None
        except json.JSONDecodeError:
            return status, text

    def login(self, user="admin", pw=ADMIN_PW):
        s, d = self.req("POST", "/admin/api/login", {"username": user, "password": pw})
        if s == 200:
            self.csrf = d["csrf"]
        return s, d

    def clone_cookies(self):
        o = Http(self.base)
        for c in self.jar:
            o.jar.set_cookie(c)
        o.csrf = self.csrf
        return o


def public_json(base=BASE):
    with urllib.request.urlopen(base + "/json/stats.json", timeout=10) as r:
        return json.loads(r.read())


# --------------------------------------------------------------------------- servers
def write_config(dirname, text):
    os.makedirs(dirname, exist_ok=True)
    for f in os.listdir(dirname):
        p = os.path.join(dirname, f)
        if os.path.isfile(p):
            os.remove(p)
    with open(os.path.join(dirname, "config.toml"), "w") as f:
        f.write(text)
    dist = os.path.join(ROOT, ".work", "t1", "dist")
    if os.path.isdir(dist):
        shutil.copytree(dist, os.path.join(dirname, "dist"), dirs_exist_ok=True)


def start_new_server(dirname, name=SRV, port=PORT, ro=False, extra_ports=()):
    docker_rm(name)
    args = ["docker", "run", "-d", "--name", name, "--network", NET, "-p", f"{port}:8080"]
    for p in extra_ports:
        args += ["-p", p]
    args += ["-v", "ssr-target-dev:/src/target:ro", "-v", f"{ROOT}:/src:ro",
             "-v", f"{dirname}:/w" + (":ro" if ro else ""), "-w", "/w", "-e", "RUST_LOG=info",
             "debian:trixie", NEW_SERVER, "-c", "/w/config.toml"]
    sh(*args)
    ok = wait_until(lambda: Http(f"http://localhost:{port}").req("GET", "/json/stats.json", raw=True)[0] == 200, 20, 0.5)
    if not ok:
        raise RuntimeError(f"{name} did not start: " + sh("docker", "logs", name, check=False))


def start_old_server(dirname, name="acc-old", port=18091):
    docker_rm(name)
    sh("docker", "run", "-d", "--name", name, "--network", NET, "-p", f"{port}:8080",
       "-v", "ssr-target-base:/b:ro", "-v", f"{dirname}:/w", "-w", "/w",
       "debian:trixie", OLD_SERVER, "-c", "/w/config.toml")
    wait_until(lambda: Http(f"http://localhost:{port}").req("GET", "/json/stats.json", raw=True)[0] == 200, 20, 0.5)


def client(name, args, old=False, hostname=None):
    docker_rm(name)
    vol = "ssr-target-base:/b:ro" if old else "ssr-target-dev:/t:ro"
    binary = OLD_CLIENT if old else NEW_CLIENT
    a = ["docker", "run", "-d", "--name", name, "--network", NET, "-w", "/tmp", "-v", vol]
    if hostname:
        a += ["--hostname", hostname]
    sh(*a, "rust:1-trixie", binary, *args, "--disable-ping")


BASE_CONFIG = f'''# 侦听地址, ipv6 使用 [::]:9394
grpc_addr = "0.0.0.0:9394"
http_addr = "0.0.0.0:8080"
# 默认30s无上报判定下线
offline_threshold = 30
grpc_tls = 0
tls_dir = "tls"
jwt_secret = ""
admin_user = "admin"
admin_pass = "{ADMIN_PW}"
hosts = [
  {{name = "h1", password = "p1", alias = "n1", location = "cn", type = "kvm"}},
  {{name = "h2", password = "p2", alias = "n2", location = "us", type = "kvm", disabled = false}},
  # 最小化配置
  {{name = "win", password = "pp", alias = "windows"}},
]
hosts_group = [
  {{gid = "g1", password = "gp1", location = "jp", type = "kvm"}},
  {{gid = "g2", password = "gp2", location = "sg", type = "kvm", notify = true}},
]
group_gc = 30
workspace = "/opt/ServerStatus"
notify_interval = 30
[tgbot]
# 开关 true 打开
enabled = false
bot_token = "<tg bot token>"
chat_id = "<chat id>"
title = "❗<b>Server Status</b>"
online_tpl =  "{{{{config.title}}}} up {{{{host.name}}}}"
offline_tpl = "{{{{config.title}}}} down {{{{host.name}}}}"
custom_tpl = """
{{% if host.memory_used / host.memory_total > 0.5  %}}
mem {{{{host.name}}}}
{{% endif %}}
"""
[log]
enabled = false
log_dir = "/opt/ServerStatus/logs"
tpl = """{{{{ event }}}}"""
[wechat]
enabled = false
corp_id = "<corp id>"
corp_secret = "WECHAT-ORIGINAL-SECRET"
agent_id = "<agent id>"
title = "t"
online_tpl  = "a"
offline_tpl = "b"
custom_tpl = ""
[email]
enabled = false
server = "smtp.example.com"
username = "user@example.com"
password = "MAIL-ORIGINAL-SECRET"
to = "a@example.com"
subject = "s"
title = "t"
online_tpl  = "a"
offline_tpl = "b"
custom_tpl = ""
[webhook]
# 总开关
enabled = false
  [[webhook.receiver]] # 通用型 webhook
  enabled = false
  url = "http://127.0.0.1:9/hook1"
  headers = {{ content-type = "application/json" }}
  username = "u"
  password = "WH-ORIGINAL-1"
  timeout = 5 #s
  script = """[true, #{{event: event}}]"""

  [[webhook.receiver]] # second
  enabled = false
  url = "http://127.0.0.1:9/hook2"
  headers = {{ content-type = "application/json" }}
  timeout = 5
  script = """[false, #{{}}]"""

  [[webhook.receiver]] # third
  enabled = false
  url = "http://127.0.0.1:9/hook3"
  headers = {{ content-type = "application/json" }}
  timeout = 5
  script = """[false, #{{}}]"""
'''


def record(case, title, passed, details, evidence=None):
    status = "通过" if passed else "失败"
    RESULTS.append({"id": case, "title": title, "status": status, "details": details, "evidence": evidence or {}})
    log(f"{case} {status}: {title}")
    for d in details:
        log(f"    - {d}")


def checks():
    return []


def chk(lst, cond, text):
    lst.append(("✔ " if cond else "✘ ") + text)
    return bool(cond)


def cfg_path(dirname):
    return os.path.join(dirname, "config.toml")


def read_toml(dirname):
    with open(cfg_path(dirname), "rb") as f:
        return tomllib.load(f)


# --------------------------------------------------------------------------- cases
def a03(d):
    c = []
    ok = True
    guest = Http()
    for m, p in [("GET", "/admin/api/config"), ("GET", "/admin/api/nodes"), ("POST", "/admin/api/config"), ("POST", "/admin/api/password")]:
        s, _ = guest.req(m, p, {} if m == "POST" else None)
        ok &= chk(c, s == 401, f"访客 {m} {p} -> {s}")
    a = Http()
    s, _ = a.login(pw="wrong")
    ok &= chk(c, s == 401, f"错误密码登录 -> {s}")
    s, _ = a.login()
    ok &= chk(c, s == 200, f"正确密码登录 -> {s}")
    with open(cfg_path(d)) as f:
        stored = re.search(r'^admin_pass = "(.*)"', f.read(), re.M).group(1)
    ok &= chk(c, stored.startswith("$argon2id$"), "配置中 admin_pass 已为 argon2id 哈希（明文已迁移，见 .bak 备份）")
    s, _ = a.req("POST", "/admin/api/password", {"current": "x", "new": "y" * 9, "confirm": "y" * 9}, headers={"X-CSRF-Token": "bad"})
    ok &= chk(c, s == 403, f"缺少/错误 CSRF 令牌的写请求 -> {s}")
    s, d1 = a.req("POST", "/admin/api/password", {"current": "wrong", "new": ADMIN_PW2, "confirm": ADMIN_PW2})
    ok &= chk(c, s == 403, f"错误旧密码改密 -> {s} {d1.get('message') if isinstance(d1, dict) else ''}")
    old_session = a.clone_cookies()
    s, _ = a.req("POST", "/admin/api/password", {"current": ADMIN_PW, "new": ADMIN_PW2, "confirm": ADMIN_PW2})
    ok &= chk(c, s == 200, f"正确改密 -> {s}")
    s, _ = old_session.req("GET", "/admin/api/session")
    ok &= chk(c, s == 401, f"改密前的会话复用 -> {s}")
    s, _ = Http().login(pw=ADMIN_PW)
    ok &= chk(c, s == 401, f"旧密码登录 -> {s}")
    b = Http()
    s, _ = b.login(pw=ADMIN_PW2)
    ok &= chk(c, s == 200, f"新密码登录 -> {s}")
    kept = b.clone_cookies()
    s, _ = b.req("POST", "/admin/api/logout", {})
    ok &= chk(c, s == 200, f"退出 -> {s}")
    s, _ = kept.req("GET", "/admin/api/session")
    ok &= chk(c, s == 401, f"退出后复用该会话 -> {s}")
    logs = sh("docker", "logs", SRV, check=False) + subprocess.run(["docker", "logs", SRV], capture_output=True, text=True).stderr
    ok &= chk(c, ADMIN_PW not in logs and ADMIN_PW2 not in logs, "服务端日志不含管理员明文密码")
    record("A03", "访客拒绝、登录、改密、退出与会话失效", ok, c)


def a04(d):
    c = []
    ok = True
    a = Http()
    a.login(pw=ADMIN_PW2)
    s, cfg = a.req("GET", "/admin/api/config")
    raw = json.dumps(cfg, ensure_ascii=False)
    ok &= chk(c, all(x not in raw for x in ["WECHAT-ORIGINAL-SECRET", "MAIL-ORIGINAL-SECRET", "WH-ORIGINAL-1", '"gp1"', '"p1"']), "GET /admin/api/config 不返回任何敏感值（仅“已设置”标记）")
    ver = cfg["version"]
    multiline = "{% if host.cpu > 90 %}\nCPU 高: {{host.name}}\n{% endif %}\n"
    set_ops = [
        {"path": ["http_addr"], "value": "0.0.0.0:18080"},
        {"path": ["grpc_addr"], "value": "0.0.0.0:9395"},
        {"path": ["tls_dir"], "value": "tls2"},
        {"path": ["workspace"], "value": "/opt/ss-test"},
        {"path": ["offline_threshold"], "value": 45},
        {"path": ["notify_interval"], "value": 20},
        {"path": ["group_gc"], "value": 600},
        {"path": ["web", "theme"], "value": "hotaru"},
                {"path": ["tgbot", "bot_token"], "value": "TG-NEW-SECRET"},
        {"path": ["tgbot", "chat_id"], "value": "10086"},
        {"path": ["tgbot", "title"], "value": "标题"},
        {"path": ["tgbot", "online_tpl"], "value": "up {{host.name}}"},
        {"path": ["tgbot", "offline_tpl"], "value": "down {{host.name}}"},
        {"path": ["tgbot", "custom_tpl"], "value": multiline},
        {"path": ["email", "password"], "value": ""},
        {"path": ["email", "to"], "value": "ops@example.com;sre@example.com"},
        {"path": ["log", "enabled"], "value": True},
        {"path": ["log", "log_dir"], "value": "/tmp/ssr-events"},
        {"path": ["log", "tpl"], "value": "{{ event }}\n{{ host.name }}"},
        {"path": ["wechat", "agent_id"], "value": "1000002"},
        {"path": ["webhook", "enabled"], "value": True},
    ]
    arrays = [
        {"path": ["hosts"], "items": [
            {"_orig": 1, "alias": "美国二号", "monthstart": 15, "labels": "os=debian;"},
            {"_orig": 0, "notify": False},
            {"name": "h9", "password": "p9", "alias": "新节点", "location": "de", "type": "vps", "monthstart": 1, "notify": True, "disabled": False, "labels": ""},
        ]},
        {"path": ["hosts_group"], "items": [
            {"_orig": 0, "location": "🇯🇵"},
            {"_orig": 1},
            {"gid": "g3", "password": "gp3", "location": "kr", "type": "kvm", "notify": False, "labels": "x=1;"},
        ]},
        {"path": ["webhook", "receiver"], "items": [
            {"_orig": 0, "enabled": True, "headers": {"content-type": "application/json", "x-token": "abc"}, "timeout": 7, "password": "WH-NEW-1"},
            {"enabled": True, "url": "http://127.0.0.1:9/new", "headers": {"content-type": "text/plain"}, "username": "bot", "timeout": 3,
             "script": "let m = \"多行\";\n[true, #{text: m}]\n"},
        ]},
    ]
    s, r = a.req("POST", "/admin/api/config", {"version": ver, "set": set_ops, "arrays": arrays})
    ok &= chk(c, s == 200 and r.get("changed"), f"一次提交全部修改 -> {s}")
    alive = Http().req("GET", "/json/stats.json", raw=True)[0] == 200
    srvlog = subprocess.run(["docker", "logs", SRV], capture_output=True, text=True)
    ok &= chk(c, alive and "HTTP notifiers disabled" in srvlog.stdout + srvlog.stderr,
              "启用 Webhook 时服务端缺少 CA 证书：通知被停用并记录错误，服务端继续运行")
    pend = {p["field"] for p in (r.get("restart_pending") or [])} if isinstance(r, dict) else set()
    ok &= chk(c, {"http_addr", "grpc_addr", "tls_dir"} <= pend, f"需重启字段被标注为“已保存、重启后生效”: {sorted(pend)}")
    t = read_toml(d)
    ok &= chk(c, t["offline_threshold"] == 45 and t["group_gc"] == 600 and t["notify_interval"] == 20, "数值字段写入")
    ok &= chk(c, t["web"]["theme"] == "hotaru" and t["workspace"] == "/opt/ss-test", "[web].theme / workspace 写入")
    ok &= chk(c, t["tgbot"]["custom_tpl"] == multiline and t["log"]["tpl"] == "{{ event }}\n{{ host.name }}", "多行模板保持换行")
    ok &= chk(c, t["tgbot"]["bot_token"] == "TG-NEW-SECRET", "敏感值“替换”生效")
    ok &= chk(c, t["wechat"]["corp_secret"] == "WECHAT-ORIGINAL-SECRET", "未提交的敏感值“保留”（wechat.corp_secret）")
    ok &= chk(c, t["email"]["password"] == "", "敏感值“清空”生效（email.password）")
    hosts = t["hosts"]
    ok &= chk(c, [h["name"] for h in hosts] == ["h2", "h1", "h9"], f"静态节点增删与排序: {[h['name'] for h in hosts]}")
    ok &= chk(c, hosts[0]["password"] == "p2" and hosts[1]["password"] == "p1", "已有节点口令保留")
    ok &= chk(c, hosts[0]["monthstart"] == 15 and hosts[1]["notify"] is False, "节点字段修改")
    ok &= chk(c, [g["gid"] for g in t["hosts_group"]] == ["g1", "g2", "g3"] and t["hosts_group"][0]["password"] == "gp1", "注册组模板新增并保留口令")
    rec = t["webhook"]["receiver"]
    ok &= chk(c, len(rec) == 2 and rec[0]["url"].endswith("hook1") and rec[1]["url"].endswith("new"), f"Webhook 接收器数量与顺序: {len(rec)}")
    ok &= chk(c, rec[0]["headers"] == {"content-type": "application/json", "x-token": "abc"} and rec[0]["timeout"] == 7 and rec[0]["password"] == "WH-NEW-1", "接收器 headers 字典 / timeout / 认证")
    ok &= chk(c, rec[1]["script"] == "let m = \"多行\";\n[true, #{text: m}]\n" and "password" not in rec[1], "新接收器多行 script；未设置可选认证")
    text = open(cfg_path(d)).read()
    ok &= chk(c, "# 侦听地址, ipv6 使用 [::]:9394" in text and "# 开关 true 打开" in text and "# 通用型 webhook" in text, "注释保留")
    # strict validation: TLS without certificates
    s2, cfg2 = a.req("GET", "/admin/api/config")
    s3, r3 = a.req("POST", "/admin/api/config", {"version": cfg2["version"], "set": [{"path": ["grpc_tls"], "value": 1}]})
    ok &= chk(c, s3 == 422 and "tls" in json.dumps(r3, ensure_ascii=False), f"grpc_tls=1 但证书缺失 -> {s3}（拒绝保存）")
    s3, r3 = a.req("POST", "/admin/api/config", {"version": cfg2["version"], "arrays": [{"path": ["hosts"], "items": [{"_orig": 0}, {"_orig": 0}]}]})
    ok &= chk(c, s3 == 422, f"重复的节点标识 -> {s3}（拒绝保存）")
    # restore listen address so the container port mapping still works after restart
    s4, r4 = a.req("POST", "/admin/api/config", {"version": cfg2["version"], "set": [{"path": ["http_addr"], "value": "0.0.0.0:8080"}]})
    ok &= chk(c, s4 == 200, "http_addr 改回 0.0.0.0:8080（以便重启后访问）")
    before = open(cfg_path(d)).read()
    sh("docker", "restart", SRV)
    wait_until(lambda: Http().req("GET", "/json/stats.json", raw=True)[0] == 200, 20, 0.5)
    b = Http()
    b.login(pw=ADMIN_PW2)
    s, cfg3 = b.req("GET", "/admin/api/config")
    ok &= chk(c, open(cfg_path(d)).read() == before, "重启后文件未被改写")
    ok &= chk(c, cfg3["effective"]["notify_interval"] == 30 and cfg3["effective"]["offline_threshold"] == 45, "重启后读回：notify_interval 有效值 30（20 按规则修正），offline_threshold 45")
    ok &= chk(c, not cfg3["restart_pending"], "重启后无待生效项")
    ok &= chk(c, "9395" in sh("docker", "logs", SRV, check=False) + subprocess.run(["docker", "logs", SRV], capture_output=True, text=True).stderr, "重启后 gRPC 监听 9395 生效")
    ok &= chk(c, cfg3["doc"]["tgbot"]["bot_token"] == {"__secret": True, "set": True} and cfg3["doc"]["email"]["password"] == {"__secret": True, "set": False}, "读回的敏感值仅显示“已设置/未设置”")
    import glob, stat as st_
    modes = {os.path.basename(f): oct(st_.S_IMODE(os.stat(f).st_mode)) for f in [cfg_path(d)] + sorted(glob.glob(cfg_path(d) + ".bak-*"))}
    ok &= chk(c, len(modes) > 1 and all(m == "0o600" for m in modes.values()), f"后台保存后配置与 {len(modes) - 1} 份备份均为 0600（服务账号可读）：{sorted(set(modes.values()))}")
    record("A04", "逐字段修改、多行模板、两个接收器与敏感值，重启读回，文件权限", ok, c)


def a05(d):
    c = []
    ok = True
    a = Http()
    a.login(pw=ADMIN_PW2)
    s, cfg = a.req("GET", "/admin/api/config")
    v1 = cfg["version"]
    text = open(cfg_path(d)).read()
    text = 'x_custom_unknown = "keep-me" # 未知键\n' + text.replace("offline_threshold = 45", "offline_threshold = 50") + "\n# manual-comment-xyz\n"
    with open(cfg_path(d), "w") as f:
        f.write(text)
    s, r = a.req("POST", "/admin/api/config", {"version": v1, "set": [{"path": ["tgbot", "chat_id"], "value": "STALE"}]})
    ok &= chk(c, s == 409 and r.get("kind") == "conflict", f"打开页面后手工改文件，再提交旧表单 -> {s} {r.get('message') if isinstance(r, dict) else ''}")
    t = read_toml(d)
    ok &= chk(c, t["offline_threshold"] == 50 and t["tgbot"]["chat_id"] == "10086", "冲突时手工值保留，旧表单未写入")
    s, cfg = a.req("GET", "/admin/api/config")
    ok &= chk(c, cfg["version"] != cfg["running_version"], "后台提示“磁盘配置已修改、尚未载入”")
    s, r = a.req("POST", "/admin/api/config/reload", {})
    ok &= chk(c, s == 200, f"点击“从磁盘重新载入” -> {s}")
    s, cfg = a.req("GET", "/admin/api/config")
    ok &= chk(c, cfg["effective"]["offline_threshold"] == 50, "重新载入后运行值为手工修改的 50")
    s, r = a.req("POST", "/admin/api/config", {"version": cfg["version"], "set": [{"path": ["tgbot", "chat_id"], "value": "20000"}]})
    ok &= chk(c, s == 200, f"新一轮编辑保存 -> {s}")
    text = open(cfg_path(d)).read()
    t = read_toml(d)
    ok &= chk(c, t["tgbot"]["chat_id"] == "20000" and t["offline_threshold"] == 50, "新值写入，手工值保留")
    ok &= chk(c, 'x_custom_unknown = "keep-me" # 未知键' in text and "# manual-comment-xyz" in text, "未知键与手工注释保留")
    record("A05", "并发修改冲突检测、重新载入与注释/未知键保留", ok, c)


def a06(d):
    c = []
    ok = True
    a = Http()
    a.login(pw=ADMIN_PW2)
    good = open(cfg_path(d)).read()
    lines = good.split("\n")
    idx = next(i for i, l in enumerate(lines) if l.startswith("offline_threshold"))
    lines[idx] = "offline_threshold = = 50"
    with open(cfg_path(d), "w") as f:
        f.write("\n".join(lines))
    s, r = a.req("POST", "/admin/api/config/reload", {})
    err = (r.get("errors") or [{}])[0] if isinstance(r, dict) else {}
    ok &= chk(c, s == 422 and err.get("line") == idx + 1, f"语法错误重载 -> {s}，定位第 {err.get('line')} 行（实际第 {idx + 1} 行）：{err.get('message')}")
    st, _ = Http().req("GET", "/json/stats.json", raw=True)
    ok &= chk(c, st == 200, "状态页继续服务")
    s, cfg = a.req("GET", "/admin/api/config")
    ok &= chk(c, cfg["effective"]["offline_threshold"] == 50 and cfg["parse_errors"], "继续使用上次有效配置；后台显示解析错误")
    s, r = a.req("POST", "/admin/api/config", {"version": cfg["version"], "set": [{"path": ["tgbot", "chat_id"], "value": "X"}]})
    ok &= chk(c, s == 422, f"文件损坏时拒绝保存 -> {s}")
    with open(cfg_path(d), "w") as f:
        f.write(good)
    s, r = a.req("POST", "/admin/api/config/reload", {})
    ok &= chk(c, s == 200, f"修复后重新载入 -> {s}")
    # read-only directory: a second server with the config mounted read-only
    ro_dir = d + "-ro"
    shutil.rmtree(ro_dir, ignore_errors=True)
    shutil.copytree(d, ro_dir, ignore=shutil.ignore_patterns("*.bak-*"))
    before = hashlib.sha256(open(cfg_path(ro_dir), "rb").read()).hexdigest()
    start_new_server(ro_dir, name="acc-ro", port=18092, ro=True)
    b = Http("http://localhost:18092")
    s, _ = b.login(pw=ADMIN_PW2)
    s, cfg = b.req("GET", "/admin/api/config")
    ok &= chk(c, bool(cfg.get("writable")), f"后台提示无法保存：{cfg.get('writable')}")
    s, r = b.req("POST", "/admin/api/config", {"version": cfg["version"], "set": [{"path": ["tgbot", "chat_id"], "value": "RO"}]})
    ok &= chk(c, s == 500 and isinstance(r, dict) and r.get("kind") == "io", f"保存到只读目录 -> {s} {r.get('message') if isinstance(r, dict) else ''}")
    after = hashlib.sha256(open(cfg_path(ro_dir), "rb").read()).hexdigest()
    ok &= chk(c, before == after, "文件完整未改动")
    docker_rm("acc-ro")
    record("A06", "语法错误定位、沿用有效配置、只读目录写入失败反馈", ok, c)


def extract_addr(script):
    m = re.search(r"ExecStart=\S*stat_client (?:-a )[\"']([^\"']+)[\"']", script)
    return m.group(1) if m else None


def a07():
    c = []
    ok = True
    d_new = os.path.join(WORK, "a07-new")
    d_old = os.path.join(WORK, "a07-old")
    cases = [
        ("显式 server_url（自定义端口与路径）", 'server_url = "https://probe.example.com:8443/custom/report"', {}),
        ("留空，按 Host 推导", "", {"Host": "status.example.com"}),
        ("留空，按反代头推导", "", {"Host": "10.0.0.5:8080", "X-Forwarded-Proto": "https", "X-Forwarded-Host": "proxy.example.com"}),
    ]
    for title, line, headers in cases:
        conf = BASE_CONFIG.replace('workspace = "/opt/ServerStatus"', line + '\nworkspace = "/opt/ServerStatus"')
        write_config(d_new, conf)
        write_config(d_old, conf)
        start_new_server(d_new, name="acc-a07", port=18093)
        start_old_server(d_old)
        q = "/i?gid=g1&pass=gp1&alias=web-01"
        _, s_new = Http("http://localhost:18093").req("GET", q, headers=headers, raw=True)
        _, s_old = Http("http://localhost:18091").req("GET", q, headers=headers, raw=True)
        an, ao = extract_addr(s_new), extract_addr(s_old)
        ok &= chk(c, an and an == ao, f"{title}: 原版 {ao} / 重构版 {an}")
    docker_rm("acc-old")
    # domain / port replacement keeps scheme, path and TLS
    a = Http("http://localhost:18093")
    a.login()
    for cur, dom, port, want in [
        ("grpc://192.0.2.10:9394", "probe.example.com", 9394, "grpc://probe.example.com:9394"),
        ("https://probe.example.com:8443/custom/report", "edge.example.com", 443, "https://edge.example.com:443/custom/report"),
        ("grpcs://192.0.2.10:9394", "probe.example.com", 19394, "grpcs://probe.example.com:19394"),
    ]:
        s, cfg = a.req("GET", "/admin/api/config")
        a.req("POST", "/admin/api/config", {"version": cfg["version"], "set": [{"path": ["server_url"], "value": cur}]})
        s, ad = a.req("GET", "/admin/api/addr")
        s, r = a.req("POST", "/admin/api/addr", {"version": ad["version"], "mode": "explicit", "domain": dom, "port": port})
        got = read_toml(d_new).get("server_url")
        ok &= chk(c, s == 200 and got in (want, want.replace(":443/", "/")), f"{cur} 改域名/端口 -> {got}")
    s, ad = a.req("GET", "/admin/api/addr")
    for dom, port, why in [("probe.example.com", 70000, "越界端口"), ("probe.example.com", 0, "端口 0"), ("a.com/x", 80, "含路径"), ("0.0.0.0", 80, "通配地址"), ("*.example.com", 80, "通配符")]:
        s, r = a.req("POST", "/admin/api/addr", {"version": ad["version"], "mode": "explicit", "domain": dom, "port": port})
        ok &= chk(c, s == 422, f"{why} {dom}:{port} -> {s} 拒绝保存")
    docker_rm("acc-a07")
    record("A07", "上报地址推导与原版等价；只替换域名端口；非法输入拒绝", ok, c)


def node_status(a, nid):
    s, d = a.req("GET", "/admin/api/nodes")
    for n in d["nodes"]:
        if n["id"] == nid:
            return n["status"]
    return None


def group_node_id(container):
    return wait_until(lambda: sh("docker", "exec", container, "cat", "/tmp/.server_status_sys_id", check=False), 20, 1)


def a08_a09_a10(d):
    a = Http()
    a.login(pw=ADMIN_PW2)
    # A07 domain mode + IP mode clients
    srv_ip = sh("docker", "inspect", "-f", "{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}", SRV)
    client("acc-c-h1", ["-a", f"http://{srv_ip}:8080/report", "-u", "h1", "-p", "p1"], hostname="static-1")
    client("acc-c-g1", ["-a", f"grpc://{SRV}:9395", "-g", "g1", "-p", "gp1", "--alias", "dyn-1"], hostname="dyn-1")
    client("acc-c-dupA", ["-a", f"http://{SRV}:8080/report", "-g", "g2", "-p", "gp2", "--alias", "same-host"], hostname="same-host")
    client("acc-c-dupB", ["-a", f"http://{SRV}:8080/report", "-g", "g2", "-p", "gp2", "--alias", "same-host"], hostname="same-host")
    gid1 = group_node_id("acc-c-g1")
    dupA = group_node_id("acc-c-dupA")
    dupB = group_node_id("acc-c-dupB")
    wait_until(lambda: node_status(a, gid1) == "online" and node_status(a, "h1") == "online" and node_status(a, dupA) == "online" and node_status(a, dupB) == "online", 30)

    c = []
    ok = True
    ok &= chk(c, node_status(a, "h1") == "online", f"IP 地址模式 http://{srv_ip}:8080/report 静态节点 h1 上线")
    ok &= chk(c, node_status(a, gid1) == "online", f"域名模式 grpc://{SRV}:9395 动态节点 {gid1} 上线（Docker DNS 解析）")
    RESULTS.append({"id": "A07-run", "title": "域名模式与原 IP 配置实际上报", "status": "通过" if ok else "失败", "details": c, "evidence": {}})
    log(f"A07-run {'通过' if ok else '失败'}")
    for x in c:
        log("    - " + x)

    # ---- A08
    c = []
    ok = True
    s, cfg = a.req("GET", "/admin/api/config")
    thr = cfg["effective"]["offline_threshold"]
    ok &= chk(c, node_status(a, "h2") == "pending", "已配置未上报的静态节点 h2 显示“待上线”")
    sh("docker", "stop", "acc-c-g1")
    sh("docker", "stop", "acc-c-h1")
    t0 = time.time()
    off = wait_until(lambda: node_status(a, gid1) == "offline" and node_status(a, "h1") == "offline", thr + 30, 2)
    ok &= chk(c, off, f"停止 Client {int(time.time() - t0)} 秒后（阈值 {thr} 秒）静态与动态节点均显示离线")
    pub = {s["name"]: s for s in public_json()["servers"]}
    ok &= chk(c, pub.get("h1") and not (pub["h1"]["online4"] or pub["h1"]["online6"]), "状态页同时显示离线")
    sh("docker", "start", "acc-c-g1")
    sh("docker", "start", "acc-c-h1")
    on = wait_until(lambda: node_status(a, gid1) == "online" and node_status(a, "h1") == "online", 30, 1)
    ok &= chk(c, on, "重新启动后恢复在线")
    ok &= chk(c, group_node_id("acc-c-g1") == gid1, f"动态节点沿用同一身份 {gid1}")
    s, nd = a.req("GET", "/admin/api/nodes")
    ok &= chk(c, sum(1 for n in nd["nodes"] if n["id"] == gid1) == 1, "节点列表中无重复条目")
    record("A08", "静态/动态节点 在线→离线→在线，身份延续", ok, c)

    # ---- A09
    c = []
    ok = True
    ok &= chk(c, dupA != dupB, f"两台同主机名机器获得不同标识 {dupA[:8]}… / {dupB[:8]}…")
    s, r = a.req("POST", "/admin/api/group", {"name": "东京机房", "order": 10})
    gid = r["id"]
    a.req("POST", "/admin/api/node", {"id": dupA, "display_name": "东京-A", "note": "SECRET-NOTE-A", "group": gid, "order": 20})
    a.req("POST", "/admin/api/node", {"id": dupB, "display_name": "东京-B", "note": "SECRET-NOTE-B", "group": gid, "order": 10})
    time.sleep(1.5)
    srv = [s for s in public_json()["servers"] if s["name"] in (dupA, dupB)]
    ok &= chk(c, [s["alias"] for s in srv] == ["东京-B", "东京-A"] and all(s["group"] == "东京机房" for s in srv), f"不同排序值 20/10：{[s['alias'] for s in srv]}")
    ok &= chk(c, node_status(a, dupA) == "online" and node_status(a, dupB) == "online", "改名移组后两节点继续上报（认证不受影响）")
    a.req("POST", "/admin/api/node", {"id": dupA, "display_name": "东京-A", "note": "SECRET-NOTE-A", "group": gid, "order": 10})
    time.sleep(1.5)
    srv = [s for s in public_json()["servers"] if s["name"] in (dupA, dupB)]
    exp = ["东京-A", "东京-B"] if dupA < dupB else ["东京-B", "东京-A"]
    ok &= chk(c, [s["alias"] for s in srv] == exp, f"相同排序值 10：按稳定标识排序 {[s['alias'] for s in srv]}")
    sh("docker", "restart", SRV)
    wait_until(lambda: Http().req("GET", "/json/stats.json", raw=True)[0] == 200, 20, 0.5)
    time.sleep(4)
    a = Http()
    a.login(pw=ADMIN_PW2)
    srv = [s for s in public_json()["servers"] if s["name"] in (dupA, dupB)]
    s, nd = a.req("GET", "/admin/api/nodes")
    notes = {n["id"]: n["note"] for n in nd["nodes"]}
    ok &= chk(c, [s["alias"] for s in srv] == exp and all(s["group"] == "东京机房" for s in srv), "重启服务后分组、名称、次序保持")
    ok &= chk(c, notes.get(dupA) == "SECRET-NOTE-A" and notes.get(dupB) == "SECRET-NOTE-B", "重启后备注保持（管理员可见）")
    record("A09", "同主机名节点独立改名/备注/分组/排序并持久", ok, c)

    # ---- A10
    c = []
    ok = True
    j1 = public_json()
    with urllib.request.urlopen(BASE + "/themes/hotaru/json/stats.json") as r:
        j2 = json.loads(r.read())
    order1 = [(s["name"], s["alias"], s["group"]) for s in j1["servers"]]
    order2 = [(s["name"], s["alias"], s["group"]) for s in j2["servers"]]
    ok &= chk(c, order1 == order2, "default 与 hotaru 主题读取的数据顺序、名称、分组一致")
    groups_in_order = [g for _, _, g in order1]
    ok &= chk(c, groups_in_order.index("东京机房") < len(groups_in_order) and groups_in_order[: groups_in_order.count("东京机房")] == ["东京机房"] * groups_in_order.count("东京机房"), "分组节点在前、未分组在后")
    leaks = []
    for path in ["/json/stats.json", "/themes/hotaru/json/stats.json", "/", "/?theme=hotaru", "/themes/hotaru/config.js"]:
        _, body = Http().req("GET", path, raw=True)
        for secret in ["SECRET-NOTE", "gp1", "gp2", '"p1"', "TG-NEW-SECRET", "argon2"]:
            if secret in body:
                leaks.append(f"{path}:{secret}")
    ok &= chk(c, not leaks, f"公开 HTML 与响应不含私有备注、节点口令或组口令 {leaks or ''}")
    _, html = Http().req("GET", "/?theme=hotaru", raw=True)
    ok &= chk(c, '<base href="/themes/hotaru/">' in html, "访客可通过 /?theme=hotaru 预览附加主题")
    s, cfg = a.req("GET", "/admin/api/config")
    _, html = Http().req("GET", "/", raw=True)
    ok &= chk(c, cfg["effective"]["theme"] == "hotaru" and "themes/hotaru" in html, "后台保存的默认主题（A04 设为 hotaru）对 / 生效")
    record("A10", "各主题分组/名称/顺序一致，公开数据脱敏", ok, c)


def a12():
    c = []
    ok = True
    d_new = os.path.join(WORK, "a12-new")
    d_old = os.path.join(WORK, "a12-old")
    write_config(d_new, BASE_CONFIG)
    write_config(d_old, BASE_CONFIG)
    start_new_server(d_new, name="acc-a12", port=18094)
    start_old_server(d_old, name="acc-old", port=18091)
    a = Http("http://localhost:18094")
    a.login()
    # original client -> new server
    client("acc-o1", ["-a", "http://acc-a12:8080/report", "-u", "h1", "-p", "p1"], old=True)
    client("acc-o2", ["-a", "grpc://acc-a12:9394", "-g", "g1", "-p", "gp1", "--alias", "old-grpc"], old=True)
    client("acc-o3", ["-a", "http://acc-a12:8080/report", "-g", "g2", "-p", "gp2", "--alias", "old-http-group"], old=True)
    client("acc-o4", ["-a", "grpc://acc-a12:9394", "-u", "h2", "-p", "p2"], old=True)
    got = wait_until(lambda: {s["alias"] for s in public_json("http://localhost:18094")["servers"]} >= {"n1", "n2", "old-grpc", "old-http-group"} or None, 30, 1)
    servers = {s["alias"]: s for s in public_json("http://localhost:18094")["servers"]}
    ok &= chk(c, got, f"原版 Client → 重构服务端：HTTP 静态、gRPC 静态、gRPC 组、HTTP 组均上线 {sorted(servers)}")
    ok &= chk(c, servers.get("old-grpc", {}).get("gid") == "g1" and servers.get("old-http-group", {}).get("gid") == "g2", "组归属与原版一致（gid）")
    ok &= chk(c, all(servers[k]["memory_total"] > 0 for k in servers), "指标格式被正确解析（memory_total 等）")
    # new client -> original server
    client("acc-n1", ["-a", "http://acc-old:8080/report", "-u", "h1", "-p", "p1"])
    client("acc-n2", ["-a", "grpc://acc-old:9394", "-g", "g1", "-p", "gp1", "--alias", "new-grpc"])
    got = wait_until(lambda: {s["alias"] for s in public_json("http://localhost:18091")["servers"]} >= {"n1", "new-grpc"} or None, 30, 1)
    old_servers = {s["alias"]: s for s in public_json("http://localhost:18091")["servers"]}
    ok &= chk(c, got, f"重构 Client → 原版服务端：HTTP 静态、gRPC 组均上线 {sorted(old_servers)}")
    # report period: latest_ts advances once per second on both servers
    t1 = public_json("http://localhost:18091")["servers"][0]["latest_ts"]
    time.sleep(3)
    t2 = public_json("http://localhost:18091")["servers"][0]["latest_ts"]
    ok &= chk(c, 2 <= t2 - t1 <= 4, f"上报周期与原版一致（默认 1 秒，3 秒内前进 {t2 - t1}）")
    # install parameters
    q = "/i?gid=g1&pass=gp1&alias=web-01&interval=3&vnstat=1&notify=0&type=kvm&loc=jp"
    _, sn = Http("http://localhost:18094").req("GET", q, headers={"Host": "probe.example.com"}, raw=True)
    _, so = Http("http://localhost:18091").req("GET", q, headers={"Host": "probe.example.com"}, raw=True)

    def flags(script):
        line = re.search(r"ExecStart=\S+ (.*)", script).group(1)
        return re.sub(r"['\"]", "", line).split()

    ok &= chk(c, flags(sn) == flags(so), f"安装参数映射一致：{' '.join(flags(sn))}")
    st, _ = Http("http://localhost:18094").req("GET", "/i?gid=g1&pass=wrong&alias=x", raw=True)
    so_st, _ = Http("http://localhost:18091").req("GET", "/i?gid=g1&pass=wrong&alias=x", raw=True)
    ok &= chk(c, st == so_st == 401, f"错误组口令请求安装脚本：原版 {so_st} / 重构版 {st}")
    docker_rm("acc-o1", "acc-o2", "acc-o3", "acc-o4", "acc-n1", "acc-n2")
    record("A12", "原版/重构版 Client 与服务端双向兼容", ok, c)
    return a


def a13(a):
    c = []
    ok = True
    client("acc-bad1", ["-a", "http://acc-a12:8080/report", "-u", "win", "-p", "WRONG"])
    client("acc-bad2", ["-a", "grpc://acc-a12:9394", "-g", "g2", "-p", "WRONG", "--alias", "bad-grpc"])
    time.sleep(6)
    logs1 = subprocess.run(["docker", "logs", "acc-bad1"], capture_output=True, text=True).stderr
    logs2 = subprocess.run(["docker", "logs", "acc-bad2"], capture_output=True, text=True).stderr
    ok &= chk(c, "401" in logs1, "错误静态口令（HTTP）被拒：401 Unauthorized")
    ok &= chk(c, "Unauthenticated" in logs2, "错误组口令（gRPC）被拒：Unauthenticated")
    ok &= chk(c, node_status(a, "win") == "pending", "节点 win 仍为“待上线”，未显示在线")
    s, nd = a.req("GET", "/admin/api/nodes")
    ok &= chk(c, not any(n.get("base_name") == "bad-grpc" for n in nd["nodes"]), "错误组口令的机器没有被建档")
    # unreachable address
    client("acc-unreach", ["-a", "http://acc-a12:9999/report", "-u", "win", "-p", "pp"])
    time.sleep(5)
    ok &= chk(c, node_status(a, "win") == "pending", "上报地址不可达时节点不显示在线")
    docker_rm("acc-bad1", "acc-bad2", "acc-unreach")
    # recovery: correct password, then network loss and restore
    client("acc-good", ["-a", "http://acc-a12:8080/report", "-u", "win", "-p", "pp"])
    ok &= chk(c, wait_until(lambda: node_status(a, "win") == "online", 20), "恢复正确口令后按原方式上报并上线")
    sh("docker", "network", "disconnect", NET, "acc-good")
    s, cfg = a.req("GET", "/admin/api/config")
    thr = cfg["effective"]["offline_threshold"]
    ok &= chk(c, wait_until(lambda: node_status(a, "win") == "offline", thr + 30, 2), f"断网超过阈值 {thr} 秒后显示离线")
    sh("docker", "network", "connect", NET, "acc-good")
    ok &= chk(c, wait_until(lambda: node_status(a, "win") == "online", 30, 1), "恢复网络后自动恢复上报（无需重启 Client）")
    docker_rm("acc-good")
    record("A13", "错误口令拒绝、地址不可达、恢复后上报", ok, c)


PRIVATE = re.compile(r"^(10\.|127\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.|0\.|203\.0\.113\.|192\.0\.2\.)")


def scrub(text):
    """Evidence must not carry the test machine's public IP or geo lookup results."""
    text = re.sub(r"\b\d{1,3}(?:\.\d{1,3}){3}\b", lambda m: m.group(0) if PRIVATE.match(m.group(0)) else "203.0.113.x", text)
    return re.sub(r'"(isp|city|region_name|country|org|as|query)":\s*"[^"]*"', r'"\1":"<masked>"', text)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--only", default="")
    args = ap.parse_args()
    only = set(filter(None, args.only.split(",")))
    run = lambda k: not only or k in only  # noqa: E731
    os.makedirs(EVID, exist_ok=True)
    sh("docker", "network", "create", NET, check=False)
    d = os.path.join(WORK, "main")
    write_config(d, BASE_CONFIG)
    start_new_server(d, extra_ports=("19395:9395",))
    try:
        if run("A03"):
            a03(d)
        if run("A04"):
            a04(d)
        if run("A05"):
            a05(d)
        if run("A06"):
            a06(d)
        if run("A08"):
            a08_a09_a10(d)
        if run("A07"):
            a07()
        if run("A12") or run("A13"):
            a = a12()
            if run("A13"):
                a13(a)
    finally:
        for n in ["acc-c-h1", "acc-c-g1", "acc-c-dupA", "acc-c-dupB", "acc-old", "acc-a12", "acc-a07", "acc-ro"]:
            docker_rm(n)
        version = sh("docker", "logs", SRV, check=False)
        srv_log = subprocess.run(["docker", "logs", SRV], capture_output=True, text=True).stderr
        with open(os.path.join(EVID, "server.log"), "w") as f:
            f.write(scrub(version + "\n" + srv_log))
        if not os.environ.get("KEEP"):
            docker_rm(SRV)
        out = {
            "time": time.strftime("%Y-%m-%d %H:%M:%S %z"),
            "server_version": next((l for l in (version + "\n" + srv_log).splitlines() if "stat_server v" in l), "").replace("✨", "").strip(),
            "results": RESULTS,
        }
        with open(os.path.join(EVID, "result.json"), "w") as f:
            json.dump(out, f, ensure_ascii=False, indent=2)
        with open(os.path.join(EVID, "run.log"), "w") as f:
            f.write("\n".join(LOG) + "\n")
        with open(os.path.join(EVID, "result.md"), "w") as f:
            f.write(f"# 自动验收结果\n\n运行时间：{out['time']}  \n服务端：`{out['server_version'].strip()}`\n\n")
            for r in RESULTS:
                f.write(f"## {r['id']} {r['title']} — {r['status']}\n\n")
                for x in r["details"]:
                    f.write(f"- {x}\n")
                f.write("\n")
    failed = [r["id"] for r in RESULTS if r["status"] != "通过"]
    print("FAILED: " + ", ".join(failed) if failed else "ALL PASSED")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
