"""PMG sürücü: iskelet + gövde + pozlar, her motora göre uyarlanır.

build_rider(root, cfg) kullanır:
  grip      {"L": V, "R": V}  elcik merkezleri (direksiyon düz)
  steer_pivot, steer_axis     gidon dönüşü için (V, V)
  hip       V   pelvis tabanı (sele üstü, orta)
  peg       {"L": (bilek, burun), "R": ...}  ayak basamağındaki ayak
  foot_down (bilek, burun)  dururken sol ayak yerde
  style     "cruiser" | "naked" | "sport"
  lean      gövde öne eğimi (derece); None ise kollar elciğe uzanacak
            biçimde kendisi bulur
  mats      {"top","bottom","glove","boot","helmet","visor","skin"}
  steer_max derece

Animasyonlar (Rider_Armature): Ride (döngü), Steer_L/R, Lean_L/R, Tuck,
FootDown_L, Wheelie. Ride dışındakiler oyunda eklemeli katman.
"""

import math

import bmesh
import bpy
from mathutils import Matrix, Vector

import lib
from lib import V, Builder, parent_keep

UA, FO = 0.30, 0.285  # üst kol, ön kol
TH, SH = 0.42, 0.45  # uyluk, baldır
SEG = (0.16, 0.16, 0.18, 0.10, 0.22)  # kalça, bel, göğüs, boyun, baş


def two_bone(a, la, lb, target, pole):
    """İki kemikli IK: a'dan target'a, orta eklem pole yönünde."""
    d = target - a
    dist = min(d.length, la + lb - 1e-4)
    dirn = d.normalized()
    x = (la * la - lb * lb + dist * dist) / (2 * dist)
    h = math.sqrt(max(la * la - x * x, 0))
    p = pole - a
    p = (p - dirn * p.dot(dirn)).normalized()
    return a + dirn * x + p * h


def wrist_for(shoulder, grip):
    return grip - (grip - shoulder).normalized() * 0.065


def tdir(deg):
    """Öne deg derece eğik gövde yönü (+Y ileri)."""
    a = math.radians(deg)
    return V((0, math.sin(a), math.cos(a)))


def shoulder_at(hip, deg):
    d = tdir(deg)
    return hip + d * (SEG[0] + SEG[1] + SEG[2] - 0.03)


def fit_lean(hip, grip, frac=0.88):
    """Kolların rahat (frac oranında açık) uzandığı gövde eğimi."""
    reach = (UA + FO) * frac + 0.065
    best, bd = 0.0, 1e9
    for i in range(-10, 75):
        sh = shoulder_at(hip, i) + V((0.19 * math.copysign(1, grip.x), 0, 0))
        e = abs((grip - sh).length - reach)
        if e < bd:
            best, bd = i, e
    return float(best)


