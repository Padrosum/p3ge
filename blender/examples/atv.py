"""P3GE örnek ATV (dört tekerlekli arazi aracı): araç + sürücü + animasyonlar -> atv.glb

Hiyerarşi (oyun kodu adlarla bulur):

  PMG_ATV (kök, yerde, dingil mesafesinin ortası)
  ├─ Body            şasi, plastikler, bagaj demirleri, motor, egzoz, sele, basamaklar
  │  ├─ Taillight    stop lambası (boş)
  │  └─ Exhaust_1/2  egzoz ucu (boş; duman/alev için, ikisi aynı uç)
  ├─ Wheel_Rear      arka aks: iki tekerlek + aks tek parça; yerel X etrafında döner
  ├─ Knuckle_L/R     ön aks taşıyıcıları (boş): yerel Y etrafında döner (direksiyon)
  │  └─ Wheel_FL/FR  ön tekerlekler; yerel X etrafında döner
  ├─ Steer           direksiyon mili + gidon; yerel Z = mil ekseni. Pozitif = sola
  │  ├─ Grip_L/R     elcikler (boş)
  │  └─ Headlight    gidon farı (boş)
  ├─ Rider_Armature  sürücü iskeleti (blender/rider.py)
  ├─ Seat, Peg_L/R   sele ve basamak noktaları (boş)

userData: quad=1, track_front/rear (tekerlek merkezleri arası), wheelbase,
wheel_radius_front/rear, steer_max_deg.
"""

import math
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "p3ge"))

import bmesh  # noqa: E402
import bpy  # noqa: E402
from mathutils import Matrix  # noqa: E402

import lib  # noqa: E402
from lib import V, Builder, empty, look, mat  # noqa: E402
from rider import build_rider, rider_mats  # noqa: E402

lib.reset()

# --- Malzemeler ---
PAINT = mat("Paint_ATV", (0.62, 0.38, 0.015), metal=0.1, rough=0.35, coat=0.5)  # hardal sarısı plastik
BLACKP = mat("Plastic_Black", (0.02, 0.02, 0.022), rough=0.55)
FRAME = mat("Frame_Black", (0.015, 0.015, 0.017), metal=0.5, rough=0.35)
STEEL = mat("Steel_Dark", (0.12, 0.12, 0.13), metal=0.9, rough=0.4)
CHROME = mat("Chrome", (0.9, 0.9, 0.92), metal=1.0, rough=0.1)
ALU = mat("Engine_Alu", (0.5, 0.5, 0.52), metal=0.9, rough=0.32)
RUBBER = mat("Rubber", (0.025, 0.025, 0.025), rough=0.92)
RIM = mat("Rim_Gunmetal", (0.08, 0.085, 0.09), metal=0.8, rough=0.3)
SEAT = mat("Seat_Black", (0.025, 0.022, 0.02), rough=0.7)
HEADLAMP = mat("Lamp_Head", (1, 0.96, 0.85), emit=(1, 0.93, 0.78), strength=6)
TAILLAMP = mat("Lamp_Tail", (0.5, 0.0, 0.0), emit=(1, 0.05, 0.02), strength=4)
DECAL = mat("Decal_Black", (0.01, 0.01, 0.01), rough=0.4)

# --- Ölçüler (metre; Blender +Y ileri, +Z yukarı, +X sağ) ---
RF, RR = 0.29, 0.31  # tekerlek yarıçapları
FA = V((0, 0.62, RF))  # ön aks
RA = V((0, -0.62, RR))  # arka aks
TF, TR = 0.46, 0.47  # yarım iz genişliği (tekerlek merkezi)
WF, WR = 0.2, 0.24  # lastik genişliği
RAKE = math.radians(18)
UP = V((0, -math.sin(RAKE), math.cos(RAKE)))  # direksiyon mili ekseni
HB = V((0, 0.42, 0.66))  # mil alt yatağı (pivot)
STEER_M = Matrix.Translation(HB) @ Matrix.Rotation(RAKE, 4, "X")

root = empty("PMG_ATV", size=0.5)


