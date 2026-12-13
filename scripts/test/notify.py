#!/usr/bin/env python3
"""
Notifications end to end: configuration checks, the admin "send test message" button, and the
three events (resource alert, node offline, node back online) delivered to Telegram and a webhook.

A mock of the Telegram Bot API and a webhook receiver run on this machine; the server uses them
through `tgbot.api_url` and a webhook receiver URL. A real Client (default group, one-click flow)
produces the events. Binaries: volume ssr-target-dev (scripts/build/dev.sh).

Usage: python3 -I scripts/test/notify.py      Evidence: docs/evidence/notify/
"""
import http.server
import json
import os
import re
import subprocess
import sys
import threading
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import acceptance as A  # noqa: E402

ROOT = A.ROOT
EVID = os.path.join(ROOT, "docs", "evidence", "notify")
os.makedirs(EVID, exist_ok=True)
SRV, CLI, PORT, MOCK = "nt-srv", "nt-cli", 18700, 18701
B = "/t/aarch64-unknown-linux-musl/release"
TOKEN = "123456:TEST-token-for-mock"
MSGS = []  # (time, channel, text)
LOCK = threading.Lock()
res = []
out = open(os.path.join(EVID, "run.log"), "w")


def log(m):
    line = f"[{time.strftime('%H:%M:%S')}] {m}"
    print(line, flush=True)
    out.write(line + "\n")
    out.flush()


class Mock(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def reply(self, code, obj):
        b = json.dumps(obj).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(b)))
        self.end_headers()
        self.wfile.write(b)

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length") or 0)).decode("utf-8", "replace")
        m = re.fullmatch(r"/tg/bot(.+)/sendMessage", self.path)
        if m:
            if m.group(1) != TOKEN:
                return self.reply(401, {"ok": False, "error_code": 401, "description": "Unauthorized"})
            d = json.loads(body)
            if d.get("chat_id") != "10001":
                return self.reply(400, {"ok": False, "error_code": 400, "description": "Bad Request: chat not found"})
            with LOCK:
                MSGS.append((time.time(), "telegram", d["text"]))
            return self.reply(200, {"ok": True, "result": {"message_id": len(MSGS)}})
        if self.path == "/hook":
            with LOCK:
                MSGS.append((time.time(), "webhook", body))
            return self.reply(200, {"received": True})
        self.reply(404, {})


def wait_msg(channel, pred, since, timeout):
    t = time.time() + timeout
    while time.time() < t:
        with LOCK:
            for ts, ch, text in MSGS:
                if ts >= since and ch == channel and pred(text):
                    return ts, text
        time.sleep(0.5)
    return None, None


def sh(cmd, check=True):
    r = subprocess.run(cmd, shell=True, capture_output=True, text=True)
    if check and r.returncode:
        raise RuntimeError(f"{cmd}: {r.stdout}{r.stderr}")
    return r.stdout.strip()


def running():
    return sh(f"docker inspect -f '{{{{.State.Status}}}}' {SRV}", check=False) == "running"


