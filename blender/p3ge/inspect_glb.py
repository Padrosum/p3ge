"""GLB içeriğini özetler: düğümler, ağlar, iskelet, animasyonlar, boyut."""
import json, struct, sys
for path in sys.argv[1:]:
    data = open(path, "rb").read()
    n = struct.unpack_from("<I", data, 12)[0]
    g = json.loads(data[20:20 + n])
    print(f"== {path}: {len(data)//1024} KB")
    nodes = g["nodes"]
    def walk(i, d=0):
        nd = nodes[i]
        tag = " [mesh]" if "mesh" in nd else (" [skin]" if "skin" in nd else "")
        if d < 3 or "mesh" in nd:
            print("  " * d + "- " + nd.get("name", "?") + tag)
        for c in nd.get("children", []):
            if not nodes[c].get("name", "").startswith(("hips","spine","chest","neck","head","shoulder","upper","fore","hand","thigh","shin","foot")):
                walk(c, d + 1)
    for s in g["scenes"]:
        for r in s["nodes"]:
            walk(r)
    for sk in g.get("skins", []):
        print("  iskelet:", len(sk["joints"]), "kemik")
    for a in g.get("animations", []):
        print("  anim:", a["name"], len(a["channels"]), "kanal")
    print("  malzeme:", len(g.get("materials", [])), "ağ:", len(g["meshes"]), "doku:", len(g.get("images", [])))