# ============ Tekerlek ============
def atv_wheel(b, c, R, W, side):
    """Balon lastik (tırnaklı) + çelik jant. side: +1 sağ, -1 sol (jant yüzü dışa)."""
    rz = R * 0.34  # lastik yanak yüksekliği
    b.torus(c, R - rz, W / 2, rz, RUBBER, seg=32, mseg=12)
    # Tırnaklar: iki sıra V deseni
    for i in range(22):
        a = 2 * math.pi * (i + 0.5) / 22
        for sx in (-1, 1):
            rot = Matrix.Rotation(a, 4, "X") @ Matrix.Rotation(sx * 0.45, 4, "Z")
            p = Matrix.Rotation(a, 4, "X") @ V((sx * W * 0.22, 0, R - 0.004))
            b.box(V(c) + p, (W * 0.34, 0.035, 0.022), RUBBER, rot=rot)
    # Jant: içe göçük disk + göbek + bijon
    rim_r = R - rz * 1.6
    b.cyl(V(c) + V((-W * 0.36, 0, 0)), V(c) + V((W * 0.36, 0, 0)), rim_r, m=RIM, seg=20)
    face = V(c) + V((side * W * 0.37, 0, 0))
    b.cyl(face - V((side * 0.02, 0, 0)), face + V((side * 0.012, 0, 0)), rim_r * 0.55, m=STEEL, seg=16)
    for k in range(4):
        a = 2 * math.pi * k / 4 + 0.4
        q = face + V((side * 0.015, math.cos(a) * rim_r * 0.33, math.sin(a) * rim_r * 0.33))
        b.cyl(q, q + V((side * 0.015, 0, 0)), 0.012, m=CHROME, seg=6)
    b.cyl(face, face + V((side * 0.03, 0, 0)), 0.035, m=CHROME, seg=10)


def built_wheel(name, c, R, W, side, parent):
    b = Builder()
    atv_wheel(b, (0, 0, 0), R, W, side)
    bmesh.ops.transform(b.bm, matrix=Matrix.Translation(c), verts=list(b.bm.verts))
    return b.build(name, pivot=Matrix.Translation(c), parent=parent)


# ============ Gövde ============
body = Builder()
# Ana şasi: iki alt kiriş, iki üst kiriş, ön ve arka bağlantılar
for sx in (-1, 1):
    x = sx * 0.17
    body.sweep(lib.smooth_path([(x, 0.78, 0.36), (x, 0.4, 0.27), (x, -0.35, 0.27), (x, -0.72, 0.4)], 3), 0.022, FRAME)
    body.sweep(lib.smooth_path([(x * 0.8, 0.72, 0.62), (x * 0.9, 0.35, 0.74), (x, -0.3, 0.76), (x, -0.8, 0.7)], 3), 0.02, FRAME)
    body.sweep([(x, 0.4, 0.27), (x * 0.9, 0.38, 0.72)], 0.018, FRAME)
    body.sweep([(x, -0.35, 0.27), (x, -0.32, 0.76)], 0.018, FRAME)
# Ön tampon
bump = lib.smooth_path([(-0.3, 0.96, 0.32), (-0.28, 1.06, 0.4), (0, 1.09, 0.42), (0.28, 1.06, 0.4), (0.3, 0.96, 0.32)], 3)
body.sweep(bump, 0.022, FRAME)
body.sweep([(-0.24, 1.06, 0.4), (-0.24, 1.04, 0.6)], 0.018, FRAME)
body.sweep([(0.24, 1.06, 0.4), (0.24, 1.04, 0.6)], 0.018, FRAME)
body.sweep([(-0.24, 1.04, 0.6), (0.24, 1.04, 0.6)], 0.018, FRAME)

# Ön salıncaklar (A kolu): şasiden aks taşıyıcıya
for sx in (-1, 1):
    k = V((sx * (TF - WF / 2 - 0.05), FA.y, FA.z))
    for dz, r in ((-0.06, 0.016), (0.07, 0.014)):
        for dy in (-0.09, 0.09):
            body.sweep([V((sx * 0.17, FA.y + dy, FA.z + dz)), k + V((0, 0, dz))], r, FRAME)
    # amortisör
    body.sweep([V((sx * 0.22, FA.y - 0.02, 0.68)), k + V((-sx * 0.06, 0, 0.06))], 0.025, PAINT)
    body.helix(V((sx * 0.22, FA.y - 0.02, 0.66)), k + V((-sx * 0.06, 0, 0.1)), 0.04, 0.006, 6, CHROME)
