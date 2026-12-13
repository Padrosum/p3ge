#!/usr/bin/env python3
"""P3GE başsız tarayıcı duman testi.

Örnek sahneyi (examples/drive/) geçici bir yerel HTTP sunucusuyla açar,
Chopper + ATV sürüşünü, otopilotu, kamerayı, prosedürel dokuları ve
mobilde otomatik yatay döndürmeyi doğrular. İş bitince sunucuyu kapatır.
"""
import functools
import http.server
import os
import sys
import threading

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from cdp import Browser  # noqa: E402
from serve import Handler, ROOT  # noqa: E402


def start_server():
    http.server.ThreadingHTTPServer.request_queue_size = 128
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Handler, directory=ROOT))
    port = srv.server_address[1]
    t = threading.Thread(target=srv.serve_forever, daemon=True)
    t.start()
    return srv, port


def assert_clean(console, label):
    bad = [m for m in console if m.startswith(("error:", "EXCEPTION:"))]
    if bad:
        raise AssertionError(f"[{label}] konsol hataları:\n" + "\n".join(bad))


def test_desktop(base):
    with Browser(1280, 720) as b:
        b.open(f"{base}/examples/drive/?auto=1&noao=1")
        b.wait_for("window.p3ge && window.p3ge.vehicle && document.getElementById('loading').classList.contains('done')")
        tex = b.eval("window.p3ge.texReady")
        assert tex is not None, "prosedürel dokular üretilmedi"

        res = b.eval("window.p3ge.simulate(25)")
        print("desktop chopper:", res)
        assert res["vehicle"] == "chopper"
        assert res["maxKmh"] >= 50, f"chopper hızlanmadı: {res}"
        assert res["idx"] != 0, f"chopper pistte ilerlemedi: {res}"

        # ATV geçişi ve sürüş
        b.eval("window.p3ge.switchVehicle('atv')")
        res2 = b.eval("window.p3ge.simulate(20)")
        print("desktop atv:", res2)
        assert res2["vehicle"] == "atv"
        assert res2["maxKmh"] >= 40, f"atv hızlanmadı: {res2}"

        # Serbest kamera ve vitrin kipi
        b.eval("window.p3ge.setCamMode('orbit'); window.p3ge.simulate(1)")
        mode = b.eval("window.p3ge.cam.mode")
        assert mode == "orbit"

        assert_clean(b.console, "desktop")


def test_mobile_portrait(base):
    with Browser(390, 844, mobile=True, scale=2) as b:
        b.open(f"{base}/examples/drive/?auto=1")
        b.wait_for("window.p3ge && window.p3ge.vehicle && document.getElementById('loading').classList.contains('done')")
        state = b.eval("""(() => ({
            rot: document.body.classList.contains('rot'),
            w: window.p3ge.app.view.w,
            h: window.p3ge.app.view.h,
            touchVisible: !document.querySelector('.p3-touch').hidden,
        }))()""")
        print("mobile portrait:", state)
        assert state["rot"] is True, f"dik telefonda yatay döndürme çalışmadı: {state}"
        assert state["w"] > state["h"], f"oyun düzlemi yatay değil: {state}"
        assert state["touchVisible"] is True, "dokunmatik kontroller gizli kaldı"

        res = b.eval("window.p3ge.simulate(10)")
        print("mobile sim:", res)
        assert res["maxKmh"] >= 40
        assert_clean(b.console, "mobile")


def main():
    srv, port = start_server()
    base = f"http://127.0.0.1:{port}"
    try:
        test_desktop(base)
        test_mobile_portrait(base)
        print("TÜM TESTLER GEÇTİ")
    finally:
        srv.shutdown()
        srv.server_close()


if __name__ == "__main__":
    main()
