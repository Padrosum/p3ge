"""P3GE örnek Chopper: motor + sürücü + animasyonlar -> chopper.glb

Hiyerarşi (oyun kodu adlarla bulur):

  PMG_Chopper (kök, yerde, dingil mesafesinin ortası)
  ├─ Body            gövde: şasi, depo, motor, egzoz, sele, arka çamurluk
  │  ├─ Taillight    stop lambası (boş nesne)
  │  └─ Exhaust_1/2  egzoz uçları (boş; duman/alev için)
  ├─ Wheel_Rear      arka tekerlek; orijin aksta, yerel X etrafında döner
  ├─ Steer           ön çatal + gidon; orijin alt maşada, yerel Z = eğik
  │  │               direksiyon ekseni (yatırma 35°). Pozitif açı = sola
  │  ├─ Wheel_Front  ön tekerlek; orijin aksta, yerel X etrafında döner
  │  ├─ Grip_L/R     elcik merkezleri (boş)
  │  └─ Headlight    far (boş; spot ışık için, ileri bakar)
  ├─ Rider_Armature  sürücü iskeleti (kemikler aşağıda)
  │  └─ Rider        sürücü gövdesi (deri ceket, kot, bot, kask)
  ├─ Seat            sele noktası (boş)
  └─ Peg_L/R         ayak basamakları (boş)

Animasyonlar (sürücü, Rider_Armature):
  Ride          2 sn döngü: nefes, baş hareketi. Temel katman
  Steer_L/R     gidon ±30° iken kollar elciklerde (eklemeli katman)
  Lean_L/R      virajda gövde içe sarkar (eklemeli)
  Tuck          gaz: öne eğilir (eklemeli)
  FootDown_L    dururken sol ayak yere (eklemeli)
  Wheelie       ön kalkınca öne yüklenme (eklemeli)
Sürücü blender/rider.py'de; diğer motorlar blender/sport.py.
"""

import math
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "p3ge"))

import bpy  # noqa: E402
from mathutils import Matrix, Vector  # noqa: E402

import lib  # noqa: E402
from rider import build_rider  # noqa: E402
from lib import V, Builder, empty, look, mat, parent_keep, scale  # noqa: E402

lib.reset()

# --- Malzemeler ---
PAINT = mat("Paint_CandyRed", (0.42, 0.012, 0.02), metal=0.55, rough=0.22)
CHROME = mat("Chrome", (0.92, 0.92, 0.94), metal=1.0, rough=0.08)
FRAME = mat("Frame_Black", (0.015, 0.015, 0.017), metal=0.4, rough=0.35)
RUBBER = mat("Rubber", (0.025, 0.025, 0.025), rough=0.9)
LEATHER = mat("Leather_Brown", (0.11, 0.05, 0.025), rough=0.55)
ALU = mat("Engine_Alu", (0.55, 0.55, 0.57), metal=0.9, rough=0.32)
STEEL = mat("Steel_Dark", (0.2, 0.2, 0.21), metal=0.9, rough=0.4)
HEADLAMP = mat("Lamp_Head", (1, 0.96, 0.85), emit=(1, 0.93, 0.78), strength=6)
TAILLAMP = mat("Lamp_Tail", (0.5, 0.0, 0.0), emit=(1, 0.05, 0.02), strength=4)

JACKET = mat("Rider_Jacket", (0.035, 0.03, 0.028), rough=0.5)
JEANS = mat("Rider_Jeans", (0.05, 0.08, 0.16), rough=0.85)
GLOVE = mat("Rider_Glove", (0.02, 0.02, 0.02), rough=0.6)
BOOT = mat("Rider_Boot", (0.07, 0.04, 0.02), rough=0.5)
HELMET = mat("Rider_Helmet", (0.01, 0.01, 0.012), metal=0.3, rough=0.12)
VISOR = mat("Rider_Visor", (0.03, 0.03, 0.04), metal=0.8, rough=0.04)
SKIN = mat("Rider_Skin", (0.62, 0.42, 0.31), rough=0.6)

# --- Ölçüler (metre) ---
RAKE = math.radians(35)
UP = V((0, -math.sin(RAKE), math.cos(RAKE)))  # direksiyon ekseni, yukarı
HB = V((0, 0.462, 1.056))  # alt maşa (direksiyon pivotu)
HT = HB + UP * 0.2  # üst maşa
FA = V((0, 0.95, 0.36))  # ön aks
RA = V((0, -0.95, 0.33))  # arka aks
STEER_M = Matrix.Translation(HB) @ Matrix.Rotation(RAKE, 4, "X")

root = empty("PMG_Chopper", size=0.5)

# ============ Tekerlekler ============