# Arka salıncak + amortisör
for sx in (-1, 1):
    body.sweep([V((sx * 0.15, -0.2, 0.3)), V((sx * 0.15, RA.y, RA.z))], 0.026, FRAME)
body.sweep([V((0, -0.32, 0.72)), V((0.05, -0.5, 0.36))], 0.03, PAINT)
body.helix(V((0, -0.33, 0.68)), V((0.05, -0.49, 0.4)), 0.045, 0.007, 7, CHROME)

# Plastikler: ön ve arka güverte + tekerlek kemerleri
for yc, w, ln, z, tilt in ((0.6, 1.02, 0.62, 0.7, -8), (-0.6, 1.06, 0.66, 0.74, 6)):
    body.rbox((0, yc, z), (w, ln, 0.06), PAINT, rot=Matrix.Rotation(math.radians(tilt), 4, "X"), bevel=0.025, segs=3)
for sx in (-1, 1):
    body.band(FA + V((sx * TF, 0, 0)), RF + 0.07, 10, 170, WF + 0.1, 0.012, PAINT, n=18)
    body.band(RA + V((sx * TR, 0, 0)), RR + 0.07, 10, 170, WR + 0.1, 0.012, PAINT, n=18)
    # çamurluk kenar şeridi (siyah)
    body.band(FA + V((sx * (TF + (WF + 0.1) / 2 - 0.01), 0, 0)), RF + 0.07, 10, 170, 0.02, 0.016, BLACKP, n=18)
    body.band(RA + V((sx * (TR + (WR + 0.1) / 2 - 0.01), 0, 0)), RR + 0.07, 10, 170, 0.02, 0.016, BLACKP, n=18)
    # yan panel ve numara alanı
    body.rbox((sx * 0.2, 0.05, 0.62), (0.03, 0.5, 0.22), PAINT, bevel=0.012)
    body.rbox((sx * 0.218, 0.05, 0.62), (0.008, 0.28, 0.1), DECAL, bevel=0.003)
# Burun: farlar ve ızgara
body.rbox((0, 0.93, 0.6), (0.62, 0.2, 0.2), PAINT, rot=Matrix.Rotation(math.radians(-20), 4, "X"), bevel=0.03, segs=3)
body.rbox((0, 1.02, 0.55), (0.32, 0.03, 0.1), BLACKP, bevel=0.01)
for sx in (-1, 1):
    body.rbox((sx * 0.2, 1.015, 0.62), (0.14, 0.03, 0.06), HEADLAMP, rot=Matrix.Rotation(math.radians(-20), 4, "X"), bevel=0.01)
# Bagaj demirleri (ön ve arka)
for yc, ln, w, z in ((0.6, 0.5, 0.84, 0.76), (-0.62, 0.52, 0.86, 0.8)):
    y0, y1 = yc - ln / 2, yc + ln / 2
    ring = [(-w / 2, y0, z), (-w / 2, y1, z), (w / 2, y1, z), (w / 2, y0, z), (-w / 2, y0, z)]
    body.sweep(ring, 0.014, STEEL, caps=False)
    for k in range(1, 5):
        x = -w / 2 + w * k / 5
        body.sweep([(x, y0, z), (x, y1, z)], 0.009, STEEL)
    for sx in (-1, 1):
        for yy in (y0 + 0.04, y1 - 0.04):
            body.sweep([(sx * w / 2, yy, z), (sx * w * 0.4, yy, z - 0.06)], 0.012, STEEL)

# Depo kapağı ve sele
body.rbox((0, 0.22, 0.83), (0.36, 0.36, 0.18), PAINT, bevel=0.05, segs=3)
body.cyl((0, 0.26, 0.92), (0, 0.26, 0.94), 0.04, m=BLACKP, seg=14)
seat_rings = []
for y, w, h in ((0.05, 0.3, 0.08), (-0.1, 0.34, 0.12), (-0.35, 0.34, 0.12), (-0.55, 0.3, 0.1), (-0.66, 0.24, 0.07)):
    seat_rings.append([(math.cos(a) * w / 2, y, 0.8 + h / 2 + math.sin(a) * h / 2 * (1 if math.sin(a) > 0 else 0.4))
                       for a in [2 * math.pi * k / 14 for k in range(14)]])
