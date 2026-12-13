"""P3GE örnek trafik araçları -> cars.glb

Beş tür: sedan, hatch, suv, taksi, dolmuş. Her biri tek ağ (malzeme
grupları): Car_Paint (beyaz taban; oyunda örnek başına renk), Car_Glass,
Car_Trim, Car_Tire, Car_Rim, Car_Head, Car_Tail, Taxi_Sign. Işık
malzemelerini oyun kendi parlaklığıyla değiştirir (fren lambası).

Kökler: Car_<tür>, orijin yerde, aks ortası; +Y ileri (three.js'te -Z).
Özel özellikler: length, width (çarpışma kutusu).
"""

import math
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "p3ge"))

import bpy  # noqa: E402
from mathutils import Matrix  # noqa: E402

import lib  # noqa: E402
import parts  # noqa: E402
from lib import V, Builder, empty, mat  # noqa: E402

lib.reset()

PAINT = mat("Car_Paint", (0.8, 0.8, 0.8), metal=0.3, rough=0.35, coat=1.0, coat_rough=0.04)
GLASS = mat("Car_Glass", (0.02, 0.025, 0.03), metal=0.2, rough=0.06)
TRIM = mat("Car_Trim", (0.02, 0.02, 0.022), rough=0.6)
TIRE = mat("Car_Tire", (0.02, 0.02, 0.02), rough=0.9)
RIM = mat("Car_Rim", (0.55, 0.55, 0.57), metal=1.0, rough=0.3)
HEAD = mat("Car_Head", (1, 1, 1), emit=(1, 0.95, 0.85), strength=4)
TAIL = mat("Car_Tail", (0.5, 0.02, 0.02), emit=(1, 0.05, 0.03), strength=2)
SIGNM = mat("Taxi_Sign", (1, 0.9, 0.5), emit=(1, 0.85, 0.4), strength=3)

