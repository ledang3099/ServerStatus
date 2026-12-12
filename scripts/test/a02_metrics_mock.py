# Test helper (A02): serve the real pages but answer stats.json with crafted samples.
# usage: python3 scripts/test/a02_metrics_mock.py http://127.0.0.1:<server port>  -> http://127.0.0.1:18201
# Serves the real server's pages, but answers /json/stats.json with crafted samples (A02).
import http.server, json, urllib.request, copy, sys, time
UP = sys.argv[1]
def samples():
    base = json.load(urllib.request.urlopen(UP + "/json/stats.json"))["servers"][0]
    def mk(alias, **kw):
        s = copy.deepcopy(base); s["alias"] = alias; s["name"] = alias; s.update(kw)
        for k, v in list(kw.items()):
            if v is None: s.pop(k)
        return s
    gb = 1024 * 1024
    return [
        mk("normal", cpu=23.0, memory_total=8 * gb, memory_used=int(8 * gb * 0.30), hdd_total=100 * 1024, hdd_used=40 * 1024),
        mk("missing", cpu=None, memory_total=0, memory_used=0, hdd_total=0, hdd_used=0, load_5=None),
        mk("zero", cpu=0.0, memory_total=8 * gb, memory_used=0, hdd_total=100 * 1024, hdd_used=0),
        mk("offline", online4=False, online6=False),
    ]
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path.split("?")[0].endswith("/json/stats.json"):
            body = json.dumps({"updated": int(time.time()), "servers": samples()}).encode(); ct = "application/json"
        else:
            r = urllib.request.urlopen(UP + self.path); body = r.read(); ct = r.headers.get("content-type", "")
        self.send_response(200); self.send_header("content-type", ct); self.send_header("content-length", str(len(body))); self.end_headers(); self.wfile.write(body)
    def log_message(self, *a): pass
http.server.ThreadingHTTPServer(("127.0.0.1", 18201), H).serve_forever()