def wheel(name, c, R, tire_rx, tire_rz, spokes, front, parent):
    b = Builder()
    rim_r = R - 2 * tire_rz
    b.torus((0, 0, 0), R - tire_rz, tire_rx, tire_rz, RUBBER, seg=36, mseg=10)
    # Diş izi: dönüşü gözle görmek için hafif kabarık bloklar.
    for i in range(28):
        a = 2 * math.pi * (i + 0.5) / 28
        rot = Matrix.Rotation(a, 4, "X")
        b.box(rot @ V((0, 0, R - 0.006)), (tire_rx * 1.3, 0.02, 0.008), RUBBER, rot=rot)
    b.torus((0, 0, 0), rim_r, 0.018 if front else 0.05, 0.012, CHROME, seg=36, mseg=6)
    b.cyl((-0.07, 0, 0), (0.07, 0, 0), 0.045, m=CHROME, seg=14)
    if front:
        # Telli jant: 24 tel, göbek flanşlarından janta çapraz.
        for i in range(24):
            a = 2 * math.pi * i / 24
            side = 0.04 if i % 2 else -0.04
            hub = V((side, 0.045 * math.cos(a + 0.5), 0.045 * math.sin(a + 0.5)))
            rim = V((side * 0.25, rim_r * math.cos(a), rim_r * math.sin(a)))
            b.cyl(hub, rim, 0.0035, m=CHROME, seg=4, caps=False)
        # Fren diski (solda).
        b.cyl((-0.075, 0, 0), (-0.068, 0, 0), 0.15, m=STEEL, seg=24)
    else:
        # Kalın arka jant: 6 kollu döküm.
        for i in range(6):
            a = 2 * math.pi * i / 6
            p = V((0, rim_r * 0.95 * math.cos(a), rim_r * 0.95 * math.sin(a)))
            b.cyl((0, 0, 0), p, 0.018, m=CHROME, seg=6, squash=(2.2, 1))
        # Kayış dişlisi (solda).
        b.cyl((-0.14, 0, 0), (-0.115, 0, 0), 0.15, m=CHROME, seg=28)
    # Parçalar aks merkezinde kuruldu; önce dünyadaki yerine taşı.
    import bmesh
    bmesh.ops.transform(b.bm, matrix=Matrix.Translation(c), verts=list(b.bm.verts))
    return b.build(name, pivot=Matrix.Translation(c), parent=parent)


# ============ Gövde ============
body = Builder()
# Direksiyon borusu
body.cyl(HB - UP * 0.02, HT + UP * 0.02, 0.035, m=FRAME, seg=12)
# Omurga: üst maşadan seleye
spine = lib.smooth_path([HT + V((0, -0.02, -0.01)), (0, 0.05, 1.0), (0, -0.3, 0.76), (0, -0.55, 0.72)], 3)
body.sweep(spine, 0.026, FRAME)
for sx in (-1, 1):
    # İniş boruları: direksiyon borusundan motorun altına, oradan arka aksa
    down = lib.smooth_path([HB + V((0, -0.01, -0.02)), (sx * 0.08, 0.40, 0.88),
                            (sx * 0.10, 0.31, 0.30), (sx * 0.10, 0.18, 0.15),
                            (sx * 0.10, -0.55, 0.15), (sx * 0.17, -0.93, 0.31)], 3)
    body.sweep(down, 0.022, FRAME)
    # Sele payandaları
    body.sweep(lib.smooth_path([(sx * 0.08, -0.55, 0.72), (sx * 0.15, -0.78, 0.55),
                                (sx * 0.17, -0.93, 0.35)], 3), 0.02, FRAME)
    # Arka aks plakası
    body.box((sx * 0.17, -0.95, 0.33), (0.012, 0.09, 0.07), FRAME)
    # İleri basamak kolları
    body.sweep([(sx * 0.10, 0.31, 0.30), (sx * 0.22, 0.40, 0.35), (sx * 0.29, 0.48, 0.38)], 0.011, CHROME)
body.cyl((-0.09, -0.55, 0.72), (0.09, -0.55, 0.72), 0.02, m=FRAME, seg=8)

# Depo (gözyaşı)
tank_rot = Matrix.Rotation(math.radians(24), 4, "X")
body.sphere((0, 0.06, 1.075), 1.0, PAINT, seg=20, rings=12, rot=tank_rot, sc=(0.15, 0.34, 0.12))
body.cyl((0, 0.13, 1.18), (0, 0.13, 1.205), 0.035, m=CHROME, seg=12)
# Sele
body.sphere((0, -0.39, 0.765), 1.0, LEATHER, seg=16, rings=8, rot=Matrix.Rotation(math.radians(-6), 4, "X"), sc=(0.17, 0.25, 0.055))