def build_rider(root, cfg):
    M = cfg["mats"]
    GRIP = cfg["grip"]
    HB, AX = cfg["steer_pivot"], cfg["steer_axis"]
    H = V(cfg["hip"])
    style = cfg.get("style", "cruiser")
    lean = cfg.get("lean")
    if lean is None:
        lean = fit_lean(H, GRIP["R"], cfg.get("reach", 0.88))
    d = tdir(lean)
    hd = tdir(lean * 0.3)  # baş daha dik: ileri bakar
    print("SURUCU egim", lean)

    J = {}
    p = H.copy()
    for name, ln in zip(("hips", "spine", "chest", "neck"), SEG[:4]):
        J[name] = (p.copy(), p + d * ln)
        p = p + d * ln
    J["head"] = (p.copy(), p + hd * SEG[4])
    chest_top = J["chest"][1]
    sh_base = chest_top - d * 0.03

    PEG = {s: (V(a), V(t)) for s, (a, t) in cfg["peg"].items()}
    knee_pole = V(cfg.get("knee_pole", (0.4, 0.5, 0.5)))
    for sx, s in ((-1, "L"), (1, "R")):
        sh = sh_base + V((sx * 0.19, 0, 0))
        J[f"shoulder.{s}"] = (sh_base + V((sx * 0.03, 0, 0)), sh)
        w = wrist_for(sh, GRIP[s])
        el = two_bone(sh, UA, FO, w, sh + V((sx * 0.5, 0.1, -0.5)))
        J[f"upper_arm.{s}"] = (sh, el)
        J[f"forearm.{s}"] = (el, w)
        J[f"hand.{s}"] = (w, w + (GRIP[s] - w).normalized() * 0.12)
        hip = H + V((sx * 0.10, 0.02, 0))
        ank, toe = PEG[s]
        kn = two_bone(hip, TH, SH, ank, hip + knee_pole * V((sx, 1, 1)))
        J[f"thigh.{s}"] = (hip, kn)
        J[f"shin.{s}"] = (kn, ank)
        J[f"foot.{s}"] = (ank, toe)

    PARENT = {"spine": "hips", "chest": "spine", "neck": "chest", "head": "neck"}
    for s in "LR":
        PARENT.update({f"shoulder.{s}": "chest", f"upper_arm.{s}": f"shoulder.{s}",
                       f"forearm.{s}": f"upper_arm.{s}", f"hand.{s}": f"forearm.{s}",
                       f"thigh.{s}": "hips", f"shin.{s}": f"thigh.{s}", f"foot.{s}": f"shin.{s}"})

    arm_data = bpy.data.armatures.new("Rider_Armature")
    arm = bpy.data.objects.new("Rider_Armature", arm_data)
    bpy.context.scene.collection.objects.link(arm)
    bpy.context.view_layer.objects.active = arm
    bpy.ops.object.mode_set(mode="EDIT")
    for name, (h, t) in J.items():
        eb = arm_data.edit_bones.new(name)
        eb.head, eb.tail = h, t
        eb.roll = 0
    for name, pp in PARENT.items():
        arm_data.edit_bones[name].parent = arm_data.edit_bones[pp]
        arm_data.edit_bones[name].use_connect = False
    bpy.ops.object.mode_set(mode="OBJECT")
    parent_keep(arm, root)

    # --- Gövde: eklemlerde ağırlığı karışan tek parça tulum ---
    TOP, BOT = M["top"], M["bottom"]
    ACC = M.get("accent", TOP)
    rb = Builder()
    sport = style == "sport"

    def tube(pts, secs, groups, m, up=(0, 0, 1), n=16, expo=2.0, caps=(True, True), offs=None):
        """pts boyunca elips kesitli boru; her halkanın kendi kemik
        ağırlıkları var (dirsek, diz kıvrımında yumuşak geçiş)."""
        bm = rb.bm
        pts = [V(p) for p in pts]
        upv = V(up).normalized()
        rings = []
        for i, p in enumerate(pts):
            a = pts[max(i - 1, 0)]
            b = pts[min(i + 1, len(pts) - 1)]
            t = (b - a).normalized()
            u = upv - t * upv.dot(t)
            if u.length < 1e-6:
                u = t.orthogonal()
            u.normalize()
            s = t.cross(u)
            w, h = secs[i]
            o = offs[i] if offs else 0.0
            ring = []
            for j in range(n):
                ang = 2 * math.pi * j / n
                c, sn = math.cos(ang), math.sin(ang)
                x = w / 2 * math.copysign(abs(c) ** (2 / expo), c)
                y = h / 2 * math.copysign(abs(sn) ** (2 / expo), sn)
                ring.append(bm.verts.new(p + s * x + u * (y + o)))
            rings.append(ring)
            rb.weight(ring, groups[i])
        faces = []
        for r0, r1 in zip(rings, rings[1:]):
            for j in range(n):
                q = (j + 1) % n
                faces.append(bm.faces.new((r0[j], r0[q], r1[q], r1[j])))
        cf = []
        if caps[0]:
            cf.append(bm.faces.new(list(reversed(rings[0]))))
        if caps[1]:
            cf.append(bm.faces.new(rings[-1]))
        bmesh.ops.recalc_face_normals(bm, faces=faces + cf)
        mi = rb._mi(m)
        for f in faces + cf:
            f.material_index = mi
            f.smooth = True
        return [v for r in rings for v in r]

    def lerp(a, b, t):
        return a + (b - a) * t

    def mix(g1, g2, t):
        return {g1: 1 - t, g2: t} if g1 != g2 else {g1: 1.0}

    # Gövde: pelvis altından boyuna
    hb_, ht_ = J["hips"]
    s0, s1 = J["spine"]
    c0, c1 = J["chest"]
    n0, n1 = J["neck"]
    fwd_perp = V((0, math.cos(math.radians(lean)), -math.sin(math.radians(lean))))
    tor_pts = [hb_ - d * 0.07, hb_ + d * 0.03, ht_, lerp(s0, s1, 0.5), s1, lerp(c0, c1, 0.45), c1 - d * 0.035,
               c1 + d * 0.02, n0 + d * 0.05]
    tor_sec = [(0.25, 0.14), (0.34, 0.215), (0.33, 0.20), (0.30, 0.185), (0.32, 0.20), (0.37, 0.225),
               (0.40, 0.21), (0.26, 0.15), (0.12, 0.11)]
    tor_off = [0.0, 0.0, 0.005, 0.01, 0.012, 0.012, 0.0, -0.01, 0.0]
    tor_g = [{"hips": 1}, {"hips": 1}, mix("hips", "spine", 0.5), {"spine": 1}, mix("spine", "chest", 0.5),
             {"chest": 1}, {"chest": 1}, mix("chest", "neck", 0.3), mix("chest", "neck", 0.7)]
    tube(tor_pts, tor_sec, tor_g, TOP, up=fwd_perp, n=20, expo=2.5, offs=tor_off)
    # Bel bandı ve kalça alt rengi (pantolon kısmı)
    tube([hb_ - d * 0.075, hb_ + d * 0.02, hb_ + d * 0.09], [(0.255, 0.145), (0.345, 0.218), (0.34, 0.212)],
         [{"hips": 1}] * 3, BOT, up=fwd_perp, n=20, expo=2.5, caps=(True, False))
    if sport:  # sırt kamburu (aerodinamik)
        back = -fwd_perp
        hp = [c0 + back * 0.09 - d * 0.04, c0 + back * 0.125 + d * 0.06, c1 + back * 0.11, c1 + back * 0.06 + d * 0.06]
        tube(hp, [(0.05, 0.02), (0.16, 0.07), (0.15, 0.07), (0.05, 0.02)], [{"chest": 1}] * 4, ACC,
             up=back, n=14, expo=2.2)
    # Yaka
    tube([n0 + d * 0.01, n1 + hd * 0.02], [(0.15, 0.14), (0.12, 0.12)], [mix("chest", "neck", 0.5), {"neck": 1}],
         TOP, up=fwd_perp, n=14)

    # Kask: başın yerel ekseninde kurulur (+Y ileri, +Z yukarı), sonra yerleşir
    hc = J["neck"][1] + hd * 0.11
    hrot = Matrix.Rotation(math.radians(lean * 0.3), 4, "X").inverted()
    hm = Builder()
    HST = [(-0.150, .060, -.040, .015, .055, .045, 2.2, 2.2),
           (-0.125, .120, -.105, .010, .110, .095, 2.4, 2.3),
           (-0.070, .148, -.128, .010, .127, .112, 2.5, 2.3),
           (0.000, .152, -.138, .008, .130, .118, 2.5, 2.4),
           (0.060, .140, -.142, .002, .124, .116, 2.6, 2.6),
           (0.105, .112, -.140, -.010, .108, .104, 2.7, 2.8),
           (0.138, .070, -.120, -.025, .080, .078, 2.6, 2.8),
           (0.156, .020, -.095, -.040, .030, .040, 2.2, 2.4)]
    rings = [lib.ring2(*s_, seg=36) for s_ in lib.catmull(HST, 3)]
    hpid = hm.tag(hm.loft(rings, M["helmet"]))
    # Vizör: ön yüzde geniş, kavisli pencere
    hm.region(hpid, [((0, 0.075, 0), (0, 1, 0)), ((0, 0, -0.038), (0, 0, 1)), ((0, 0, 0.062), (0, -0.25, -1))],
              M["visor"], inset=0.004, depth=-0.004)
    # Desen: tepe boyunca şerit, yanlarda eğik bant
    hm.paint(hpid, [((0, 0, 0.10), (0, 0, 1)), ((0.035, 0, 0), (-1, 0, 0)), ((-0.035, 0, 0), (1, 0, 0)),
                    ((0, 0.075, 0), (0, -1, 0))], ACC)
    hm.paint(hpid, [((0, -0.02, -0.06), (0, 0.6, 1)), ((0, -0.02, -0.03), (0, -0.6, -1)),
                    ((0, 0.07, 0), (0, -1, 0))], ACC)
    # Çene havalandırması, kask spoyleri
    hm.region(hpid, [((0, 0.13, 0), (0, 1, 0)), ((0.018, 0, 0), (-1, 0, 0)), ((-0.018, 0, 0), (1, 0, 0)),
                     ((0, 0, -0.10), (0, 0, 1)), ((0, 0, -0.065), (0, 0, -1))], M["visor"], inset=0.003,
              depth=-0.006)
    if sport:
        hm.sweep_sec([(0, -0.10, 0.125), (0, -0.155, 0.085)], lib.rrect(0.11, 0.02, 0.008, 2), M["helmet"],
                     scl=lambda t: (1.0 - 0.3 * t, 1.0), up=(0, 0.6, 1))
    rb.merge(hm, Matrix.Translation(hc) @ hrot @ lib.scale(0.93, 0.93, 0.93), group="head")

    # Kollar
    for sx, s in ((-1, "L"), (1, "R")):
        sh0, sh1 = J[f"shoulder.{s}"]
        a, e = J[f"upper_arm.{s}"]
        _, w = J[f"forearm.{s}"]
        sh_in = sh1 + V((-sx * 0.05, 0, 0.01))
        pts = [sh_in, a, lerp(a, e, 0.35), lerp(a, e, 0.75), e, lerp(e, w, 0.3), lerp(e, w, 0.75), w]
        secs = [(0.13, 0.12), (0.125, 0.12), (0.11, 0.105), (0.092, 0.088), (0.088, 0.085), (0.094, 0.088),
                (0.075, 0.068), (0.062, 0.056)]
        ua, fa = f"upper_arm.{s}", f"forearm.{s}"
        gs = [mix(f"shoulder.{s}", ua, 0.3), mix(f"shoulder.{s}", ua, 0.6), {ua: 1}, {ua: 1}, mix(ua, fa, 0.5),
              {fa: 1}, {fa: 1}, {fa: 1}]
        tube(pts, secs, gs, TOP, up=(0, 0, 1), n=16)
        # Omuz ve dirsek koruması (aksan rengi; cruiser ceketinde yok)
        if style != "cruiser":
          tube([lerp(a, e, -0.05) + V((sx * 0.035, 0, 0.02)), lerp(a, e, 0.12) + V((sx * 0.045, 0, 0.015)),
              lerp(a, e, 0.28) + V((sx * 0.04, 0, 0.01))], [(0.05, 0.08), (0.06, 0.10), (0.04, 0.07)],
             [mix(f"shoulder.{s}", ua, 0.5), {ua: 1}, {ua: 1}], ACC, up=(sx, 0, 0), n=12)
        # Eldiven: bilek manşeti + elciği saran avuç
        h0, h1 = J[f"hand.{s}"]
        hd_ = (h1 - h0).normalized()
        tube([w - hd_ * 0.05, w + hd_ * 0.01], [(0.07, 0.065), (0.072, 0.066)], [{fa: 0.5, f"hand.{s}": 0.5}] * 2,
             M["glove"], up=(0, 0, 1), n=14)
        hq = hd_.to_track_quat("Y", "Z").to_matrix().to_4x4()
        rb.rbox(h0 + hd_ * 0.06, (0.085, 0.11, 0.05), M["glove"], rot=hq, bevel=0.022, segs=3,
                group=f"hand.{s}")
        rb.rbox(h0 + hd_ * 0.07 + (hq.to_3x3() @ V((0, 0, 0.028))), (0.07, 0.03, 0.012), ACC, rot=hq,
                bevel=0.005, segs=2, group=f"hand.{s}")  # boğum koruması

    # Bacaklar + botlar
    for sx, s in ((-1, "L"), (1, "R")):
        h, kn = J[f"thigh.{s}"]
        _, an = J[f"shin.{s}"]
        th, sn = f"thigh.{s}", f"shin.{s}"
        pts = [h + V((-sx * 0.02, 0, 0.02)), lerp(h, kn, 0.25), lerp(h, kn, 0.6), lerp(h, kn, 0.9), kn,
               lerp(kn, an, 0.2), lerp(kn, an, 0.5)]
        secs = [(0.18, 0.17), (0.175, 0.165), (0.15, 0.14), (0.12, 0.115), (0.115, 0.115), (0.112, 0.112),
                (0.105, 0.105)]
        gs = [mix("hips", th, 0.5), {th: 1}, {th: 1}, mix(th, sn, 0.25), mix(th, sn, 0.5), {sn: 1}, {sn: 1}]
        tube(pts, secs, gs, BOT, up=(0, 1, 0), n=16)
        # Diz koruması ve slaydırı
        kd = (kn - h).normalized()
        if style != "cruiser":
          tube([lerp(h, kn, 0.85) + V((sx * 0.03, 0.03, 0.03)), kn + V((sx * 0.035, 0.035, 0.03)),
              lerp(kn, an, 0.15) + V((sx * 0.03, 0.03, 0.02))], [(0.06, 0.08), (0.075, 0.10), (0.05, 0.06)],
             [mix(th, sn, 0.3), mix(th, sn, 0.5), {sn: 1}], ACC, up=(0, 1, 0), n=12)
        if sport:
            sl = kn + V((sx * 0.065, 0.0, -0.03))
            rb.rbox(sl, (0.02, 0.09, 0.07), M.get("slider", M["boot"]), rot=kd.to_track_quat("Z", "Y").to_matrix().to_4x4(),
                    bevel=0.008, segs=2, group=mix(th, sn, 0.5))
        # Bot konçu
        tube([lerp(kn, an, 0.42), lerp(kn, an, 0.7), an, an + V((0, 0, -0.04))],
             [(0.115, 0.115), (0.10, 0.10), (0.088, 0.095), (0.09, 0.10)], [{sn: 1}] * 4, M["boot"], up=(0, 1, 0),
             n=16)
        # Ayak (topuktan buruna)
        an2, toe = J[f"foot.{s}"]
        fd = (toe - an2)
        fdn = fd.normalized()
        fp = [an2 - fdn * 0.07 + V((0, 0, -0.04)), an2 + V((0, 0, -0.05)), an2 + fd * 0.6 + V((0, 0, -0.06)),
              toe + fdn * 0.05 + V((0, 0, -0.06))]
        tube(fp, [(0.085, 0.10), (0.095, 0.11), (0.09, 0.075), (0.05, 0.035)],
             [{sn: 0.5, f"foot.{s}": 0.5}, {f"foot.{s}": 1}, {f"foot.{s}": 1}, {f"foot.{s}": 1}], M["boot"],
             up=(0, 0, 1), n=16, offs=[0.0, 0.0, -0.005, -0.012])
        rb.rbox(toe + fdn * 0.03 + V((sx * 0.04, 0, -0.07)), (0.012, 0.05, 0.03), M.get("slider", M["boot"]),
                rot=fdn.to_track_quat("Y", "Z").to_matrix().to_4x4(), bevel=0.005, group=f"foot.{s}")
    rider = rb.build("Rider", pivot=Matrix.Identity(4), weighted=False)
    mod = rider.modifiers.new("Armature", "ARMATURE")
    mod.object = arm
    parent_keep(rider, arm)

    # ============ Pozlar ============
    bpy.context.view_layer.update()
    pose = arm.pose
    for pb in pose.bones:
        pb.rotation_mode = "QUATERNION"

    def upd():
        bpy.context.view_layer.update()

    def rest():
        for pb in pose.bones:
            pb.matrix_basis = Matrix.Identity(4)
        upd()

    def set_bone(name, head, tail):
        pb = pose.bones[name]
        b = pb.bone
        R = (b.tail_local - b.head_local).normalized().rotation_difference((tail - head).normalized())
        Mx = (R.to_matrix() @ b.matrix_local.to_3x3()).to_4x4()
        Mx.translation = head
        pb.matrix = Mx
        upd()

    def rot_world(name, axis, deg, pivot=None):
        pb = pose.bones[name]
        pv = pb.head.copy() if pivot is None else V(pivot)
        R = Matrix.Rotation(math.radians(deg), 4, axis)
        pb.matrix = Matrix.Translation(pv) @ R @ Matrix.Translation(-pv) @ pb.matrix
        upd()

    def move_world(name, delta):
        pb = pose.bones[name]
        Mx = pb.matrix.copy()
        Mx.translation += V(delta)
        pb.matrix = Mx
        upd()

    def steer_point(pt, deg):
        R = Matrix.Rotation(math.radians(deg), 4, AX)
        return HB + (R @ (V(pt) - HB))

    def solve_arms(steer_deg=0.0):
        for sx, s in ((-1, "L"), (1, "R")):
            g = steer_point(GRIP[s], steer_deg)
            sh = pose.bones[f"upper_arm.{s}"].head.copy()
            w = wrist_for(sh, g)
            el = two_bone(sh, UA, FO, w, sh + V((sx * 0.5, 0.1, -0.5)))
            set_bone(f"upper_arm.{s}", sh, el)
            set_bone(f"forearm.{s}", el, w)
            set_bone(f"hand.{s}", w, w + (g - w).normalized() * 0.12)

    def solve_leg(s, ankle, toe, pole_off):
        sx = -1 if s == "L" else 1
        hip = pose.bones[f"thigh.{s}"].head.copy()
        kn = two_bone(hip, TH, SH, V(ankle), hip + V(pole_off) * V((sx, 1, 1)))
        set_bone(f"thigh.{s}", hip, kn)
        set_bone(f"shin.{s}", kn, V(ankle))
        set_bone(f"foot.{s}", V(ankle), V(toe))

    def solve_legs(skip=()):
        for s in "LR":
            if s not in skip:
                solve_leg(s, *PEG[s], knee_pole)

    def key(frame):
        for pb in pose.bones:
            pb.keyframe_insert("rotation_quaternion", frame=frame)
            pb.keyframe_insert("location", frame=frame)

    def action(name, frames):
        act = bpy.data.actions.new(name)
        act.use_fake_user = True
        arm.animation_data_create()
        arm.animation_data.action = act
        for f, fn in frames:
            rest()
            fn()
            key(f)
        track = arm.animation_data.nla_tracks.new()
        track.name = name
        track.strips.new(name, 1, act)
        track.mute = True
        arm.animation_data.action = None
        rest()

    sport = style == "sport"
    smax = cfg.get("steer_max", 30.0)

    def ride(t):
        def fn():
            ph = 2 * math.pi * t
            rot_world("chest", "X", -1.2 * math.sin(ph))
            rot_world("head", "Z", 4 * math.sin(ph * 0.5 + 0.6))
            rot_world("head", "X", 1.5 * math.sin(ph + 1.0))
            solve_arms()
            solve_legs()
        return fn

    def steer_pose(deg):
        def fn():
            sgn = 1 if deg > 0 else -1
            rot_world("chest", "Z", 6 * sgn)
            rot_world("head", "Z", 12 * sgn)
            solve_arms(deg)
            solve_legs()
        return fn

    def lean_pose(sgn):  # sgn: -1 sol, +1 sağ
        def fn():
            if sport:
                # Virajın içine sarkma (hang-off): kalça içe kayar, iç diz açılır.
                move_world("hips", (0.11 * sgn, -0.02, -0.01))
                rot_world("hips", "Y", 16 * sgn)
                rot_world("chest", "Y", 6 * sgn)
                rot_world("chest", "Z", -8 * sgn)
                rot_world("head", "Y", -14 * sgn)
                inside = "R" if sgn > 0 else "L"
                solve_arms()
                solve_legs(skip=(inside,))
                solve_leg(inside, *PEG[inside], (1.4, 0.6, 0.1))
            else:
                move_world("hips", (0.035 * sgn, 0, -0.005))
                rot_world("hips", "Y", 9 * sgn)
                rot_world("chest", "Y", -3 * sgn)
                rot_world("head", "Y", -7 * sgn)
                rot_world("head", "Z", 8 * -sgn)
                solve_arms()
                solve_legs()
        return fn

    def tuck():
        k = 0.7 if sport else 1.0
        rot_world("spine", "X", -9 * k)
        rot_world("chest", "X", -10 * k)
        rot_world("head", "X", 14 * k + (6 if sport else 0))
        solve_arms()
        solve_legs()

    def foot_down():
        move_world("hips", (-0.02, 0, 0))
        rot_world("head", "Z", 8)
        solve_arms()
        solve_legs(skip=("L",))
        solve_leg("L", *[V(x) for x in cfg["foot_down"]], (0.5, 0.6, 0.2))

    def wheelie():
        # Ön kalkınca sürücü öne yüklenir, başı ufka bakar.
        rot_world("spine", "X", -6)
        rot_world("chest", "X", -10)
        rot_world("head", "X", 24)
        solve_arms()
        solve_legs()

    N = 60
    action("Ride", [(1 + i * 6, ride(i * 6 / N)) for i in range(N // 6 + 1)])
    action("Steer_L", [(1, steer_pose(smax)), (2, steer_pose(smax))])
    action("Steer_R", [(1, steer_pose(-smax)), (2, steer_pose(-smax))])
    action("Lean_L", [(1, lean_pose(-1)), (2, lean_pose(-1))])
    action("Lean_R", [(1, lean_pose(1)), (2, lean_pose(1))])
    action("Tuck", [(1, tuck), (2, tuck)])
    action("FootDown_L", [(1, foot_down), (2, foot_down)])
    action("Wheelie", [(1, wheelie), (2, wheelie)])
    bpy.context.scene.frame_start, bpy.context.scene.frame_end = 1, N + 1
    return arm, rider


def rider_mats(name, top, bottom, helmet, boot=(0.02, 0.02, 0.022), glove=(0.02, 0.02, 0.02), accent=None):
    """Deri tulum (hafif parlak), vernikli kask, aynalı koyu vizör."""
    mat = lib.mat
    return {
        "top": mat(f"Rider_{name}_Top", top, rough=0.42, coat=0.25, coat_rough=0.35),
        "bottom": mat(f"Rider_{name}_Bottom", bottom, rough=0.48, coat=0.2, coat_rough=0.4),
        "accent": mat(f"Rider_{name}_Accent", accent if accent else helmet, rough=0.4, coat=0.3, coat_rough=0.3),
        "glove": mat("Rider_Glove", glove, rough=0.55),
        "boot": mat(f"Rider_{name}_Boot", boot, rough=0.4, coat=0.3),
        "helmet": mat(f"Rider_{name}_Helmet", helmet, metal=0.2, rough=0.3, coat=1.0, coat_rough=0.02),
        "visor": mat("Rider_Visor", (0.01, 0.012, 0.016), metal=0.9, rough=0.03),
        "slider": mat("Rider_Slider", (0.5, 0.5, 0.52), metal=0.0, rough=0.5),
        "skin": mat("Rider_Skin", (0.62, 0.42, 0.31), rough=0.6),
    }
