# P3GE — Padros' 3D Game Engine

Tarayıcıda ve mobilde **derleme/paketleyici olmadan** çalışan, `three.js` + kodla üretilen **Blender** varlık hattına dayalı açık kaynaklı 3B web oyun motoru.

Maganda Motoriçe (PMG) projesinden bağımsız, yeniden kullanılabilir altyapı olarak ayrıştırılmıştır. Bu motorla yapılan oyun: [Maganda Motoriçe](https://motoricem.org/).

[![Bir kahve ısmarla](https://img.shields.io/badge/Bir%20kahve%20%C4%B1smarla-buymeacoffee.com%2Fpadrosum-ffd400?logo=buymeacoffee&logoColor=black)](https://buymeacoffee.com/padrosum)

## Öne çıkanlar

- **Sıfır derleme aracı:** Düz ES modülleri + `importmap` + gömülü `three.js` (r187) ve Draco çözücüsü. `npm install` veya bundler gerekmez.
- **Uygulama çekirdeği (`createApp`):** ACESFilmic ton eşleme, prosedürel gökyüzü + PMREM yansıma ortamı, güneş gölgesi, masaüstünde isteğe bağlı MSAA HDR + GTAO + yarı çözünürlüklü Bloom, FPS'e göre otomatik grafik kademesi (`low`/`med`/`high`) ve mobilde dinamik `pixelRatio`.
- **Mobil öncelikli yatay düzlem (`platform/orient.js`):** Telefon dik tutulsa da `#app` CSS ile 90° döndürülür; `pt()`/`rect()` dokunmaları oyun düzlemine çevirir, iOS hareket sensörüyle tutuş yönünü algılar.
- **Araç fiziği (`vehicle/`):** Yatış yaylı motosiklet (ön kaldırma tork dengesi + devrilme), 4 tekerli ATV (`quad`), araba hasar/ezilme (`dent`/`repair`), vites/devir, WebAudio ateşleme sentezi (`EngineSound`), otopilot (`Autopilot`), yüzey kiri/köpük/ıslaklık gölgelendiricisi (`Dirt`).
- **Dünya ve yaşam (`world/`):** Yuvarlatılmış dikdörtgen ve dairesel çarpışma ızgaraları, yükselti ızgaralı arazi + yol şeritleri (`World`, `Ground`), kapalı pist izleyici (`Track`), IDM akıllı sürücü modelli ve kavşak ışıklı `InstancedMesh` trafik (`Traffic`), konuşma balonlu yaya kalabalığı (`Crowd`, `Bubbles`).
- **Görsel ve fizik (`render/`, `physics/`, `audio/`, `ui/`):** Prosedürel PBR triplanar dokular (`detailWorld`), rüzgârda sallanan `InstancedMesh` çimen (`Grass`), parçacık havuzları + lastik izi + hız çizgileri (`Fx`), eklemli ragdoll (`Ragdoll`), WebAudio efekt sentezi (`Sfx`), Web Speech API (`voice`), dairesel küçük harita ve yakınlaştırılabilir büyük harita (`Minimap`, `BigMap`), hazır dokunmatik kontroller (`mountTouchControls`).
- **Blender varlık hattı (`blender/p3ge/`):** Elle `.blend` tutmadan Python `bmesh` betikleriyle (`Builder`, `parts`, 19 kemikli IK `rider`) tekrar üretilebilir `.glb` (Draco destekli) üretimi.

## Hızlı başlangıç

```bash
python3 tools/serve.py
```

Tarayıcıda `http://localhost:8080/examples/drive/` adresini açın. Aynı ağdaki telefondan denemek için:

```bash
python3 tools/serve.py --lan
```

**Örnek sahne kısayolları:** `W/A/S/D` veya ok tuşları sürüş, `Boşluk` ön kaldırma, `V` Chopper ↔ ATV değişimi, `C` takip/vitrin kamerası, `P` otopilot, `R` sıfırla; fare/dokunmayla serbest bakış.

## Depo düzeni

```text
engine/
  index.js              Tek giriş noktası (tüm modüller)
  core/app.js           createApp: çizici, gökyüzü, PMREM, son işlem, döngü, GLTF
  camera/chase-camera.js Takip, serbest bakış ve vitrin kamerası
  platform/orient.js    Dik ekranda yatay zorlama, iOS sensörü, koordinat çevirisi
  input/input.js        Klavye, sürükle/düğme/eğim dokunmatik girdi
  vehicle/              Vehicle, EngineSound, Autopilot, Dirt
  world/                World, Ground, Track, Traffic, Crowd, Bubbles
  render/               detailWorld (PBR dokular), Grass, Fx
  physics/ragdoll.js    Eklemli sürücü ragdoll fiziği
  audio/                Sfx (WebAudio sentez), voice (Web Speech API)
  ui/                   p3ge.css, touch-controls.js, Minimap, BigMap
blender/
  p3ge/                 lib.py (Builder, export_glb), parts.py, rider.py, preview.py
  examples/             chopper.py, atv.py, cars.py
examples/drive/         Çalışan sürüş örneği (Chopper + ATV + oval pist)
vendor/three/           Gömülü three.js r187 + eklentiler + Draco
tools/                  serve.py, cdp.py, smoke.py, sheet.py
docs/                   VARLIKLAR.md, BICIMLER.md
```

## Blender varlıklarını yeniden üretme

```bash
P3GE_ASSETS="$PWD/examples/drive/assets" blender -b -P blender/examples/chopper.py
P3GE_ASSETS="$PWD/examples/drive/assets" blender -b -P blender/examples/atv.py
```

Model hiyerarşisi ve adlandırma kuralları için [docs/VARLIKLAR.md](docs/VARLIKLAR.md), dünya/pist JSON biçimleri için [docs/BICIMLER.md](docs/BICIMLER.md) dosyalarına bakın.

## Başsız doğrulama (smoke test)

```bash
python3 tools/smoke.py
```

Masaüstünde Chopper ve ATV otopilot sürüşünü, prosedürel dokuları, vitrin kamerasını ve dik mobil ekranda otomatik yatay döndürmeyi başsız Chrome (SwiftShader) üzerinden test eder; iş bitince geçici sunucuyu kapatır.

## Destek

P3GE ücretsiz ve açık kaynak. İşine yaradıysa geliştiriciye bir kahve ısmarlayabilirsin: https://buymeacoffee.com/padrosum

## Lisans

MIT — ayrıntılar için [LICENSE](LICENSE). `vendor/three/` üçüncü parti MIT lisansıyla, `examples/drive/fonts/` OFL ile gelir.
