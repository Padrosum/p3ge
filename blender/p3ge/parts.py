"""PMG ortak ayrıntılı parçalar: lastik, jant, fren diski, kaliper, ters
çatal, amortisör, sıralı dört / ikili motor bloğu, zincir.

Hepsi lib.Builder'a ekler; ölçüler metre, eksenler Blender (+Y ileri,
+Z yukarı, +X sağ). Tekerlek parçaları aks merkezinde (0,0,0) kurulur.
"""

import math

from mathutils import Matrix

from lib import V, ellipse, rrect

RIM_R = 0.2159  # 17 inç jant yarıçapı


# ---------------- Tekerlek ----------------
def tire(b, R, W, m, seg=48):
    """Spor lastik kesiti: yuvarlak sırt, şişkin yanak, topuk jantta."""
    H = R - RIM_R
    half = [(0.42, 0.00), (0.47, 0.10), (0.50, 0.30), (0.49, 0.52), (0.45, 0.72),
            (0.37, 0.87), (0.25, 0.96), (0.12, 0.995), (0.0, 1.0)]
    prof = [(x * W, RIM_R + h * H) for x, h in half]
    prof = prof + [(-x, r) for x, r in reversed(prof[:-1])]
    prof = prof + [(-0.40 * W, RIM_R - 0.01), (0.40 * W, RIM_R - 0.01), prof[0]]
    return b.lathe(prof, (0, 0, 0), m, seg=seg)


def rim(b, W, m, seg=48):
    """Jant gövdesi: iki dudak, iç namlu."""
    w = W * 0.5
    r = RIM_R
    prof = [(-w, r - 0.004), (-w, r + 0.014), (-w + 0.009, r + 0.016), (-w + 0.012, r - 0.004),
            (-w * 0.5, r - 0.022), (w * 0.5, r - 0.022), (w - 0.012, r - 0.004), (w - 0.009, r + 0.016),
            (w, r + 0.014), (w, r - 0.004), (w * 0.6, r - 0.032), (-w * 0.6, r - 0.032), (-w, r - 0.004)]
    return b.lathe(prof, (0, 0, 0), m, seg=seg)


def spokes(b, n, style, m, hub_r=0.055, x_off=0.0, twist=0.0, width=0.024, depth=0.016):
    """Döküm kollar. style: 'y' (ikiye ayrılan), 'blade' (tek, sivrilen),
    'twin' (yan yana ikili). twist: kolun rim'e doğru açısal kayması (rad)."""
    r_in, r_out = hub_r, RIM_R - 0.03
    sec = rrect(width, depth, r=0.005, n=2)

    def path(a0, a1, x0, x1, k=8):
        pts = []
        for i in range(k + 1):
            t = i / k
            a = a0 + (a1 - a0) * (t ** 1.3)
            r = r_in + (r_out - r_in) * t
            pts.append((x0 + (x1 - x0) * t, r * math.cos(a), r * math.sin(a)))
        return pts

    for i in range(n):
        a = 2 * math.pi * i / n
        if style == "y":
            for da in (-0.13, 0.13):
                b.sweep_sec(path(a, a + da + twist, x_off, x_off * 0.4), sec, m,
                            scl=lambda t: (1.0, 1.15 - 0.45 * t), up=(1, 0, 0))
        elif style == "twin":
            for da in (-0.07, 0.07):
                b.sweep_sec(path(a + da, a + da + twist, x_off, x_off * 0.4), sec, m,
                            scl=lambda t: (1.0, 0.85 - 0.2 * t), up=(1, 0, 0))
        else:
            b.sweep_sec(path(a, a + twist, x_off, x_off * 0.4), sec, m,
                        scl=lambda t: (1.0, 1.7 - 0.9 * t), up=(1, 0, 0))


def hub(b, W, m, r=0.055):
    w = W * 0.5
    prof = [(-w, 0.0), (-w, 0.022), (-w * 0.8, 0.03), (-w * 0.6, r), (w * 0.6, r), (w * 0.8, 0.03),
            (w, 0.022), (w, 0.0)]
    b.lathe(prof, (0, 0, 0), m, seg=24)


