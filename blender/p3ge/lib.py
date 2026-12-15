"""P3GE Blender yardımcıları: bmesh ile kodla model kurma, malzeme, ebeveyn,
glTF dışa aktarma.

Eksenler (Blender): +Y ileri, +Z yukarı, +X sağ. glTF/three.js'e geçişte
(x, y, z) -> (x, z, -y): ileri -Z, yukarı +Y, sağ +X.
"""

import math
import os

import bmesh
import bpy
from mathutils import Matrix, Vector

V = Vector
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
ASSETS = os.environ.get("P3GE_ASSETS") or os.path.join(ROOT, "assets")


def reset():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.context.scene.render.fps = 30


def mat(name, color, metal=0.0, rough=0.5, emit=None, strength=1.0, coat=0.0,
        coat_rough=0.03, alpha=None, double=False, transmission=0.0):
    """Principled malzeme. coat>0 vernik katmanı (glTF clearcoat) ekler:
    boyalı kaporta, kask. alpha<1 saydam (cam, far camı)."""
    m = bpy.data.materials.get(name)
    if m:
        return m
    m = bpy.data.materials.new(name)
    try:
        m.use_nodes = True
    except Exception:
        pass
    b = m.node_tree.nodes.get("Principled BSDF")
    b.inputs["Base Color"].default_value = (*color, 1.0)
    b.inputs["Metallic"].default_value = metal
    b.inputs["Roughness"].default_value = rough
    if emit is not None:
        b.inputs["Emission Color"].default_value = (*emit, 1.0)
        b.inputs["Emission Strength"].default_value = strength
    if coat:
        b.inputs["Coat Weight"].default_value = coat
        b.inputs["Coat Roughness"].default_value = coat_rough
    if transmission:
        b.inputs["Transmission Weight"].default_value = transmission
    if alpha is not None:
        b.inputs["Alpha"].default_value = alpha
        try:
            m.surface_render_method = "BLENDED"
        except Exception:
            pass
    m.use_backface_culling = not double
    m.diffuse_color = (*color, 1.0)
    return m


def look(d, up="Y"):
    """+Z'yi d yönüne çeviren dönüş matrisi (4x4)."""
    return V(d).to_track_quat("Z", up).to_matrix().to_4x4()


def scale(sx, sy, sz):
    m = Matrix.Identity(4)
    m[0][0], m[1][1], m[2][2] = sx, sy, sz
    return m


def smooth_path(points, sub=4):
    """Catmull-Rom ile yumuşatılmış çoklu çizgi (uçlar korunur)."""
    p = [V(x) for x in points]
    if len(p) < 3:
        return p
    out = []
    ext = [p[0] * 2 - p[1]] + p + [p[-1] * 2 - p[-2]]
    for i in range(1, len(ext) - 2):
        p0, p1, p2, p3 = ext[i - 1], ext[i], ext[i + 1], ext[i + 2]
        for k in range(sub):
            t = k / sub
            t2, t3 = t * t, t * t * t
            out.append(
                0.5
                * (
                    2 * p1
                    + (-p0 + p2) * t
                    + (2 * p0 - 5 * p1 + 4 * p2 - p3) * t2
                    + (-p0 + 3 * p1 - 3 * p2 + p3) * t3
                )
            )
    out.append(p[-1])
    return out


def catmull(vals, sub):
    """Sayı demetleri listesini Catmull-Rom ile sıklaştırır (istasyonlar)."""
    p = [tuple(v) for v in vals]
    if len(p) < 3 or sub <= 1:
        return p
    ext = [tuple(2 * a - b for a, b in zip(p[0], p[1]))] + p + \
          [tuple(2 * a - b for a, b in zip(p[-1], p[-2]))]
    out = []
    for i in range(1, len(ext) - 2):
        p0, p1, p2, p3 = ext[i - 1], ext[i], ext[i + 1], ext[i + 2]
        for k in range(sub):
            t = k / sub
            t2, t3 = t * t, t * t * t
            out.append(tuple(0.5 * (2 * b + (-a + c) * t + (2 * a - 5 * b + 4 * c - d) * t2
                                    + (-a + 3 * b - 3 * c + d) * t3)
                             for a, b, c, d in zip(p0, p1, p2, p3)))
    out.append(p[-1])
    return out


