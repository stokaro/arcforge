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
                if first < high and last >= low: wait = seconds
        kind = "plain"
        if isinstance(wait, str): kind, wait = wait.split(":"); wait = int(wait)
        note = f"{came:.2f} {self.command} {first} {last - first + 1} waited={wait} {kind} from={self.client_address[1]}"
        def held(step):
            end = time.monotonic() + wait
            while (left := end - time.monotonic()) > 0:
                time.sleep(min(10, left)); step()
        head = (f"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {first}-{last}/{size}\r\nAccept-Ranges: bytes\r\n").encode()
        send = lambda data: (self.wfile.write(data), self.wfile.flush())
        if kind in ("404", "500", "drop", "short"):
            with open(IMAGE, "rb") as f: f.seek(first); data = f.read(last - first + 1)
            try:
                if kind == "short": send(head + f"Content-Length: {len(data)}\r\n\r\n".encode() + data[:len(data) // 2])
                elif kind != "drop": send(f"HTTP/1.1 {kind} No\r\nContent-Length: 0\r\n\r\n".encode())
            except OSError as error: note += f" {error}"
            if kind in ("short", "drop"): self.close_connection = True
            with lock, open(LOG, "a") as log: log.write(note + "\n")
            return
        if kind != "plain":
            try:
                with open(IMAGE, "rb") as f: f.seek(first); data = f.read(last - first + 1)
                length = f"Content-Length: {len(data)}\r\n\r\n".encode()
                if kind == "headers": send(head + length); held(lambda: None); send(data)
                elif kind in ("100", "102", "103"): held(lambda: send(f"HTTP/1.1 {kind} Wait\r\n\r\n".encode())); send(head + length + data)
                elif kind == "pad": send(head); held(lambda: send(b"X-Wait: 1\r\n")); send(length + data)
                elif kind == "chunk":
                    send(head + b"Transfer-Encoding: chunked\r\n\r\n" + f"{len(data):x};a=".encode()); held(lambda: send(b"b")); send(b"\r\n" + data + b"\r\n0\r\n\r\n")
            except OSError as error: note += f" {error} after {time.monotonic() - start - came:.0f} s"; self.close_connection = True
            with lock, open(LOG, "a") as log: log.write(note + "\n")
            return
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