# V-twin motor
body.box((0, -0.02, 0.31), (0.19, 0.36, 0.22), ALU)
body.sphere((0, -0.02, 0.24), 1.0, ALU, seg=14, rings=8, sc=(0.1, 0.19, 0.09))
body.box((0, -0.29, 0.32), (0.17, 0.2, 0.17), ALU)  # şanzıman
for tilt, base in ((22.5, (0, 0.06, 0.40)), (-22.5, (0, -0.10, 0.40))):
    t = math.radians(tilt)
    ax = V((0, math.sin(t), math.cos(t)))
    b0 = V(base)
    body.cyl(b0, b0 + ax * 0.24, 0.055, m=ALU, seg=14)
    for k in range(7):  # soğutma kanatçıkları
        c = b0 + ax * (0.04 + k * 0.03)
        body.cyl(c - ax * 0.006, c + ax * 0.006, 0.08, m=ALU, seg=16)
    head = b0 + ax * 0.27
    body.box(head, (0.13, 0.12, 0.06), CHROME, rot=Matrix.Rotation(-t, 4, "X"))
# Hava filtresi (sağ) ve primer kapak (sol)
body.cyl((0.10, 0.0, 0.56), (0.16, 0.0, 0.56), 0.095, m=CHROME, seg=20)
body.sphere((-0.115, -0.16, 0.30), 1.0, CHROME, seg=16, rings=8, sc=(0.03, 0.2, 0.12))

# Egzoz: iki düz "drag pipe" (sağ)
ex1 = lib.smooth_path([(0.05, 0.17, 0.60), (0.14, 0.25, 0.52), (0.18, 0.18, 0.36),
                       (0.20, -0.25, 0.30), (0.205, -0.85, 0.36), (0.205, -1.15, 0.50)], 4)
ex2 = lib.smooth_path([(0.05, -0.19, 0.60), (0.15, -0.26, 0.55), (0.215, -0.42, 0.45),
                       (0.225, -0.95, 0.50), (0.225, -1.16, 0.60)], 4)
body.sweep(ex1, 0.023, CHROME, seg=10)
body.sweep(ex2, 0.023, CHROME, seg=10)

# Arka çamurluk, payandalar, sissy bar, stop
body.band(RA, 0.395, 62, 172, 0.30, 0.006, PAINT, n=16)
for sx in (-1, 1):
    body.sweep([(sx * 0.17, -0.95, 0.33), (sx * 0.155, -1.12, 0.52), (sx * 0.15, -1.18, 0.62)], 0.012, CHROME)
    body.sweep(lib.smooth_path([(sx * 0.15, -1.18, 0.62), (sx * 0.14, -1.14, 0.95), (sx * 0.12, -1.12, 1.18)], 3), 0.012, CHROME)
body.sweep(lib.smooth_path([(-0.12, -1.12, 1.18), (0, -1.12, 1.24), (0.12, -1.12, 1.18)], 4), 0.012, CHROME, caps=False)
tail_a = math.radians(152)
tail_p = RA + V((0, math.cos(tail_a), math.sin(tail_a))) * 0.405
body.box(tail_p, (0.08, 0.03, 0.035), TAILLAMP, rot=Matrix.Rotation(tail_a - math.pi / 2, 4, "X"))

body_ob = body.build("Body", pivot=Matrix.Identity(4), parent=root)
empty("Taillight", tail_p, parent=body_ob, size=0.05)
empty("Exhaust_1", ex1[-1], rot=look(V(ex1[-1]) - V(ex1[-2])), parent=body_ob, size=0.05)
empty("Exhaust_2", ex2[-1], rot=look(V(ex2[-1]) - V(ex2[-2])), parent=body_ob, size=0.05)

# ============ Direksiyon (çatal + gidon) ============
st = Builder()
R35 = Matrix.Rotation(RAKE, 4, "X")
for sx in (-1, 1):
    top = HT + UP * 0.07 + V((sx * 0.1, 0, 0))
    mid = HB - UP * 0.42 + V((sx * 0.1, 0, 0))
    bot = FA + UP * 0.02 + V((sx * 0.1, 0, 0))
    st.cyl(top, mid, 0.021, m=CHROME, seg=12)
    st.cyl(mid + UP * 0.02, bot, 0.03, m=ALU, seg=12)
    st.cyl(bot, FA + V((sx * 0.1, 0, 0)) - UP * 0.03, 0.03, m=ALU, seg=12)
for c in (HT + UP * 0.03, HB - UP * 0.02):
    st.box(c, (0.27, 0.07, 0.035), CHROME, rot=R35)