def rrect(w, h, r=None, n=3):
    """Köşeleri yuvarlatılmış dikdörtgen kesit (merkezde, w x h), saat yönü
    tersine. Kiriş, salıncak, kol kesitleri için."""
    r = min(w, h) * 0.3 if r is None else min(r, w / 2 - 1e-4, h / 2 - 1e-4)
    pts = []
    for cx, cy, a0 in ((w / 2 - r, h / 2 - r, 0), (-w / 2 + r, h / 2 - r, 90),
                       (-w / 2 + r, -h / 2 + r, 180), (w / 2 - r, -h / 2 + r, 270)):
        for i in range(n + 1):
            a = math.radians(a0 + 90 * i / n)
            pts.append((cx + r * math.cos(a), cy + r * math.sin(a)))
    return pts


def ellipse(w, h, n=12):
    return [(w / 2 * math.cos(2 * math.pi * i / n), h / 2 * math.sin(2 * math.pi * i / n))
            for i in range(n)]


def ring2(y, top, bot, zs, wt, wb, nt, nb, seg=44):
    pts = []
    for i in range(seg):
        a = 2 * math.pi * i / seg
        c, s = math.cos(a), math.sin(a)
        f = (s + 1) / 2
        w = wb + (wt - wb) * f
        n = nb + (nt - nb) * f
        x = w * math.copysign(abs(c) ** (2 / n), c)
        h = (top - zs) if s > 0 else (zs - bot)
        z = zs + h * math.copysign(abs(s) ** (2 / n), s)
        pts.append((x, y, z))
    return pts

