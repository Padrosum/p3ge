"""Dışa aktarılan GLB'leri içe alıp önizleme çeker (renders/).

blender -b -P blender/preview.py -- chopper | zx6r | ... | city
"""

import math
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import bpy  # noqa: E402
from mathutils import Vector  # noqa: E402

import lib  # noqa: E402

what = sys.argv[sys.argv.index("--") + 1] if "--" in sys.argv else "chopper"
OUT = os.path.join(lib.ROOT, "renders")
os.makedirs(OUT, exist_ok=True)

lib.reset()
sc = bpy.context.scene
sc.render.engine = "BLENDER_EEVEE"
sc.render.resolution_x, sc.render.resolution_y = 1280, 800
sc.render.film_transparent = False
sc.view_settings.view_transform = "AgX"
sc.view_settings.look = "AgX - Punchy"

world = bpy.data.worlds.new("W")
sc.world = world
try:
    world.use_nodes = True
except Exception:
    pass
bg = world.node_tree.nodes["Background"]


def sky(color, strength, horizon=None):
    """Ufuktan tepeye degrade gökyüzü (krom yansıması için)."""
    nt = world.node_tree
    bg.inputs[1].default_value = strength
    tc = nt.nodes.new("ShaderNodeTexCoord")
    sep = nt.nodes.new("ShaderNodeSeparateXYZ")
    ramp = nt.nodes.new("ShaderNodeValToRGB")
    nt.links.new(tc.outputs["Generated"], sep.inputs[0])
    nt.links.new(sep.outputs["Z"], ramp.inputs[0])
    nt.links.new(ramp.outputs[0], bg.inputs[0])
    el = ramp.color_ramp.elements
    el[0].position, el[1].position = 0.45, 0.75
    el[0].color = (0.08, 0.07, 0.07, 1)
    el[1].color = (*color, 1)
    mid = el.new(0.52)
    mid.color = (*(horizon or color), 1)


def sun(rot, energy, color=(1, 0.85, 0.7)):
    d = bpy.data.lights.new("Sun", "SUN")
    d.energy = energy
    d.color = color
    d.angle = math.radians(3)
    o = bpy.data.objects.new("Sun", d)
    sc.collection.objects.link(o)
    o.rotation_euler = [math.radians(a) for a in rot]
    return o


def camera(loc, target, lens=50):
    c = bpy.data.cameras.new("Cam")
    c.lens = lens
    c.clip_end = 3000
    o = bpy.data.objects.new("Cam", c)
    sc.collection.objects.link(o)
    o.location = loc
    d = Vector(target) - Vector(loc)
    o.rotation_euler = d.to_track_quat("-Z", "Y").to_euler()
    sc.camera = o
    return o


def shot(name):
    want = os.environ.get("PMG_SHOTS")
    if want and not any(name.endswith("_" + w) or name == w for w in want.split(",")):
        return
    sc.render.filepath = os.path.join(OUT, name + ".png")
    bpy.ops.render.render(write_still=True)
    print("RESIM", sc.render.filepath)


def imp(fname):
    bpy.ops.import_scene.gltf(filepath=os.path.join(lib.ASSETS, fname))
    return {o.name: o for o in bpy.context.selected_objects}


def play(arm, action_name, frame=1):
    act = bpy.data.actions[action_name]
    arm.animation_data_create()
    arm.animation_data.action = act
    if hasattr(arm.animation_data, "action_suitable_slots") and arm.animation_data.action_suitable_slots:
        arm.animation_data.action_slot = arm.animation_data.action_suitable_slots[0]
    sc.frame_set(frame)


if what != "city":
    objs = imp(f"{what}.glb")
    sc.render.resolution_x, sc.render.resolution_y = 960, 600
    sky((0.35, 0.5, 0.8), 1.0, (0.95, 0.85, 0.75))
    sun((50, 0, 140), 4.0)
    me = bpy.data.meshes.new("Ground")
    import bmesh
    bm = bmesh.new()
    bmesh.ops.create_grid(bm, x_segments=1, y_segments=1, size=20)
    bm.to_mesh(me)
    g = bpy.data.objects.new("Ground", me)
    me.materials.append(lib.mat("G", (0.18, 0.18, 0.19), rough=0.8))
    sc.collection.objects.link(g)
    arm = objs["Rider_Armature"]
    steer = objs["Steer"]
    play(arm, "Ride")
    camera((3.2, 2.6, 1.35), (0, 0, 0.75), 50)
    shot(f"{what}_34")
    camera((4.2, 0.0, 0.85), (0, 0, 0.72), 55)
    shot(f"{what}_yan")
    # Sola dönüş: gidon 30° + Steer_L pozu; eller elcikte mi?
    q0 = steer.rotation_quaternion.copy()
    from mathutils import Quaternion
    root = [o for o in objs.values() if o.name.startswith("PMG_")][0]
    smax = root.get("steer_max_deg", 30.0)
    steer.rotation_quaternion = q0 @ Quaternion((0, 0, 1), math.radians(smax))
    play(arm, "Steer_L")
    camera((1.6, 2.4, 2.4), (0, 0.1, 1.1), 45)
    shot(f"{what}_direksiyon")
    steer.rotation_quaternion = q0
    play(arm, "FootDown_L")
    camera((-3.0, 1.8, 1.1), (0, 0, 0.6), 50)
    shot(f"{what}_ayak")
    # Sağa yatış: motor 40° yatık, sürücü içe sarkar
    root.rotation_mode = "XYZ"
    root.rotation_euler = (0, math.radians(40), 0)
    play(arm, "Lean_R")
    camera((0.3, 4.2, 1.0), (0, 0, 0.6), 45)
    shot(f"{what}_viraj")
    # Ön kaldırma: arka aks etrafında 35°
    root.rotation_euler = (math.radians(35), 0, 0)
    wb = root.get("wheelbase", 1.4)
    rr = root.get("wheel_radius_rear", 0.32)
    import mathutils
    pivot = Vector((0, -wb / 2, 0))
    root.location = pivot - mathutils.Matrix.Rotation(math.radians(35), 3, "X") @ pivot
    play(arm, "Wheelie")
    camera((4.2, 0.4, 1.1), (0, -0.2, 0.9), 50)
    shot(f"{what}_wheelie")
else:
    objs = imp("city.glb")
    sky((0.25, 0.32, 0.6), 1.6, (1.0, 0.55, 0.3))
    sun((74, 0, 235), 4.0, (1, 0.62, 0.38))
    sc.render.resolution_x, sc.render.resolution_y = 1280, 720
    import json
    tr = json.load(open(os.path.join(lib.ASSETS, "track.json")))
    # three.js (x, y, z) -> Blender (x, -z, y)
    pts = [Vector((p[0], -p[1], 0)) for p in tr["points"]]
    sp = Vector((tr["spawn"]["position"][0], -tr["spawn"]["position"][2], 0))
    fwd = (pts[4] - pts[0]).normalized()
    camera(sp - fwd * 22 + Vector((0, 0, 2.4)), sp + fwd * 30 + Vector((0, 0, 4.0)), 26)
    shot("sehir_pist")
    i = len(pts) // 3
    camera(pts[i] + Vector((0, 0, 1.6)), pts[i + 6] + Vector((0, 0, 1.4)), 28)
    shot("sehir_viraj")
    camera((380, -420, 300), (0, 0, 0), 40)
    shot("sehir_kus")