body.loft(seat_rings, SEAT)

# Tek silindirli motor
body.rbox((0, -0.02, 0.42), (0.28, 0.42, 0.26), ALU, bevel=0.03)
cyl_ax = V((0, 0.35, 1)).normalized()
c0 = V((0, 0.06, 0.52))
body.cyl(c0, c0 + cyl_ax * 0.2, 0.075, m=ALU, seg=16)
for k in range(6):
    cc = c0 + cyl_ax * (0.04 + k * 0.028)
    body.cyl(cc - cyl_ax * 0.005, cc + cyl_ax * 0.005, 0.11, m=ALU, seg=18)
body.rbox(c0 + cyl_ax * 0.23, (0.16, 0.14, 0.06), STEEL, rot=Matrix.Rotation(-0.34, 4, "X"), bevel=0.01)
body.cyl((-0.15, -0.05, 0.42), (-0.17, -0.05, 0.42), 0.1, m=ALU, seg=20)  # sol kapak
# Egzoz: silindirden sağdan arkaya, susturucu arka bagajın altında
ex = lib.smooth_path([c0 + cyl_ax * 0.14 + V((0.06, 0.05, 0)), (0.16, 0.12, 0.62), (0.2, -0.1, 0.62),
                      (0.22, -0.5, 0.66), (0.24, -0.72, 0.66)], 4)
body.sweep(ex, 0.022, CHROME, seg=10)
body.cyl(V((0.24, -0.62, 0.66)), V((0.24, -0.92, 0.68)), 0.055, m=STEEL, seg=14)
ex_end = V((0.24, -0.95, 0.68))
body.cyl(V((0.24, -0.92, 0.68)), ex_end, 0.025, m=CHROME, seg=10)
# Basamaklar (ayaklık platformları) ve çamur siperi
for sx in (-1, 1):
    body.rbox((sx * 0.33, 0.0, 0.3), (0.24, 0.46, 0.03), BLACKP, bevel=0.008)
    for k in range(5):
        body.box((sx * 0.33, -0.18 + k * 0.09, 0.318), (0.22, 0.012, 0.01), STEEL)
    body.rbox((sx * 0.33, 0.24, 0.42), (0.24, 0.03, 0.22), BLACKP, bevel=0.008)
# Stop lambası
tail_p = V((0, -0.95, 0.66))
body.rbox(tail_p, (0.16, 0.04, 0.05), TAILLAMP, bevel=0.01)
body_ob = body.build("Body", pivot=Matrix.Identity(4), parent=root)
empty("Taillight", tail_p, parent=body_ob, size=0.05)
for n in ("Exhaust_1", "Exhaust_2"):
    empty(n, ex_end, rot=look(V((0, -1, 0.05))), parent=body_ob, size=0.05)

# ============ Direksiyon ============
st = Builder()
HT = HB + UP * 0.28
st.cyl(HB - UP * 0.05, HT, 0.022, m=FRAME, seg=10)
st.rbox(HT + UP * 0.02, (0.12, 0.06, 0.05), STEEL, rot=Matrix.Rotation(RAKE, 4, "X"), bevel=0.01)
bar = lib.smooth_path([(-0.4, 0.3, 1.0), (-0.3, 0.33, 1.0), (-0.12, 0.37, 0.97), (0, 0.375, 0.965),
                       (0.12, 0.37, 0.97), (0.3, 0.33, 1.0), (0.4, 0.3, 1.0)], 3)
