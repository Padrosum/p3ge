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

        # Çarpışma mankeni: ragdoll + kan (otopilot pistte mankene çarpar)
        hit = b.eval("""(() => {
          const P = window.p3ge;
          P.spawnDummy(12);
          for (let i = 0; i < 40 && !P.dummies.at(-1).hit; i++) P.simulate(0.1);
          P.simulate(3);
          const d = P.dummies.at(-1);
          return { hit: d.hit, ragdoll: d.body.ragdoll, drops: P.blood.drops.items.length,
                   splats: P.blood.splats.items.length, pools: P.blood.pools.items.length,
                   head: +d.body.joint(0).y.toFixed(2) };
        })()""")
        print("manken:", hit)
        assert hit["hit"] and hit["ragdoll"], f"mankene çarpılmadı: {hit}"
        assert hit["splats"] > 0 and hit["pools"] > 0, f"kan yok: {hit}"

        # Radyo: üç istasyon, sonra kapanır
        names = b.eval("""(() => { const P = window.p3ge; const n = [];
          for (let i = 0; i < 4; i++) n.push(P.cycleRadio());
          return n; })()""")
        print("radyo:", names)
        assert names == ["Rock FM", "Soft FM", "Gece FM", None], names

        # Ara sahne oynatıcısı: kameralı, animasyonlu sahte GLB
        cut = b.eval("""(async () => {
          const THREE = await import("three");
          const { Cutscene } = await import("p3ge");
          const P = window.p3ge, app = P.app;
          const root = new THREE.Group();
          const cam = new THREE.PerspectiveCamera(30);
          cam.name = "CutCam";
          root.add(cam);
          const clip = new THREE.AnimationClip("Kam", 2, [
            new THREE.VectorKeyframeTrack("CutCam.position", [0, 2], [0, 2, 10, 0, 2, 4])]);
          const lines = [];
          let ended = false;
          const c = new Cutscene({ scene: app.scene, camera: app.camera,
            load: async () => ({ scene: root, animations: [clip] }) });
          const fov0 = app.camera.fov;
          await c.play({ url: "x", lines: [[0, "A", "bir"], [1, "B", "iki"]],
            place: (r) => r.position.set(5, 0, 0), onLine: (w, t) => lines.push(t), onEnd: () => { ended = true; } });
          const during = { fov: app.camera.fov, z: +app.camera.position.z.toFixed(2) };
          for (let i = 0; i < 40; i++) c.update(0.1);
          return { during, lines, ended, active: c.active, fovBack: app.camera.fov === fov0 };
        })()""")
        print("ara sahne:", cut)
        assert cut["during"]["fov"] == 30 and cut["lines"] == ["bir", "iki"], cut
        assert cut["ended"] and not cut["active"] and cut["fovBack"], cut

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