# (y, üst, alt, zs, gü, ga, nü, na): alt gövde ve kabin istasyonları
TYPES = {
    "sedan": dict(L=4.6, wb=2.7, r=0.32, track=0.79,
                  body=[(2.32, .66, .32, .50, .66, .66, 2.4, 3), (2.22, .80, .27, .54, .86, .84, 4, 4),
                        (1.6, .88, .25, .56, .90, .88, 5, 5), (0.0, .93, .25, .58, .91, .89, 5, 5),
                        (-1.6, .97, .27, .60, .90, .88, 5, 5), (-2.22, .95, .33, .62, .86, .84, 4, 4),
                        (-2.34, .86, .42, .64, .70, .70, 2.4, 3)],
                  cabin=[(1.05, .94, .86, .88, .80, .84, 2.6, 4), (0.50, 1.40, .88, 1.0, .70, .84, 3, 4),
                         (-0.65, 1.44, .90, 1.0, .70, .85, 3, 4), (-1.30, 1.30, .92, 1.0, .72, .85, 3, 4),
                         (-1.75, .99, .92, .95, .80, .84, 2.6, 4)]),
    "hatch": dict(L=4.0, wb=2.5, r=0.30, track=0.76,
                  body=[(2.02, .64, .30, .48, .64, .64, 2.4, 3), (1.92, .80, .26, .53, .83, .81, 4, 4),
                        (1.3, .88, .24, .55, .86, .84, 5, 5), (0.0, .93, .24, .57, .87, .85, 5, 5),
                        (-1.5, .98, .27, .60, .86, .84, 5, 5), (-1.95, .97, .33, .62, .83, .81, 4, 4)],
                  cabin=[(0.85, .94, .86, .88, .78, .82, 2.6, 4), (0.30, 1.42, .88, 1.0, .70, .82, 3, 4),
                         (-1.20, 1.46, .90, 1.0, .72, .83, 3, 4), (-1.85, 1.38, .92, 1.0, .74, .82, 3, 4),
                         (-1.96, .99, .94, .96, .78, .82, 2.6, 4)]),
    "suv": dict(L=4.7, wb=2.8, r=0.37, track=0.82,
                body=[(2.36, .80, .40, .60, .70, .70, 2.6, 3), (2.26, .98, .34, .66, .90, .88, 4.5, 4.5),
                      (1.5, 1.06, .32, .68, .94, .92, 6, 6), (0.0, 1.10, .32, .70, .95, .93, 6, 6),
                      (-1.6, 1.12, .34, .72, .94, .92, 6, 6), (-2.30, 1.10, .40, .74, .90, .88, 4.5, 4.5),
                      (-2.38, 1.02, .48, .76, .74, .74, 2.6, 3)],
                cabin=[(1.10, 1.11, 1.04, 1.06, .84, .88, 3, 4), (0.55, 1.70, 1.06, 1.2, .78, .88, 4, 4),
                       (-1.70, 1.74, 1.08, 1.2, .78, .89, 4, 4), (-2.20, 1.62, 1.10, 1.2, .80, .88, 3.5, 4),
                       (-2.30, 1.14, 1.10, 1.12, .84, .88, 3, 4)]),
    "van": dict(L=5.2, wb=3.2, r=0.34, track=0.84,
                body=[(2.60, .90, .36, .60, .74, .74, 2.6, 3), (2.50, 1.05, .31, .66, .93, .91, 5, 5),
                      (1.9, 1.10, .30, .68, .96, .94, 6, 6), (0.0, 1.10, .30, .68, .97, .95, 6, 6),
                      (-2.45, 1.10, .34, .70, .96, .94, 6, 6), (-2.60, 1.06, .40, .72, .90, .88, 5, 5)],
                cabin=[(1.95, 1.11, 1.05, 1.07, .90, .92, 3, 5), (1.30, 2.10, 1.06, 1.4, .92, .94, 5, 6),
                       (-2.45, 2.15, 1.08, 1.4, .93, .94, 6, 6), (-2.60, 2.08, 1.08, 1.4, .90, .92, 5, 6)]),
}
TYPES["taxi"] = dict(TYPES["sedan"])