st.sweep(bar, 0.012, CHROME, seg=10)
st.sweep([(-0.12, 0.37, 0.97), (0.12, 0.37, 0.97)], 0.01, CHROME)  # takviye
GRIP = {}
for sx, side in ((1, "R"), (-1, "L")):
    g0, g1 = V((sx * 0.31, 0.33, 1.0)), V((sx * 0.43, 0.29, 1.0))
    st.cyl(g0, g1, 0.019, m=RUBBER, seg=10)
    GRIP[side] = (g0 + g1) / 2
    st.rbox(V((sx * 0.4, 0.36, 1.02)), (0.12, 0.08, 0.08), BLACKP, bevel=0.02)  # el koruma
    st.sweep([V((sx * 0.29, 0.35, 1.01)), V((sx * 0.37, 0.4, 0.99))], 0.005, CHROME)  # fren kolu
# gidon farı / gösterge kutusu
pod = V((0, 0.4, 1.02))
st.rbox(pod, (0.22, 0.12, 0.09), PAINT, bevel=0.03, segs=3)
st.rbox(pod + V((0, 0.06, 0)), (0.12, 0.01, 0.05), HEADLAMP, bevel=0.008)
st.rbox(pod + V((0, -0.03, 0.045)), (0.09, 0.05, 0.005), DECAL, bevel=0.002)
steer = st.build("Steer", pivot=STEER_M, parent=root)
for side, g in GRIP.items():
    empty(f"Grip_{side}", g, parent=steer, size=0.04)
empty("Headlight", V((0, 1.05, 0.62)), rot=look((0, 1, -0.06)), parent=root, size=0.05)

# ============ Tekerlekler ============
for sx, side in ((-1, "L"), (1, "R")):
    kc = FA + V((sx * TF, 0, 0))
    kn = empty(f"Knuckle_{side}", kc, parent=root, size=0.08)
    built_wheel(f"Wheel_F{side}", kc, RF, WF, sx, kn)
rear = Builder()
for sx in (-1, 1):
    atv_wheel(rear, (sx * TR, 0, 0), RR, WR, sx)
rear.cyl((-TR + 0.1, 0, 0), (TR - 0.1, 0, 0), 0.025, m=STEEL, seg=10)
rear.cyl((-0.12, 0, 0), (-0.1, 0, 0), 0.11, m=STEEL, seg=24)  # zincir dişlisi
rear.cyl((0.1, 0, 0), (0.115, 0, 0), 0.09, m=STEEL, seg=20)  # fren diski
bmesh.ops.transform(rear.bm, matrix=Matrix.Translation(RA), verts=list(rear.bm.verts))
rear.build("Wheel_Rear", pivot=Matrix.Translation(RA), parent=root)

empty("Seat", (0, -0.2, 0.92), parent=root, size=0.05)
for sx, side in ((1, "R"), (-1, "L")):
    empty(f"Peg_{side}", (sx * 0.33, 0.02, 0.33), parent=root, size=0.04)

# ============ Sürücü ============
build_rider(root, {
    "grip": GRIP, "steer_pivot": HB, "steer_axis": UP, "hip": V((0, -0.22, 0.93)),
    "lean": None, "reach": 0.9,
    "peg": {s: ((sx * 0.31, -0.06, 0.38), (sx * 0.33, 0.13, 0.33)) for sx, s in ((-1, "L"), (1, "R"))},
    "foot_down": ((-0.31, -0.06, 0.38), (-0.33, 0.13, 0.33)),
    "knee_pole": (0.5, 0.6, 0.4), "style": "naked",
    "mats": rider_mats("atv", (0.18, 0.2, 0.12), (0.06, 0.06, 0.07), (0.6, 0.38, 0.02), accent=(0.02, 0.02, 0.02)),
    "steer_max": 32.0,
})

root["p3ge"] = 1
root["bike_id"] = "atv"
root["quad"] = 1
root["wheelbase"] = float((FA - RA).length)
root["wheel_radius_front"] = RF
root["wheel_radius_rear"] = RR
root["track_front"] = 2 * TF
root["track_rear"] = 2 * TR
root["steer_max_deg"] = 32.0

out = os.path.join(lib.ASSETS, "atv.glb")
lib.export_glb(root, out, animations=True)
if os.environ.get("P3GE_SAVE_BLEND"):
    bpy.ops.wm.save_as_mainfile(filepath=os.path.join(lib.ROOT, "blender", "atv.blend"))
tris = sum(len(p.vertices) - 2 for o in lib.descendants(root) if o.type == "MESH" for p in o.data.polygons)
print("UCGEN", tris)
