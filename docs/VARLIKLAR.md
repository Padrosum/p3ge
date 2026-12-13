# P3GE Varlık ve Blender Kuralları

P3GE, elle düzenlenmiş `.blend` dosyaları yerine Python betikleriyle (`blender/p3ge/lib.py`) üretilen glTF/GLB varlıklarını temel alır.

## Koordinat eksenleri

- **Blender:** `+Y` ileri, `+Z` yukarı, `+X` sağ.
- **glTF / three.js:** `-Z` ileri, `+Y` yukarı, `+X` sağ (`(x, y, z) -> (x, z, -y)`).

## Araç GLB hiyerarşisi (`Vehicle`)

`engine/vehicle/vehicle.js` aşağıdaki düğüm adlarını ve `userData` (glTF `extras`) alanlarını bekler:

- Kök nesne (`root["p3ge"] = 1`):
  - `wheelbase` (float, m)
  - `wheel_radius_front`, `wheel_radius_rear` (float, m)
  - `steer_max_deg` (float, derece)
  - `collide_r` (float, çarpışma yarıçapı, isteğe bağlı)
  - `quad` (1 ise 4 tekerli ATV / araba kipi)
  - `car` (1 ise devrilmez, üç çemberle çarpışır ve `dent`/`repair` destekler)
- Alt düğümler:
  - `Steer`: gidon/direksiyon ekseni (yerel ekseni etrafında döner)
  - 2 tekerli araçta: `Wheel_Front`, `Wheel_Rear`
  - 4 tekerli (`quad`) araçta: `Knuckle_L`, `Knuckle_R`, `Wheel_FL`, `Wheel_FR`, `Wheel_Rear`
  - `Body` (arabalarda hasar ezilmesi için)
- İsteğe bağlı sürücü animasyon klipleri (`blender/p3ge/rider.py`):
  - `Ride` (temel döngü)
  - Eklemeli katmanlar: `Steer_L`, `Steer_R`, `Lean_L`, `Lean_R`, `Tuck`, `FootDown_L`, `Wheelie`

## Prosedürel doku ve çimen eşleştirmesi

`detailWorld()` (`engine/render/textures.js`) ve `Grass` (`engine/render/grass.js`) sahne içindeki mesh/malzeme adlarını eşleştirir:

- Malzeme adları: `Asphalt`, `Road`, `Sidewalk`, `Cobble`, `Gravel`, `Concrete`, `Grass`, `Terrain_Grass`, `Terrain_Dry`, `Terrain_Rock`, `Terrain_Sand`, `Terrain_Snow`, `Dirt`, `Roof`, `Leaves`, `Bark`, `StoneWall`, `Wood`.
- `Grass` nesnesi `Grass`, `Terrain_Grass` ve `Terrain_Dry` malzemeli üçgenlere kamera çevresinde 12 m'lik önbellekli parçalarda çimen sapı eker.

## `p3ge/lib.py` yardımcıları

- `Builder`: bmesh tabanlı `box`, `rbox`, `cyl`, `tube`, `lathe`, `sweep_sec`, `region`/`paint`/`groove` ve alan ağırlıklı normal üretimi.
- `export_glb(root, path, animations=False, draco=False)`: `P3GE_ASSETS` ortam değişkeni ayarlıysa hedef klasör olarak onu kullanır.