def disc(b, x, r_out, r_in, m_disc, m_carrier, m_hole, wave=0, holes=True, carrier_r=None):
    """Yüzer fren diski: dalgalı dış kenar, delikler, iç taşıyıcı ve
    perçinler. x: diskin aks boyunca konumu."""
    t = 0.0025
    rf = (lambda a, i: 1.0 + 0.018 * math.sin(wave * a) if i in (0, 1, 4, 5) else 1.0) if wave else None
    prof = [(x - t, r_in), (x - t, r_out), (x + t, r_out), (x + t, r_in), (x - t, r_in)]
    b.lathe(prof, (0, 0, 0), m_disc, seg=64 if wave else 48, rfun=rf)
    sgn = 1 if x >= 0 else -1
    if holes:
        rows = ((r_in + (r_out - r_in) * 0.32, 0.0), (r_in + (r_out - r_in) * 0.55, 0.5),
                (r_in + (r_out - r_in) * 0.78, 0.0))
        nh = 18
        for rr, off in rows:
            for k in range(nh):
                a = 2 * math.pi * (k + off) / nh
                c = V((x + sgn * (t + 0.0004), rr * math.cos(a), rr * math.sin(a)))
                b.cyl(c - V((sgn * 0.0003, 0, 0)), c + V((sgn * 0.0003, 0, 0)), 0.0042, m=m_hole, seg=6)
    cr = carrier_r if carrier_r else r_in * 0.62
    # taşıyıcı: göbekten diske 5-6 kol
    b.lathe([(x - 0.004, cr * 0.55), (x - 0.004, cr), (x + 0.004, cr), (x + 0.004, cr * 0.55),
             (x - 0.004, cr * 0.55)], (0, 0, 0), m_carrier, seg=24)
    arms = 6
    for k in range(arms):
        a = 2 * math.pi * (k + 0.5) / arms
        p0 = V((x, cr * 0.9 * math.cos(a), cr * 0.9 * math.sin(a)))
        p1 = V((x, (r_in + 0.004) * math.cos(a), (r_in + 0.004) * math.sin(a)))
        b.sweep_sec([p0, p1], rrect(0.007, 0.02, 0.003, 1), m_carrier, up=(1, 0, 0))
        b.cyl(p1 + V((-0.006, 0, 0)), p1 + V((0.006, 0, 0)), 0.007, m=m_carrier, seg=10)


def caliper(b, c, rot, m, m_dark, radial=True):
    """Dört pistonlu radyal kaliper; c diskin dış kenarının üstünde."""
    R3 = rot.to_3x3()
    b.rbox(c, (0.05, 0.11, 0.045), m, rot=rot, bevel=0.012, segs=3)
    b.rbox(c + R3 @ V((0, 0, 0.026)), (0.03, 0.085, 0.012), m, rot=rot, bevel=0.005, segs=2)
    for dy in (-0.052, 0.052):  # radyal bağlantı cıvataları
        p = c + R3 @ V((0, dy, 0.03))
        b.cyl(p, p + R3 @ V((0, 0, 0.02)), 0.008, m=m_dark, seg=8)


def usd_fork(b, top, bottom, axle, m_outer, m_inner, m_foot, m_cap, r_out=0.029, r_in=0.022,
             slide=0.5):
    """Ters çatal bacağı: üstte kalın dış boru, altta parlak iç boru, aks
    ayağı. top/bottom eğik eksen üzerinde (direksiyon kafası ve aks)."""
    top, axle = V(top), V(axle)
    d = (axle - top)
    L = d.length
    u = d.normalized()
    mid = top + u * (L * slide)
    b.cyl(top - u * 0.02, top + u * 0.004, r_out * 0.72, m=m_cap, seg=16)  # ön yük ayarı
    b.cyl(top, mid, r_out, m=m_outer, seg=24)
    b.cyl(mid - u * 0.01, mid + u * 0.012, r_out * 1.06, r_out * 0.98, m=m_outer, seg=24)  # toz keçesi
    b.cyl(mid, axle - u * 0.04, r_in, m=m_inner, seg=20)
    # Aks ayağı (döküm)
    b.cyl(axle - u * 0.07, axle + u * 0.02, r_in * 1.25, r_in * 1.4, m=m_foot, seg=16)
    b.rbox(axle - u * 0.01 + V((0, 0.0, 0)), (r_in * 2.4, 0.05, 0.06), m_foot, bevel=0.008)