def main():
    srv = http.server.ThreadingHTTPServer(("0.0.0.0", MOCK), Mock)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    for c in (SRV, CLI):
        sh(f"docker rm -f {c}", check=False)
    # the builder image has CA certificates (HTTP notifiers need them, see docs §2)
    sh(f"docker run -d --name {SRV} --network ssr-net --add-host host.docker.internal:host-gateway -p 127.0.0.1:{PORT}:8080 "
       f"-v {ROOT}:/src:ro -v ssr-target-dev:/t:ro --entrypoint sh ssr-builder -c "
       f"'mkdir /d; cp /src/config.toml /d/; cd /d; RUST_LOG=info exec {B}/stat_server -c /d/config.toml'")
    A.wait_until(lambda: A.Http(f"http://127.0.0.1:{PORT}").req("GET", "/json/stats.json", raw=True)[0] == 200, 30, 1)
    log("服务端：" + sh(f"docker exec {SRV} {B}/stat_server --version"))
    pw = sh(f"docker exec {SRV} sed -n 's/^初始密码: //p' /d/admin_initial_password.txt")
    h = A.Http(f"http://127.0.0.1:{PORT}")
    h.login(pw=pw)

    def save(sets, arrays=()):
        s, c = h.req("GET", "/admin/api/config")
        return h.req("POST", "/admin/api/config", {"version": c["version"], "set": [{"path": p, "value": v} for p, v in sets],
                                                   "arrays": [{"path": p, "items": i} for p, i in arrays]})

    mock = "http://host.docker.internal:%d" % MOCK
    tpl1 = ('{% if host.memory_total and host.memory_used / host.memory_total > 0.01 %}'
            '<pre>😲 {{host.alias}} 内存使用率 {{ (100 * host.memory_used / host.memory_total) | round }}% 超过 1%</pre>{% endif %}')
    hook = [{"enabled": True, "url": mock + "/hook", "headers": {"content-type": "application/json"}, "timeout": 5,
             "script": '[true, #{event: event, name: host.name, alias: host.alias, memory_used: host.memory_used, at: now_str()}]'}]

    # ------------------------------------------------------------ 1. bad settings are rejected
    log("== 1. 填错的通知配置在保存时被拒绝，服务端不受影响")
    cases = [
        ("Telegram 模板语法错误", [(["tgbot", "enabled"], True), (["tgbot", "bot_token"], TOKEN), (["tgbot", "chat_id"], "10001"),
                                (["tgbot", "custom_tpl"], "{% if host.cpu > %}x{% endif %}")], [], "tgbot.custom_tpl"),
        ("Telegram 未填 Token", [(["tgbot", "enabled"], True), (["tgbot", "bot_token"], ""), (["tgbot", "chat_id"], "10001")], [], "tgbot.bot_token"),
        ("Webhook 脚本语法错误", [(["webhook", "enabled"], True)], [(["webhook", "receiver"], [dict(hook[0], script="let x = ;")])], "webhook.receiver[0].script"),
        ("邮件收件人格式错误", [(["email", "enabled"], True), (["email", "server"], "smtp.example.com"),
                          (["email", "username"], "bot@example.com"), (["email", "to"], "not-an-address")], [], "email.to"),
        ("事件日志模板语法错误", [(["log", "enabled"], True), (["log", "log_dir"], "/d/logs"), (["log", "tpl"], "{{ host.name ")], [], "log.tpl"),
    ]
    for name, sets, arrays, field in cases:
        s, r = save(sets, arrays)
        fields = [e.get("field") for e in (r.get("errors") or [])] if isinstance(r, dict) else []
        msg = "; ".join(e.get("message", "") for e in (r.get("errors") or [])) if isinstance(r, dict) else str(r)
        log(f"  {name}: HTTP {s} {fields} {msg}")
        A.chk(res, s == 422 and field in fields and running(), f"{name} → 拒绝保存（{field}），服务端继续运行")

    # ------------------------------------------------------------ 2. test button
    log("== 2. 后台「发送测试消息」")
    s, r = h.req("POST", "/admin/api/notify/test", {"kind": "tgbot"})
    log(f"  未启用时：HTTP {s} {r.get('message')}")
    A.chk(res, s == 409, "通道未启用时提示先启用并保存")
    s, r = save([(["tgbot", "enabled"], True), (["tgbot", "bot_token"], TOKEN), (["tgbot", "chat_id"], "10002"),
                 (["tgbot", "api_url"], mock + "/tg"),
                 (["tgbot", "custom_tpl"], tpl1), (["alert_duration"], 60), (["alert_repeat"], 0),
                 (["webhook", "enabled"], True)], [(["webhook", "receiver"], hook)])
    A.chk(res, s == 200, "启用 Telegram（api_url 指向模拟 Bot API，资源告警阈值设为内存 >1%，持续 60 秒）与 Webhook，保存成功")
    s, r = h.req("POST", "/admin/api/notify/test", {"kind": "tgbot"})
    log(f"  Chat ID 错误：HTTP {s} {r.get('message')}")
    A.chk(res, s == 502 and "chat not found" in r.get("message", ""), "Chat ID 错误时显示 Telegram 的原始错误（chat not found）")
    save([(["tgbot", "chat_id"], "10001")])
    t0 = time.time()
    s, r = h.req("POST", "/admin/api/notify/test", {"kind": "tgbot"})
    log(f"  正确配置：HTTP {s} {r}")
    _, text = wait_msg("telegram", lambda t: "测试消息" in t, t0, 5)
    log(f"  模拟 Bot API 收到：{text!r}")
    A.chk(res, s == 200 and r.get("ok") and text and "测试节点" in text, "测试消息送达 Telegram，内容为上线模板渲染的“测试节点”")
    t0 = time.time()
    s, r = h.req("POST", "/admin/api/notify/test", {"kind": "webhook"})
    _, body = wait_msg("webhook", lambda t: "NodeUp" in t, t0, 5)
    log(f"  Webhook：HTTP {s} {r.get('detail') or r.get('message')} 收到 {body}")
    A.chk(res, s == 200 and body and json.loads(body)["name"] == "test-node", "Webhook 测试：运行接收器脚本（NodeUp 事件）并 POST 其 JSON")
    save([(["tgbot", "bot_token"], "999:wrong")])
    s, r = h.req("POST", "/admin/api/notify/test", {"kind": "tgbot"})
    log(f"  Token 错误：HTTP {s} {r.get('message')}")
    A.chk(res, s == 502 and "Unauthorized" in r.get("message", "") and "999:wrong" not in r.get("message", ""),
          "Token 错误时显示 Unauthorized，错误信息中不含 Token")
    save([(["tgbot", "bot_token"], TOKEN)])

    # ------------------------------------------------------------ 3. events from a real Client
    log("== 3. 真实 Client 产生的事件（默认组）")
    key = sh(f"docker exec {SRV} grep -o 'gid = \"default\", password = \"[0-9a-f]*\"' /d/config.toml").split('"')[3]
    sh(f"docker run -d --name {CLI} --network ssr-net -v ssr-target-dev:/t:ro -w /root debian:trixie "
       f"{B}/stat_client -a http://{SRV}:8080/report -g default -p {key} --alias notify-node --disable-ping")
    t0 = time.time()
    ts, text = wait_msg("telegram", lambda t: "内存使用率" in t, t0, 150)
    delay = (ts or 0) - t0
    log(f"  资源告警（Client 启动后 {delay:.0f} 秒，alert_duration=60）：{text!r}")
    A.chk(res, bool(text) and "超过 1%" in text and "notify-node" in text, "资源超阈值 → Telegram 收到告警（含节点显示名与当前使用率）")
    A.chk(res, bool(text) and delay >= 60, "条件需连续满足 alert_duration（60 秒）才推送，不在首次检查时立即发送")
    ts2, body = wait_msg("webhook", lambda t: '"Custom"' in t, t0, 40)
    A.chk(res, bool(body), "资源超阈值 → Webhook 收到 Custom 事件")
    nid = json.loads(body)["name"] if body else ""
    log(f"  节点标识 {nid}")
    _, again = wait_msg("telegram", lambda t: "内存使用率" in t, (ts or t0) + 1, 100)
    _, hook_again = wait_msg("webhook", lambda t: '"Custom"' in t, (ts2 or t0) + 1, 1)
    log(f"  之后 100 秒内重复告警：Telegram {again!r}，Webhook {hook_again!r}")
    A.chk(res, not again and not hook_again, "条件持续满足时不再每 30 秒重复推送（alert_repeat=0：恢复前只发一次）")

    save([(["alert_repeat"], 60)])
    t1 = time.time()
    ts, again = wait_msg("telegram", lambda t: "内存使用率" in t, t1, 100)
    log(f"  设 alert_repeat=60 后 {(ts or t1) - t1:.0f} 秒再次提醒：{again!r}")
    A.chk(res, bool(again), "设置 alert_repeat=60 后，持续超阈值按该间隔重复提醒（保存即生效）")
    _, again2 = wait_msg("telegram", lambda t: "内存使用率" in t, (ts or t1) + 1, 45)
    A.chk(res, not again2, "重复提醒间隔内不重复发送")

    save([(["tgbot", "custom_tpl"], "{% if host.memory_total and host.memory_used / host.memory_total > 0.999 %}<pre>内存使用率高</pre>{% endif %}"),
          (["alert_repeat"], 0)])
    log("  阈值改为 99.9%（条件不再满足 → 视为恢复），等待 40 秒后改回 1%")
    time.sleep(40)
    save([(["tgbot", "custom_tpl"], tpl1)])
    t1 = time.time()
    ts, again = wait_msg("telegram", lambda t: "内存使用率" in t, t1, 130)
    log(f"  恢复后再次超阈值，{(ts or t1) - t1:.0f} 秒后告警：{again!r}")
    A.chk(res, bool(again) and ts - t1 >= 55, "恢复后再次超阈值会重新计时，满 alert_duration 后再次告警")

    # stop resource alerts so the next messages are only up/down; rename the node in the admin
    save([(["tgbot", "custom_tpl"], "")])
    s, r = h.req("GET", "/admin/api/nodes")
    s, r = h.req("POST", "/admin/api/node", {"id": nid, "display_name": "东京-01"})
    log(f"  后台把节点改名为「东京-01」：HTTP {s}")
    sh(f"docker stop -t 2 {CLI}")
    t0 = time.time()
    log("  已停止 Client，等待掉线通知（离线阈值 30 秒 + 通知间隔 30 秒）")
    ts, text = wait_msg("telegram", lambda t: "掉线" in t, t0, 120)
    log(f"  掉线（{(ts or t0) - t0:.0f} 秒）：{text!r}")
    A.chk(res, bool(text) and "东京-01" in text, "节点掉线 → Telegram 收到掉线通知，使用后台设置的显示名")
    _, body = wait_msg("webhook", lambda t: '"NodeDown"' in t, t0, 120)
    A.chk(res, bool(body), "节点掉线 → Webhook 收到 NodeDown")

    def listed():
        return any(x.get("name") == nid for x in A.public_json(f"http://127.0.0.1:{PORT}")["servers"])
    A.wait_until(lambda: not listed(), 90, 2)
    log(f"  动态节点已被 group_gc 从状态页移除：{not listed()}")
    A.chk(res, not listed(), "掉线通知发出后，动态节点按 group_gc 从状态页移除")
    sh(f"docker start {CLI}")
    t0 = time.time()
    ts, text = wait_msg("telegram", lambda t: "上线" in t and "测试" not in t, t0, 60)
    log(f"  恢复上线（{(ts or t0) - t0:.0f} 秒）：{text!r}")
    A.chk(res, bool(text) and "东京-01" in text, "同一节点重新上报 → Telegram 收到恢复上线通知（节点记录已被清理的情况）")
    _, body = wait_msg("webhook", lambda t: '"NodeUp"' in t and nid in t, t0, 60)
    A.chk(res, bool(body), "同一节点重新上报 → Webhook 收到 NodeUp")

    logs = sh(f"docker logs {SRV} 2>&1", check=False)
    A.chk(res, TOKEN not in logs and "999:wrong" not in logs, "服务端日志中不含 Bot Token")
    A.chk(res, running() and sh(f"docker inspect -f '{{{{.RestartCount}}}}' {SRV}") == "0", "服务端全程未退出")
    with open(os.path.join(EVID, "messages.json"), "w") as f:
        json.dump([{"t": time.strftime("%H:%M:%S", time.localtime(t)), "channel": c, "text": x} for t, c, x in MSGS],
                  f, ensure_ascii=False, indent=1)
    with open(os.path.join(EVID, "server.log"), "w") as f:
        f.write(A.scrub("\n".join(l for l in logs.splitlines() if "notif" in l or "tgbot" in l or "webhook" in l)).replace(key, "******"))
    for c in (SRV, CLI):
        sh(f"docker rm -f {c}", check=False)
    for x in res:
        log("  " + x)
    ok = all(x.startswith("✔") for x in res)
    log("通知测试 " + ("通过" if ok else "失败"))
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
