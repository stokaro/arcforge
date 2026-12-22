"""Serve byte ranges of one image. Wait before the ranges of some files."""
import http.server, json, os, re, socketserver, sys, threading, time
IMAGE, LOG, RULES = sys.argv[1:4]
start = time.monotonic(); lock = threading.Lock()
class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def do_HEAD(self): self.answer(False)
    def do_GET(self): self.answer(True)
    def answer(self, body):
        size = os.path.getsize(IMAGE); first, last = 0, size - 1
        m = re.fullmatch(r"bytes=(\d*)-(\d*)", self.headers.get("Range", ""))
        if m:
            if m[1]: first, last = int(m[1]), min(int(m[2] or last), last)
            else: first = max(0, size - int(m[2]))
        came = time.monotonic() - start
        wait = 0
        if body:
            for low, high, seconds in json.load(open(RULES)):
                if first < high and last >= low: wait = max(wait, seconds)
        time.sleep(wait)
        note = f"{came:.2f} {self.command} {first} {last - first + 1} waited={wait} from={self.client_address[1]}"
        try:
            self.send_response(206 if m else 200)
            if m: self.send_header("Content-Range", f"bytes {first}-{last}/{size}")
            self.send_header("Accept-Ranges", "bytes"); self.send_header("Content-Length", str(last - first + 1)); self.end_headers()
            if body:
                with open(IMAGE, "rb") as f:
                    f.seek(first); left = last - first + 1
                    while left:
                        part = f.read(min(left, 1 << 20)); self.wfile.write(part); left -= len(part)
        except OSError as error: note += f" {error}"
        with lock, open(LOG, "a") as log: log.write(note + "\n")
    def log_message(self, *a): pass
class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = daemon_threads = True
Server(("127.0.0.1", 8099), H).serve_forever()