class Builder:
    """Tek bmesh'e malzeme dizinleriyle parça ekler; sonunda tek nesne olur.
    `group` verilirse parçanın köşeleri o kemik grubuna (ağırlık 1) yazılır."""

    def __init__(self):
        self.bm = bmesh.new()
        self.mats = []
        self.groups = []
        self.deform = self.bm.verts.layers.deform.verify()
        self.part = self.bm.faces.layers.int.new("part")
        self.nparts = 0

    def tag(self, verts):
        """Köşelerin yüzlerine yeni parça kimliği verir; kesme/boyama
        sonrası parçanın güncel yüzleri faces_of(kimlik) ile bulunur."""
        self.nparts += 1
        for f in {f for v in verts for f in v.link_faces}:
            f[self.part] = self.nparts
        return self.nparts

    def faces_of(self, pid):
        return [f for f in self.bm.faces if f[self.part] == pid]

    # --- kesme, boyama, oyuk ---
    def bisect(self, faces, co, no):
        """Yüzleri düzlemle böler; aynı bölgenin güncel yüzlerini döndürür."""
        pids = {f[self.part] for f in faces}
        geom = list(faces) + list({e for f in faces for e in f.edges}) + \
            list({v for f in faces for v in f.verts})
        bmesh.ops.bisect_plane(self.bm, geom=geom, plane_co=V(co), plane_no=V(no).normalized(),
                               dist=1e-5)
        return [f for f in self.bm.faces if f[self.part] in pids]

    def region(self, pid, planes, m=None, inset=0.0, depth=0.0, smooth=None):
        """planes [(nokta, normal)] yarı uzaylarının (normal tarafı) kesişimi
        içindeki yüzler. Önce sınırlar temizce kesilir. m verilirse boyanır;
        depth<0 ise yüzler içe gömülür (hava kanalı, panel)."""
        faces = self.faces_of(pid)
        for co, no in planes:
            faces = self.bisect(faces, co, no)

        def inside(f):
            c = f.calc_center_median()
            return all((c - V(co)).dot(V(no)) > 0 for co, no in planes)

        sel = [f for f in faces if inside(f)]
        if not sel:
            return []
        if inset or depth:
            res = bmesh.ops.inset_region(self.bm, faces=sel, thickness=inset, depth=depth,
                                         use_even_offset=True)
            walls = res["faces"]
            if m is not None:
                i = self._mi(m)
                for f in walls:
                    f.material_index = i
                    f.smooth = False
        if m is not None:
            i = self._mi(m)
            for f in sel:
                f.material_index = i
                if smooth is not None:
                    f.smooth = smooth
        return sel

    def paint(self, pid, planes, m):
        return self.region(pid, planes, m)

    def groove(self, pid, co, no, m, width=0.004, depth=0.003):
        """Panel arası çizgi: düzlem boyunca dar, içe basık, koyu şerit."""
        no = V(no).normalized()
        co = V(co)
        faces = self.faces_of(pid)
        faces = self.bisect(faces, co - no * width / 2, no)
        faces = self.bisect(faces, co + no * width / 2, no)
        strip = [f for f in faces if abs((f.calc_center_median() - co).dot(no)) < width / 2]
        i = self._mi(m)
        vs = {v for f in strip for v in f.verts}
        for f in strip:
            f.material_index = i
        for v in vs:
            if abs((v.co - co).dot(no)) < width / 2 - 1e-5:
                v.co -= v.normal * depth
        return strip

    def _add_bm(self, tmp, m, smooth=True, M=None, group=None):
        """Geçici bmesh'i (tek malzeme) ana bmesh'e kopyalar."""
        if M is not None:
            bmesh.ops.transform(tmp, matrix=M, verts=list(tmp.verts))
        vmap = {}
        for v in tmp.verts:
            vmap[v] = self.bm.verts.new(v.co)
        i = self._mi(m)
        for f in tmp.faces:
            try:
                nf = self.bm.faces.new([vmap[v] for v in f.verts])
            except ValueError:
                continue
            nf.material_index = i
            nf.smooth = smooth
        tmp.free()
        verts = list(vmap.values())
        if group:
            self.weight(verts, group if isinstance(group, dict) else {group: 1.0})
        return verts

    def rbox(self, c, size, m, rot=None, bevel=0.008, segs=2, group=None):
        """Kenarları pahlı kutu (sert yüzey parçaları: kapak, kaliper, ...)."""
        t = bmesh.new()
        bmesh.ops.create_cube(t, size=1.0)
        bmesh.ops.transform(t, matrix=scale(*size), verts=list(t.verts))
        bw = min(bevel, min(size) * 0.45)
        if bw > 0:
            bmesh.ops.bevel(t, geom=list(t.edges), offset=bw, segments=segs, profile=0.5,
                            affect="EDGES", clamp_overlap=True)
        R = rot if rot is not None else Matrix.Identity(4)
        return self._add_bm(t, m, True, Matrix.Translation(V(c)) @ R, group)

    def lathe(self, profile, c, m, seg=32, axis="X", smooth=True, group=None, rot=None,
              rfun=None):
        """profile [(eksen boyu, yarıçap)] eğrisini eksen etrafında döndürür.
        Yarıçapı 0 uçlar tek noktada kapanır. rfun(a, i) yarıçap çarpanı
        (dalgalı disk, dişli)."""
        bm = self.bm
        rings = []
        for i, (ax, r) in enumerate(profile):
            if r < 1e-6:
                rings.append([bm.verts.new((ax, 0, 0))])
                continue
            ring = []
            for j in range(seg):
                a = 2 * math.pi * j / seg
                rr = r * (rfun(a, i) if rfun else 1.0)
                ring.append(bm.verts.new((ax, rr * math.cos(a), rr * math.sin(a))))
            rings.append(ring)
        for r0, r1 in zip(rings, rings[1:]):
            if len(r0) == 1 and len(r1) == 1:
                continue
            for j in range(seg):
                k = (j + 1) % seg
                if len(r0) == 1:
                    bm.faces.new((r0[0], r1[k], r1[j]))
                elif len(r1) == 1:
                    bm.faces.new((r0[j], r0[k], r1[0]))
                else:
                    bm.faces.new((r0[j], r0[k], r1[k], r1[j]))
        verts = [v for r in rings for v in r]
        A = {"X": Matrix.Identity(4),
             "Y": Matrix.Rotation(math.radians(90), 4, "Z"),
             "Z": Matrix.Rotation(math.radians(-90), 4, "Y")}[axis]
        R = rot if rot is not None else Matrix.Identity(4)
        M = Matrix.Translation(V(c)) @ R @ A
        faces = list({f for v in verts for f in v.link_faces})
        bmesh.ops.recalc_face_normals(bm, faces=faces)
        return self._fin(verts, m, smooth, M, group)

    def sweep_sec(self, points, sec, m, scl=None, up=(0, 0, 1), caps=True, smooth=True,
                  group=None, sub=1):
        """Yol boyunca 2B kesit süpürür. sec [(yan, yukarı)] kapalı döngü;
        scl(t) -> (sx, sy) kesiti yol boyunca ölçekler (sivrilen kiriş)."""
        bm = self.bm
        pts = [V(p) for p in (smooth_path(points, sub) if sub > 1 else points)]
        n = len(pts)
        rings = []
        upv = V(up).normalized()
        for i, p in enumerate(pts):
            a = pts[max(i - 1, 0)]
            b = pts[min(i + 1, n - 1)]
            t = (b - a).normalized()
            u = (upv - t * upv.dot(t))
            if u.length < 1e-6:
                u = t.orthogonal()
            u.normalize()
            s = t.cross(u)
            sx, sy = scl(i / (n - 1)) if scl else (1, 1)
            rings.append([bm.verts.new(p + s * (x * sx) + u * (y * sy)) for x, y in sec])
        k = len(sec)
        faces = []
        for r0, r1 in zip(rings, rings[1:]):
            for j in range(k):
                q = (j + 1) % k
                faces.append(bm.faces.new((r0[j], r0[q], r1[q], r1[j])))
        cf = []
        if caps:
            cf = [bm.faces.new(list(reversed(rings[0]))), bm.faces.new(rings[-1])]
        bmesh.ops.recalc_face_normals(bm, faces=faces + cf)
        verts = [v for r in rings for v in r]
        self._fin(verts, m, smooth, None, group)
        for f in cf:
            f.smooth = False
        return verts

    def helix(self, p0, p1, R, wire, turns, m, seg=6, per_turn=14, group=None):
        """Amortisör yayı."""
        p0, p1 = V(p0), V(p1)
        d = p1 - p0
        Mx = Matrix.Translation(p0) @ look(d)
        n = int(turns * per_turn)
        pts = [Mx @ V((R * math.cos(2 * math.pi * turns * i / n), R * math.sin(2 * math.pi * turns * i / n),
                       d.length * i / n)) for i in range(n + 1)]
        return self.sweep(pts, wire, m, seg=seg, group=group)

    def merge(self, other, M=None, group=None):
        """Başka bir Builder'ın geometrisini (malzemeleriyle) bu bmesh'e
        kopyalar; M dönüşümüyle. Kask gibi yerel kurulan parçalar için."""
        ob = other.bm
        if M is not None:
            bmesh.ops.transform(ob, matrix=M, verts=list(ob.verts))
        vmap = {v: self.bm.verts.new(v.co) for v in ob.verts}
        for f in ob.faces:
            try:
                nf = self.bm.faces.new([vmap[v] for v in f.verts])
            except ValueError:
                continue
            nf.material_index = self._mi(other.mats[f.material_index])
            nf.smooth = f.smooth
        ob.free()
        verts = list(vmap.values())
        if group:
            self.weight(verts, group if isinstance(group, dict) else {group: 1.0})
        return verts

    def _mi(self, m):
        if m not in self.mats:
            self.mats.append(m)
        return self.mats.index(m)

    def weight(self, verts, groups):
        """groups: {ad: ağırlık}"""
        for name, w in groups.items():
            if name not in self.groups:
                self.groups.append(name)
            gi = self.groups.index(name)
            for v in verts:
                v[self.deform][gi] = w

    def _fin(self, verts, m, smooth, M=None, group=None, flat_axis=None):
        if M is not None:
            bmesh.ops.transform(self.bm, matrix=M, verts=verts)
        faces = {f for v in verts for f in v.link_faces}
        i = self._mi(m)
        for f in faces:
            f.material_index = i
            f.smooth = smooth
            if smooth and flat_axis is not None:
                f.normal_update()
                if abs(f.normal.dot(flat_axis)) > 0.98:
                    f.smooth = False
        if group:
            self.weight(verts, group if isinstance(group, dict) else {group: 1.0})
        return verts

    # --- ilkel parçalar ---
    def cyl(self, p0, p1, r0, r1=None, m=None, seg=12, caps=True,
            smooth=True, squash=(1, 1), group=None, up="Y"):
        p0, p1 = V(p0), V(p1)
        d = p1 - p0
        res = bmesh.ops.create_cone(
            self.bm, cap_ends=caps, cap_tris=False, segments=seg,
            radius1=r0, radius2=r0 if r1 is None else r1, depth=d.length)
        M = Matrix.Translation((p0 + p1) / 2) @ look(d, up) @ scale(*squash, 1)
        return self._fin(res["verts"], m, smooth, M, group,
                         d.normalized() if caps else None)

    def sphere(self, c, r, m, seg=12, rings=8, rot=None, sc=(1, 1, 1),
               smooth=True, group=None):
        res = bmesh.ops.create_uvsphere(self.bm, u_segments=seg,
                                        v_segments=rings, radius=r)
        R = rot if rot is not None else Matrix.Identity(4)
        M = Matrix.Translation(V(c)) @ R @ scale(*sc)
        return self._fin(res["verts"], m, smooth, M, group)

    def box(self, c, size, m, rot=None, group=None):
        res = bmesh.ops.create_cube(self.bm, size=1.0)
        R = rot if rot is not None else Matrix.Identity(4)
        M = Matrix.Translation(V(c)) @ R @ scale(*size)
        return self._fin(res["verts"], m, False, M, group)

    def torus(self, c, R, rx, rz, m, seg=32, mseg=10, axis="X", smooth=True,
              group=None):
        """Halka; kesiti eliptik (rx eksen yönünde, rz radyal). Ekseni X."""
        bm = self.bm
        rings = []
        for i in range(seg):
            a = 2 * math.pi * i / seg
            ring = []
            for j in range(mseg):
                b = 2 * math.pi * j / mseg
                rad = R + rz * math.cos(b)
                x = rx * math.sin(b)
                ring.append(bm.verts.new((x, rad * math.cos(a), rad * math.sin(a))))
            rings.append(ring)
        for i in range(seg):
            r0, r1 = rings[i], rings[(i + 1) % seg]
            for j in range(mseg):
                k = (j + 1) % mseg
                bm.faces.new((r0[j], r1[j], r1[k], r0[k]))
        verts = [v for r in rings for v in r]
        return self._fin(verts, m, smooth, Matrix.Translation(V(c)), group)

    def sweep(self, points, r, m, seg=8, smooth=True, caps=True, group=None):
        """Çoklu çizgi boyunca boru (paralel taşıma çerçevesi)."""
        bm = self.bm
        pts = [V(p) for p in points]
        tans = []
        for i in range(len(pts)):
            a = pts[max(i - 1, 0)]
            b = pts[min(i + 1, len(pts) - 1)]
            tans.append((b - a).normalized())
        n = tans[0].orthogonal().normalized()
        rings = []
        for i, p in enumerate(pts):
            t = tans[i]
            if i:
                n = (n - t * n.dot(t)).normalized()
            bnorm = t.cross(n)
            rings.append([bm.verts.new(p + (n * math.cos(2 * math.pi * j / seg)
                                            + bnorm * math.sin(2 * math.pi * j / seg)) * r)
                          for j in range(seg)])
        for i in range(len(rings) - 1):
            r0, r1 = rings[i], rings[i + 1]
            for j in range(seg):
                k = (j + 1) % seg
                bm.faces.new((r0[j], r0[k], r1[k], r1[j]))
        if caps:
            f0 = bm.faces.new(list(reversed(rings[0])))
            f1 = bm.faces.new(rings[-1])
        verts = [v for r in rings for v in r]
        self._fin(verts, m, smooth, None, group)
        if caps:
            f0.smooth = f1.smooth = False
        return verts

    def band(self, c, R, a0, a1, width, thick, m, n=16, group=None):
        """YZ düzleminde yay şeklinde şerit (çamurluk). Açılar +Y'den +Z'ye."""
        bm = self.bm
        rows = []
        for i in range(n + 1):
            a = math.radians(a0 + (a1 - a0) * i / n)
            row = []
            for rr in (R, R + thick):
                for x in (-width / 2, width / 2):
                    row.append(bm.verts.new((c[0] + x, c[1] + rr * math.cos(a),
                                             c[2] + rr * math.sin(a))))
            rows.append(row)  # iç-sol, iç-sağ, dış-sol, dış-sağ
        for i in range(n):
            a, b = rows[i], rows[i + 1]
            for q in ((0, 1), (3, 2), (2, 0), (1, 3)):
                bm.faces.new((a[q[0]], a[q[1]], b[q[1]], b[q[0]]))
        for row, rev in ((rows[0], False), (rows[-1], True)):
            q = [row[0], row[1], row[3], row[2]]
            bm.faces.new(list(reversed(q)) if rev else q)
        verts = [v for r in rows for v in r]
        return self._fin(verts, m, True, None, group)

    def loft(self, rings, m, caps=(True, True), smooth=True, group=None, closed=True):
        """Eş sayıda noktalı kesitleri sırayla birleştirir (kaporta, depo,
        sele). closed=False açık kesit (panel). Normaller dışa doğru."""
        bm = self.bm
        vr = [[bm.verts.new(V(p)) for p in r] for r in rings]
        faces = []
        n = len(vr[0])
        for i in range(len(vr) - 1):
            r0, r1 = vr[i], vr[i + 1]
            for j in range(n if closed else n - 1):
                k = (j + 1) % n
                faces.append(bm.faces.new((r0[j], r0[k], r1[k], r1[j])))
        if not closed:
            caps = (False, False)
        caps_f = []
        if caps[0]:
            caps_f.append(bm.faces.new(list(reversed(vr[0]))))
        if caps[1]:
            caps_f.append(bm.faces.new(vr[-1]))
        bmesh.ops.recalc_face_normals(bm, faces=faces + caps_f)
        verts = [v for r in vr for v in r]
        self._fin(verts, m, smooth, None, group)
        for f in caps_f:
            f.smooth = False
        return verts

    def poly(self, verts_xyz, faces, m, smooth=False, group=None):
        vs = [self.bm.verts.new(p) for p in verts_xyz]
        for f in faces:
            self.bm.faces.new([vs[i] for i in f])
        return self._fin(vs, m, smooth, None, group)

    def build(self, name, pivot=None, parent=None, weighted=True, sharp=48):
        """Nesneyi oluşturur. pivot (4x4, dünya) nesnenin orijini ve
        yönelimidir; geometri ona göre yerel koordinata çevrilir."""
        if pivot is not None:
            bmesh.ops.transform(self.bm, matrix=pivot.inverted(),
                                verts=list(self.bm.verts))
        me = bpy.data.meshes.new(name)
        self.bm.normal_update()
        self.bm.to_mesh(me)
        self.bm.free()
        for m in self.mats:
            me.materials.append(m)
        ob = bpy.data.objects.new(name, me)
        bpy.context.scene.collection.objects.link(ob)
        for g in self.groups:
            ob.vertex_groups.new(name=g)
        if weighted:
            # Keskin kenarlar açıdan; büyük düz yüzler pahlı kenarlara rağmen
            # düz görünsün diye alan ağırlıklı normaller (glTF'e özel normal).
            me.set_sharp_from_angle(angle=math.radians(sharp))
            mod = ob.modifiers.new("WN", "WEIGHTED_NORMAL")
            mod.keep_sharp = True
            mod.weight = 50
            bpy.context.view_layer.objects.active = ob
            with bpy.context.temp_override(object=ob, active_object=ob):
                bpy.ops.object.modifier_apply(modifier="WN")
        if pivot is not None:
            ob.matrix_world = pivot
        if parent is not None:
            parent_keep(ob, parent)
        return ob