def shock(b, p0, p1, m_spring, m_body, m_res=None, r=0.032):
    """Arka amortisör: gövde, yay, rezervuar."""
    p0, p1 = V(p0), V(p1)
    u = (p1 - p0).normalized()
    L = (p1 - p0).length
    b.cyl(p0, p0 + u * L * 0.6, 0.018, m=m_body, seg=14)
    b.cyl(p0 + u * L * 0.45, p1, 0.022, m=m_body, seg=14)
    b.helix(p0 + u * L * 0.12, p0 + u * L * 0.78, r, 0.006, 6.5, m_spring, seg=6, per_turn=14)
    for p in (p0, p1):
        b.cyl(p + V((-0.02, 0, 0)), p + V((0.02, 0, 0)), 0.014, m=m_body, seg=10)
    if m_res:
        rp = p1 + V((0.045, -0.02, -0.02))
        b.cyl(rp - u * 0.02, rp + u * 0.09, 0.019, m=m_res, seg=14)


def sprocket(b, x, r, m, teeth=42):
    t = 0.0035
    rf = lambda a, i: 1.0 if (math.sin(teeth * a) > -0.3) else 0.94  # noqa: E731
    prof = [(x - t, r * 0.55), (x - t, r), (x + t, r), (x + t, r * 0.55), (x - t, r * 0.55)]
    b.lathe(prof, (0, 0, 0), m, seg=teeth * 4, rfun=lambda a, i: rf(a, i) if i in (1, 2) else 1.0)


# ---------------- Motor bloğu ----------------
def inline4(b, eb, M, width=0.36, tilt=32, naked=False, twin=False, vee=False):
    """Sıralı dört (twin=True: paralel ikili; vee=True: V4). eb karter
    merkezi; M = {alu, dark, cover, black, chrome}."""
    alu, dark, cover, black = M["alu"], M["dark"], M["cover"], M["black"]
    w = width * (0.72 if twin else 1.0)
    # Karter + yağ karteri
    b.rbox(eb, (w * 0.95, 0.40, 0.24), alu, bevel=0.03, segs=3)
    b.rbox(eb + V((0, 0.03, -0.15)), (w * 0.78, 0.30, 0.09), dark, bevel=0.02, segs=2)
    for k in range(4):  # yağ karteri nervürleri
        b.rbox(eb + V((0, -0.08 + k * 0.06, -0.19)), (w * 0.7, 0.008, 0.02), dark, bevel=0.002, segs=1)
    # Sağ: debriyaj kapağı; sol: jeneratör kapağı
    xr = w * 0.475
    b.lathe([(xr - 0.01, 0.105), (xr + 0.012, 0.105), (xr + 0.03, 0.09), (xr + 0.036, 0.05),
             (xr + 0.037, 0.0)], eb + V((0, -0.06, 0.01)), cover, seg=36)
    b.lathe([(xr + 0.032, 0.03), (xr + 0.04, 0.03), (xr + 0.04, 0.0)], eb + V((0, -0.06, 0.01)), alu, seg=20)
    b.lathe([(-xr + 0.01, 0.09), (-xr - 0.02, 0.09), (-xr - 0.04, 0.07), (-xr - 0.048, 0.0)],
            eb + V((0, -0.03, 0.03)), cover, seg=36)
    # Ön dişli kapağı (sol, arka)
    b.rbox(eb + V((-xr - 0.005, -0.16, -0.01)), (0.03, 0.12, 0.10), black, bevel=0.012)
    # Silindir bloğu öne yatık
    R = Matrix.Rotation(math.radians(-tilt), 4, "X")
    R3 = R.to_3x3()
    cb = eb + V((0, 0.13, 0.17))
    if vee:
        for ang, dy in ((-40, 0.10), (32, -0.08)):
            Rv = Matrix.Rotation(math.radians(ang), 4, "X")
            c = eb + V((0, dy, 0.20))
            b.rbox(c, (w * 0.9, 0.15, 0.20), alu, rot=Rv, bevel=0.02, segs=2)
            b.rbox(c + (Rv.to_3x3() @ V((0, 0, 0.14))), (w * 0.92, 0.17, 0.08), black, rot=Rv, bevel=0.025, segs=3)
        return eb + V((0, 0.24, 0.30))
    b.rbox(cb, (w, 0.16, 0.22), alu, rot=R, bevel=0.015, segs=2)
    # Silindir kapağı + supap kapağı (nervürlü)
    hc = cb + R3 @ V((0, 0.0, 0.15))
    b.rbox(hc, (w * 1.02, 0.17, 0.09), alu, rot=R, bevel=0.02, segs=2)
    vc = cb + R3 @ V((0, -0.005, 0.215))
    b.rbox(vc, (w * 0.95, 0.15, 0.05), black if not naked else cover, rot=R, bevel=0.022, segs=3)
    ncyl = 2 if twin else 4
    for k in range(ncyl):
        x = (k - (ncyl - 1) / 2) * (w * 0.92 / ncyl)
        p = vc + R3 @ V((x, 0.0, 0.026))
        b.cyl(p, p + R3 @ V((0, 0, 0.012)), 0.013, m=dark, seg=10)  # buji başlığı
    # Silindir ön yüzü: soğutma kanalı izleri
    for k in range(5):
        p = cb + R3 @ V((0, 0.081, -0.08 + k * 0.04))
        b.rbox(p, (w * 0.9, 0.006, 0.012), alu, rot=R, bevel=0.002, segs=1)
    # Yağ filtresi (ön alt)
    b.lathe([(0.0, 0.0), (0.0, 0.034), (0.08, 0.034), (0.085, 0.02), (0.085, 0.0)],
            eb + V((0.06, 0.20, -0.08)), M.get("filter", black), seg=20, axis="Y",
            rot=Matrix.Rotation(math.radians(-50), 4, "X"))
    return cb + R3 @ V((0, 0.09, 0.15))  # egzoz çıkış çizgisi (kafanın önü)


