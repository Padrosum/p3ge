#!/usr/bin/env python3
"""P3GE geliştirme sunucusu: depo kökünü (örnek: http://localhost:8080/examples/drive/) sunar.

  python3 tools/serve.py            # http://localhost:8080 (yalnız bu bilgisayar)
  python3 tools/serve.py --lan      # aynı ağdaki telefondan: http://<ip>:8080

?log=1 ile açılan sayfa hatalarını ve durum raporlarını POST /log ile
buraya yollar; satırlar terminale ve tools/log.txt'ye yazılır.
"""
import http.server
import os
import socket
import sys
from functools import partial

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LOG = os.path.join(os.path.dirname(os.path.abspath(__file__)), "log.txt")


class Handler(http.server.SimpleHTTPRequestHandler):
    extensions_map = {**http.server.SimpleHTTPRequestHandler.extensions_map,
                      ".js": "text/javascript", ".glb": "model/gltf-binary",
                      ".wasm": "application/wasm", ".wgsl": "text/plain; charset=utf-8",
                      ".webmanifest": "application/manifest+json"}

    def end_headers(self):
        self.send_header("Cache-Control", "no-store")
        super().end_headers()

    def do_POST(self):
        if self.path != "/log":
            self.send_error(404)
            return
        n = int(self.headers.get("Content-Length", 0))
        line = self.rfile.read(min(n, 20000)).decode("utf-8", "replace")
        print("[sayfa]", line, flush=True)
        with open(LOG, "a") as f:
            f.write(line + "\n")
        self.send_response(204)
        self.end_headers()

    def log_message(self, fmt, *args):
        if "--quiet" not in sys.argv:
            super().log_message(fmt, *args)


if __name__ == "__main__":
    lan = "--lan" in sys.argv
    host = "0.0.0.0" if lan else "127.0.0.1"
    port = 8080
    if "--port" in sys.argv:
        port = int(sys.argv[sys.argv.index("--port") + 1])
    http.server.ThreadingHTTPServer.request_queue_size = 128  # tarayıcı onlarca dosyayı aynı anda ister
    srv = http.server.ThreadingHTTPServer((host, port), partial(Handler, directory=ROOT))
    if lan:
        s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        try:
            s.connect(("10.255.255.255", 1))
            ip = s.getsockname()[0]
        except OSError:
            ip = "<bilgisayar-ip>"
        print(f"Telefondan aç: http://{ip}:{port}/examples/drive/", flush=True)
    else:
        print(f"http://localhost:{port}/examples/drive/", flush=True)
    srv.serve_forever()
