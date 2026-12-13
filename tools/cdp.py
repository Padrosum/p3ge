#!/usr/bin/env python3
"""Başsız Chrome'u DevTools protokolüyle sürer (yalnız standart kütüphane).

Kullanım (betikten):
    from cdp import Browser
    with Browser(width=1280, height=720, mobile=False) as b:
        b.open("http://localhost:8080/?log=1")
        b.wait_for("window.pmg !== undefined")
        b.eval("pmg.startGame()")
        b.screenshot("out.png")
"""
import base64
import json
import os
import random
import socket
import struct
import subprocess
import shutil
import tempfile
import time
import urllib.request

CHROME = os.environ.get("CHROME", "google-chrome-stable")


class WS:
    def __init__(self, url):
        assert url.startswith("ws://")
        hostport, path = url[5:].split("/", 1)
        host, port = hostport.split(":")
        self.s = socket.create_connection((host, int(port)))
        self.s.settimeout(90)
        key = base64.b64encode(os.urandom(16)).decode()
        req = (f"GET /{path} HTTP/1.1\r\nHost: {hostport}\r\nUpgrade: websocket\r\n"
               f"Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n")
        self.s.sendall(req.encode())
        buf = b""
        while b"\r\n\r\n" not in buf:
            buf += self.s.recv(4096)
        self.rest = buf.split(b"\r\n\r\n", 1)[1]

    def _recv(self, n):
        while len(self.rest) < n:
            chunk = self.s.recv(1 << 20)
            if not chunk:
                raise ConnectionError("websocket kapandı")
            self.rest += chunk
        out, self.rest = self.rest[:n], self.rest[n:]
        return out

    def send(self, text):
        data = text.encode()
        hdr = bytearray([0x81])
        n = len(data)
        if n < 126:
            hdr.append(0x80 | n)
        elif n < 65536:
            hdr.append(0x80 | 126)
            hdr += struct.pack(">H", n)
        else:
            hdr.append(0x80 | 127)
            hdr += struct.pack(">Q", n)
        mask = os.urandom(4)
        hdr += mask
        self.s.sendall(bytes(hdr) + bytes(b ^ mask[i % 4] for i, b in enumerate(data)))

    def recv(self):
        msg = b""
        while True:
            b0, b1 = self._recv(2)
            n = b1 & 0x7F
            if n == 126:
                n = struct.unpack(">H", self._recv(2))[0]
            elif n == 127:
                n = struct.unpack(">Q", self._recv(8))[0]
            payload = self._recv(n)
            op = b0 & 0x0F
            if op == 9:  # ping
                continue
            msg += payload
            if b0 & 0x80:
                return msg.decode("utf-8", "replace")


class Browser:
    def __init__(self, width=1280, height=720, mobile=False, scale=1):
        self.port = random.randint(20000, 40000)
        self.prof = tempfile.mkdtemp(prefix="p3ge-chrome-")
        self.size = (width, height, mobile, scale)
        self.proc = subprocess.Popen(
            [CHROME, "--headless=new", "--no-sandbox", f"--remote-debugging-port={self.port}",
             f"--user-data-dir={self.prof}", "--use-angle=swiftshader", "--enable-unsafe-swiftshader",
             "--autoplay-policy=no-user-gesture-required", "--mute-audio",
             f"--window-size={width},{height}", "about:blank"],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        for _ in range(100):
            try:
                tabs = json.load(urllib.request.urlopen(f"http://127.0.0.1:{self.port}/json"))
                page = next(t for t in tabs if t["type"] == "page")
                break
            except Exception:
                time.sleep(0.1)
        self.ws = WS(page["webSocketDebuggerUrl"])
        self.id = 0
        self.call("Page.enable")
        self.call("Runtime.enable")
        self.call("Emulation.setDeviceMetricsOverride", width=width, height=height,
                  deviceScaleFactor=scale, mobile=mobile)
        if mobile:
            self.call("Emulation.setTouchEmulationEnabled", enabled=True, maxTouchPoints=5)
        self.console = []
        self.call("Page.bringToFront")
        # Açılıştaki about:blank yüklenmeden gezinmek, yeni sayfanın isteklerini
        # (fetch) ERR_ABORTED ile iptal ettiriyor; kısa bekle.
        time.sleep(3.5)

    def call(self, method, **params):
        self.id += 1
        my = self.id
        self.ws.send(json.dumps({"id": my, "method": method, "params": params}))
        while True:
            m = json.loads(self.ws.recv())
            if m.get("id") == my:
                if "error" in m:
                    raise RuntimeError(f"{method}: {m['error']}")
                return m.get("result", {})
            if m.get("method") == "Runtime.consoleAPICalled":
                args = " ".join(str(a.get("value", a.get("description", ""))) for a in m["params"]["args"])
                self.console.append(f"{m['params']['type']}: {args}")
            if m.get("method") == "Runtime.exceptionThrown":
                d = m["params"]["exceptionDetails"]
                self.console.append("EXCEPTION: " + d.get("exception", {}).get("description", d.get("text", "")))

    def open(self, url):
        self.call("Page.navigate", url=url)
        time.sleep(0.5)

    def eval(self, expr):
        r = self.call("Runtime.evaluate", expression=expr, returnByValue=True, awaitPromise=True)
        if "exceptionDetails" in r:
            raise RuntimeError(r["exceptionDetails"].get("exception", {}).get("description"))
        return r["result"].get("value")

    def wait_for(self, expr, timeout=60):
        t0 = time.time()
        while time.time() - t0 < timeout:
            try:
                if self.eval(f"!!({expr})"):
                    return True
            except RuntimeError:
                pass
            time.sleep(0.25)
        raise TimeoutError(f"{expr}\nkonsol: {self.console[-8:]}")

    def sleep(self, sec):
        """Bekler; bu arada konsol olaylarını toplar."""
        t0 = time.time()
        while time.time() - t0 < sec:
            self.eval("1")
            time.sleep(0.2)

    def screenshot(self, path):
        data = self.call("Page.captureScreenshot", format="png")["data"]
        with open(path, "wb") as f:
            f.write(base64.b64decode(data))
        return path

    def key(self, code, down=True):
        keys = {"ArrowUp": 38, "ArrowDown": 40, "ArrowLeft": 37, "ArrowRight": 39, "Enter": 13, "KeyR": 82, "Space": 32}
        self.call("Input.dispatchKeyEvent", type="keyDown" if down else "keyUp", code=code, key=code,
                  windowsVirtualKeyCode=keys.get(code, 0))

    def touch(self, kind, points):
        """kind: touchStart|touchMove|touchEnd; points: [(x, y, id)]"""
        self.call("Input.dispatchTouchEvent", type=kind,
                  touchPoints=[{"x": x, "y": y, "id": i} for x, y, i in points])

    def close(self):
        try:
            self.call("Browser.close")
        except Exception:
            pass
        self.proc.terminate()
        try:
            self.proc.wait(5)
        except subprocess.TimeoutExpired:
            self.proc.kill()
            self.proc.wait(5)
        # Geçici profili sil (her biri ~200 MB; /tmp dolmasın)
        shutil.rmtree(self.prof, ignore_errors=True)

    def __enter__(self):
        return self

    def __exit__(self, *a):
        self.close()
