"""Serve one folder with byte ranges and count what is asked for."""
import http.server, os, re, sys
ROOT, LOG = sys.argv[1], sys.argv[2]
class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def do_HEAD(self): self.answer(False)
    def do_GET(self): self.answer(True)
    def answer(self, body):
        path = os.path.join(ROOT, os.path.basename(self.path))
        if not os.path.isfile(path):
            self.send_response(404); self.send_header("Content-Length", "0"); self.end_headers(); return
        size = os.path.getsize(path); first, last = 0, size - 1
        m = re.fullmatch(r"bytes=(\d*)-(\d*)", self.headers.get("Range", ""))
        if m:
            if m[1]: first, last = int(m[1]), min(int(m[2] or last), last)
            else: first = max(0, size - int(m[2]))
            self.send_response(206); self.send_header("Content-Range", f"bytes {first}-{last}/{size}")
        else: self.send_response(200)
        self.send_header("Accept-Ranges", "bytes"); self.send_header("Content-Length", str(last - first + 1)); self.end_headers()
        with open(LOG, "a") as log: log.write(f"{self.command} {first} {last - first + 1}\n")
        if body:
            with open(path, "rb") as f:
                f.seek(first); left = last - first + 1
                while left:
                    part = f.read(min(left, 1 << 20)); self.wfile.write(part); left -= len(part)
    def log_message(self, *a): pass
http.server.ThreadingHTTPServer(("127.0.0.1", 8099), H).serve_forever()