def empty(name, loc=(0, 0, 0), rot=None, parent=None, size=0.1):
    ob = bpy.data.objects.new(name, None)
    ob.empty_display_size = size
    bpy.context.scene.collection.objects.link(ob)
    M = Matrix.Translation(V(loc))
    if rot is not None:
        M = M @ rot
    ob.matrix_world = M
    if parent is not None:
        parent_keep(ob, parent)
    return ob


def parent_keep(child, parent):
    bpy.context.view_layer.update()
    mw = child.matrix_world.copy()
    child.parent = parent
    child.matrix_parent_inverse = Matrix.Identity(4)
    child.matrix_world = mw


def descendants(ob):
    out = [ob]
    for c in ob.children:
        out += descendants(c)
    return out


def export_glb(root, path, animations=False, draco=False):
    if os.environ.get("P3GE_NO_DRACO") == "1":
        draco = False
    bpy.ops.object.select_all(action="DESELECT")
    for o in descendants(root):
        o.select_set(True)
    bpy.context.view_layer.objects.active = root
    bpy.ops.export_scene.gltf(
        filepath=path,
        export_format="GLB",
        use_selection=True,
        export_yup=True,
        export_apply=False,
        export_lights=False,
        export_cameras=False,
        export_extras=True,
        export_animations=animations,
        export_animation_mode="ACTIONS",
        export_skins=True,
        export_def_bones=False,
        export_optimize_animation_size=True,
        export_anim_slide_to_zero=True,
        export_force_sampling=True,
        export_image_format="AUTO",
        export_draco_mesh_compression_enable=draco,
        export_draco_mesh_compression_level=7,
        export_draco_position_quantization=14,
        export_draco_normal_quantization=10,
        export_draco_texcoord_quantization=12,
        export_draco_color_quantization=10,
        export_draco_generic_quantization=12,
    )
    print("YAZILDI", path, os.path.getsize(path) // 1024, "KB")