st.cyl(FA + V((-0.1, 0, 0)), FA + V((0.1, 0, 0)), 0.012, m=CHROME, seg=8)
# Ape hanger: tek parça bükük boru; elcikler arkaya ve aşağı bakar.
right = [(0.0, 0.37, 1.25), (0.08, 0.37, 1.25), (0.17, 0.35, 1.29), (0.22, 0.31, 1.40),
         (0.26, 0.27, 1.46), (0.33, 0.22, 1.41), (0.37, 0.19, 1.36)]
left = [(-x, y, z) for x, y, z in reversed(right[1:])]
st.sweep(lib.smooth_path(left + right, 4), 0.013, CHROME, seg=10)
GRIP = {}
for sx, side in ((1, "R"), (-1, "L")):
    g0, g1 = V((sx * 0.37, 0.19, 1.36)), V((sx * 0.48, 0.15, 1.345))
    st.cyl(g0, g1, 0.019, m=RUBBER, seg=10)
    GRIP[side] = (g0 + g1) / 2
    st.box(V((sx * 0.345, 0.225, 1.385)), (0.03, 0.035, 0.03), CHROME)  # kol yuvası
    st.sweep([V((sx * 0.345, 0.225, 1.385)), V((sx * 0.41, 0.27, 1.375)), V((sx * 0.47, 0.25, 1.365))], 0.006, CHROME)
    # Ayna
    st.sweep([V((sx * 0.32, 0.235, 1.43)), V((sx * 0.35, 0.27, 1.56))], 0.006, CHROME)
    st.cyl(V((sx * 0.35, 0.265, 1.58)), V((sx * 0.35, 0.285, 1.585)), 0.04, m=CHROME, seg=14)
# Far
lamp_c = V((0, 0.56, 1.07))
st.sphere(lamp_c, 1.0, CHROME, seg=16, rings=10, sc=(0.085, 0.07, 0.085))
st.cyl(lamp_c + V((0, 0.05, 0)), lamp_c + V((0, 0.072, 0)), 0.072, m=HEADLAMP, seg=16)
st.sweep([lamp_c + V((0.07, 0, 0)), V((0.1, 0.5, 1.06))], 0.01, CHROME)
st.sweep([lamp_c + V((-0.07, 0, 0)), V((-0.1, 0.5, 1.06))], 0.01, CHROME)
# Kısa ön çamurluk
st.band(FA, 0.40, 30, 128, 0.11, 0.005, PAINT, n=12)

steer = st.build("Steer", pivot=STEER_M, parent=root)
for side, g in GRIP.items():
    empty(f"Grip_{side}", g, parent=steer, size=0.04)
empty("Headlight", lamp_c + V((0, 0.08, 0)), rot=look((0, 1, -0.08)), parent=steer, size=0.05)

wheel("Wheel_Front", FA, 0.36, 0.045, 0.045, 24, True, steer)
wheel("Wheel_Rear", RA, 0.33, 0.12, 0.075, 6, False, root)

empty("Seat", (0, -0.39, 0.81), parent=root, size=0.05)
for sx, side in ((1, "R"), (-1, "L")):
    empty(f"Peg_{side}", (sx * 0.30, 0.48, 0.38), parent=root, size=0.04)

# ============ Sürücü ============
RIDER = {"top": JACKET, "bottom": JEANS, "glove": GLOVE, "boot": BOOT, "helmet": HELMET, "visor": VISOR, "skin": SKIN}
build_rider(root, {
    "grip": GRIP, "steer_pivot": HB, "steer_axis": UP, "hip": V((0, -0.36, 0.80)), "lean": -4.0,
    "peg": {s: ((sx * 0.30, 0.40, 0.45), (sx * 0.31, 0.59, 0.40)) for sx, s in ((-1, "L"), (1, "R"))},
    "foot_down": ((-0.40, -0.12, 0.12), (-0.41, 0.07, 0.07)),
    "knee_pole": (0.4, 0.5, 0.5), "style": "cruiser", "mats": RIDER, "steer_max": 30.0,
})

# Oyun koduna yardımcı bilgiler (glTF extras -> three.js userData)
root["p3ge"] = 1
root["vehicle_id"] = "chopper"
root["wheelbase"] = float((FA - RA).length)
root["wheel_radius_front"] = 0.36
root["wheel_radius_rear"] = 0.33
root["rake_deg"] = 35.0
root["steer_max_deg"] = 30.0

out = os.path.join(lib.ASSETS, "chopper.glb")
lib.export_glb(root, out, animations=True)
if os.environ.get("P3GE_SAVE_BLEND"):
    bpy.ops.wm.save_as_mainfile(filepath=os.path.join(lib.ROOT, "blender", "chopper.blend"))

tris = sum(len(p.vertices) - 2 for o in lib.descendants(root) if o.type == "MESH" for p in o.data.polygons)
print("UCGEN", tris)