def headers(b, start, n, spread, collector, m, r=0.019, drop=0.2, sub=3):
    """Kafanın önünden aşağı inen, toplayıcıda birleşen manifoldlar."""
    import lib
    for i in range(n):
        x = (i - (n - 1) / 2) * spread
        p = lib.smooth_path([start + V((x, 0, 0)), start + V((x * 0.95, 0.07, -0.10)),
                             start + V((x * 0.85, 0.075, -drop)), start + V((x * 0.6, 0.02, -drop - 0.12)),
                             (collector + start + V((x * 0.3, 0.0, -drop - 0.2))) / 2, collector], sub)
        b.sweep(p, r, m, seg=10)


def radiator(b, c, w, h, rot, m_frame, m_core, m_hose):
    b.rbox(c, (w, 0.045, h), m_frame, rot=rot, bevel=0.01, segs=2)
    R3 = rot.to_3x3()
    b.rbox(c + R3 @ V((0, 0.012, 0)), (w * 0.9, 0.03, h * 0.86), m_core, rot=rot, bevel=0.003, segs=1)
    for k in range(9):  # petek görünümü: ince yatay çizgiler
        z = -h * 0.4 + k * h * 0.1
        b.rbox(c + R3 @ V((0, 0.028, z)), (w * 0.88, 0.004, 0.004), m_frame, rot=rot, bevel=0.0, segs=1)


def chain(b, p_front, r_front, p_rear, r_rear, x, m):
    """Zincir: iki dişliyi saran ince bant (üst ve alt kol)."""
    pf, pr = V(p_front), V(p_rear)
    sec = rrect(0.012, 0.009, 0.002, 1)
    for s in (1, -1):
        a = pf + V((0, 0, s * r_front))
        c = pr + V((0, 0, s * r_rear))
        b.sweep_sec([V((x, a.y, a.z)), V((x, c.y, c.z))], sec, m, up=(1, 0, 0))
    for p, r, a0, a1 in ((pr, r_rear, 90, 270), (pf, r_front, -90, 90)):
        pts = [V((x, p.y + r * math.cos(math.radians(a)), p.z + r * math.sin(math.radians(a))))
               for a in range(a0, a1 + 1, 15)]
        b.sweep_sec(pts, sec, m, up=(1, 0, 0))