def build(name, S):
    b = Builder()
    rings = [lib.ring2(*s, seg=32) for s in lib.catmull(S["body"], 3)]
    bpid = b.tag(b.loft(rings, PAINT))
    rings = [lib.ring2(*s, seg=32) for s in lib.catmull(S["cabin"], 3)]
    cpid = b.tag(b.loft(rings, PAINT))
    zt = max(s[1] for s in S["cabin"])
    zb = max(s[1] for s in S["body"])
    # Camlar: kabinin bel çizgisi ile tavan arası bant
    b.region(cpid, [((0, 0, zb + 0.04), (0, 0, 1)), ((0, 0, zt - 0.06), (0, 0, -1))], GLASS, inset=0.006,
             depth=-0.01)
    # Kapı/ön cam direkleri: ön camın iki yanı boyalı kalsın (yan kenarda dar bant)
    yF, yR = S["body"][0][0], S["body"][-1][0]
    # Farlar, ızgara, stoplar, tampon altı
    for sx in (-1, 1):
        b.region(bpid, [((0, yF - 0.18, 0), (0, 1, 0)), ((0, 0, 0.60 + (0.12 if name in ("suv", "van") else 0)),
                                                         (0, 0, 1)),
                        ((0, 0, 0.72 + (0.12 if name in ("suv", "van") else 0)), (0, 0, -1)),
                        ((sx * 0.42, 0, 0), (sx, 0, 0)), ((sx * 0.84, 0, 0), (-sx, 0, 0))], HEAD, inset=0.01,
                 depth=-0.005)
        b.region(bpid, [((0, yR + 0.16, 0), (0, -1, 0)), ((0, 0, 0.72 + (0.14 if name in ("suv", "van") else 0)),
                                                          (0, 0, 1)),
                        ((0, 0, 0.84 + (0.14 if name in ("suv", "van") else 0)), (0, 0, -1)),
                        ((sx * 0.48, 0, 0), (sx, 0, 0)), ((sx * 0.86, 0, 0), (-sx, 0, 0))], TAIL, inset=0.01,
                 depth=-0.005)
    zg = 0.48 + (0.1 if name in ("suv", "van") else 0)
    b.region(bpid, [((0, yF - 0.15, 0), (0, 1, 0)), ((0, 0, zg), (0, 0, 1)), ((0, 0, zg + 0.12), (0, 0, -1)),
                    ((0.36, 0, 0), (-1, 0, 0)), ((-0.36, 0, 0), (1, 0, 0))], TRIM, inset=0.01, depth=-0.015)
    b.region(bpid, [((0, 0, 0.36 + (0.08 if name in ("suv", "van") else 0)), (0, 0, -1))], TRIM)  # alt etek
    # Tekerlekler: lastik + jant kapağı (oyun döndürmez)
    for sy in (1, -1):
        for sx in (-1, 1):
            c = V((sx * S["track"], sy * S["wb"] / 2, S["r"]))
            w = Builder()
            prof = [(-0.1, 0.2), (-0.11, S["r"] * 0.86), (-0.09, S["r"]), (0.09, S["r"]), (0.11, S["r"] * 0.86),
                    (0.1, 0.2), (-0.1, 0.2)]
            w.lathe(prof, (0, 0, 0), TIRE, seg=20)
            w.lathe([(sx * 0.1, 0.2), (sx * 0.112, 0.19), (sx * 0.112, 0.0)], (0, 0, 0), RIM, seg=20)
            b.merge(w, Matrix.Translation(c))
    # Aynalar
    for sx in (-1, 1):
        y = S["cabin"][0][0] - 0.1
        z = S["cabin"][0][1] + 0.08
        b.rbox((sx * (S["body"][3][4] + 0.08), y, z), (0.14, 0.08, 0.1), PAINT, bevel=0.03, segs=2)
    if name == "taxi":
        b.rbox((0, -0.2, zt + 0.08), (0.6, 0.22, 0.16), SIGNM, bevel=0.03, segs=2)
    return b


root = empty("PMG_Cars", size=1)
for i, (name, S) in enumerate(TYPES.items()):
    car = empty(f"Car_{name}", (i * 3.0, 0, 0), parent=root, size=0.5)
    b = build(name, S)
    import bmesh
    bmesh.ops.transform(b.bm, matrix=Matrix.Translation((i * 3.0, 0, 0)), verts=list(b.bm.verts))
    ob = b.build(f"Body_{name}", pivot=Matrix.Translation((i * 3.0, 0, 0)), parent=car)
    car["length"] = S["L"]
    car["width"] = 1.9 if name not in ("suv", "van") else 2.0
    tris = sum(len(p.vertices) - 2 for p in ob.data.polygons)
    # Uzak görünüm (LOD): aynı malzemelerle ~%14 üçgen
    lodr = empty(f"CarLOD_{name}", (i * 3.0, 0, 0), parent=root, size=0.5)
    lod = ob.copy()
    lod.data = ob.data.copy()
    lod.name = f"LOD_{name}"
    bpy.context.collection.objects.link(lod)
    lod.parent = lodr
    md = lod.modifiers.new("dec", "DECIMATE")
    md.ratio = 0.14
    md.use_collapse_triangulate = True
    with bpy.context.temp_override(object=lod, active_object=lod, selected_objects=[lod]):
        bpy.ops.object.modifier_apply(modifier=md.name)
    ltris = sum(len(p.vertices) - 2 for p in lod.data.polygons)
    print("ARAC", name, tris, "LOD", ltris)
lib.export_glb(root, os.path.join(lib.ASSETS, "cars.glb"), draco=True)
bpy.ops.wm.save_as_mainfile(filepath=os.path.join(lib.ROOT, "blender", "cars.blend"))
