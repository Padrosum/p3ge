# P3GE Veri Biçimleri (`world.json` ve `track.json`)

Tüm koordinatlar `three.js` dünya eksenindedir (`+X` doğu/sağ, `+Y` yukarı, `+Z` güney/geri). Dikdörtgenler `[x0, z0, x1, z1]` (köşe yuvarlatması varsa `[x0, z0, x1, z1, r0, r1, r2, r3]`) biçimindedir.

## `world.json` (`World`, `Ground`, `Traffic`, `Crowd`, `Minimap`)

Tüm alanlar isteğe bağlıdır; boş `{}` düz ve sınırsız bir zemin üretir.

```json
{
  "bounds": [-300, -300, 300, 300],
  "flat": [-300, -300, 300, 300],
  "solids": [[-50, -50, -10, -10, 5, 5, 5, 5]],
  "solid_curb": [true],
  "walls": [[-46, -46, -14, -14]],
  "parks": [],
  "trees": [[12.5, -8.0, 0.45]],
  "lots": [{ "id": 0, "name": "Alan 1", "rect": [0, 0, 20, 20], "center": [10, 10], "yaw": 0 }],
  "roads": [{ "a": [-100, 0], "b": [100, 0], "hw": 6, "boulevard": true }],
  "ribbons": [{ "pts": [[0, 0, 0], [50, 0, 4]], "hw": 5, "surf": ["asphalt"], "cap": [0, 0] }],
  "pads": [{ "c": [50, 0], "r": 18, "y": 4, "kind": "plaza" }],
  "offroad": [[-360, 326, 440, 505]],
  "tgrid": { "x": [-100, 0, 100], "z": [-100, 0, 100], "h": [0, 0, 0, 0, 5, 0, 0, 0, 0] },
  "segs": [{ "pts": [[0, 0], [40, 0]], "speed": 13, "next": [1], "node": 0, "approach": 0 }],
  "nodes": [{ "arms": 4, "offset": 0 }]
}
```

- `solids` + `solid_curb`: `true` olanlar kaldırım (üzerine çıkılabilir, `+0.15 m`), `false` olanlar katı engeldir.
- `walls`: binalar ve dikey duvarlar; kamera (`clampCamera`) ve araç (`collideBike`) bunlardan geçemez.
- `ribbons` + `pads`: şehir dışı eğimli yollar ve meydanlar; `Ground.at(x, z)` yükseklik ve yüzey (`asphalt`, `cobble`, `dirt`, `wood`) döndürür.
- `tgrid`: arazi ağı üçgenleriyle birebir eşleşen yükseklik ızgarası (`terrainAt`).
- `segs` + `nodes`: `Traffic` için yönlü şerit grafiği ve kavşak trafik ışığı kolları.

## `track.json` (`Track`, `Autopilot`)

Kapalı döngü rota:

```json
{
  "points": [[125, 0], [124.9, 2.0]],
  "half_width": 7.5,
  "asphalt": 8.5,
  "barrier": 9.0,
  "length": 644.2,
  "spawn": { "position": [125, 0, 0], "yaw": 3.14 }
}
```

`Track.locate(x, z)` en yakın rota noktasını, yanal sapmayı (`lateral`) ve teğet/normal vektörlerini verir.
