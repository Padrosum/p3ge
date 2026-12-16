# P3GE — Padros' 3D Game Engine Teknik Referans

<p align="center">
  <img src="assets/p3ge-logo.png" alt="P3GE Logo" width="140" />
</p>

**P3GE (Padros' 3D Game Engine)**; tarayıcıda ve mobilde çalışan, **Rust + WebAssembly + WebGPU (`wgpu` / WGSL)** birincil çizicili, dahili **saf-MIT WebGL2** yedekli, 7 panelli tarayıcı içi görsel editöre ve statik `.zip` oyun dışa aktarıcısına sahip, **katı MIT lisanslı** modüler bir 3B oyun motoru ve geliştirme araç setidir.

> **Depo kuralı:** P3GE yalnızca motor ve araç deposudur. Oyun kodları (`P-Drive`, `PCG` vb.) kendi bağımsız depolarında yaşar ve motora `p3ge` git/path bağımlılığıyla bağlanır. Yeni bağımsız oyun açmak için `tools/new_game.py`, kısa kod tarifleri için [docs/GUIDE.md](GUIDE.md) kullanılır.

---

## 1. Mimari Genel Bakış

P3GE, tek bir çatı crate (`p3ge`) altında birleşen **14 bağımsız Rust workspace crate'i**, **5 WGSL shader modülü**, **tarayıcı-yerli görsel editör** ve **Blender Python (`bmesh`) varlık üretim hattından** oluşur.

```mermaid
flowchart TD
    Game["Bağımsız Oyun Deposu (p3ge::prelude::*)"] --> Umbrella["crates/p3ge (Çatı Crate)"]
    Umbrella --> Web["p3ge-web (AppRunner, SaveStore, HUD, WASM Köprüsü)"]
    Umbrella --> Core["p3ge-core (60Hz Clock, InputState, ActionMap, GameFlow)"]
    Umbrella --> Scene["p3ge-scene (SceneGraph, Frustum, ChaseCamera, CameraRig, Manifest)"]
    Umbrella --> Renderer["p3ge-renderer (WebGPU HDR+CSM / Saf-MIT WebGL2)"]
    Umbrella --> Physics["p3ge-physics (CharacterController, RigidWorld, Body, RiderRagdoll)"]
    Umbrella --> Assets["p3ge-assets (glTF/GLB Yükleyici & Blender Sözleşme Doğrulayıcı)"]
    Umbrella --> Anim["p3ge-animation (StateMachine, CpuSkinner, RiderAnimator, Cutscene)"]
    Umbrella --> World["p3ge-world (World, Ground, RectGrid, TerrainGrid, Track)"]
    Umbrella --> Audio["p3ge-audio (Motor Sentezi, SoundBank, 3B PannerNode, Radyo, TTS)"]
    Umbrella --> Optional["İsteğe Bağlı Tür Modülleri: p3ge-vehicle · p3ge-ai"]
    Editor["editor/p3ge-editor + editor/web (--features editor)"] -. "0 bayt runtime sızıntısı" .-> Web
```

### Temel Tasarım İlkeleri
1. **Katı MIT Lisans Politikası:** Tüm `wasm32-unknown-unknown` ve host bağımlılık grafiği `tools/audit_licenses.py` ile otomatik denetlenir (`65` üçüncü parti crate, **0 Apache-2.0-only**, **0 GPL/LGPL/MPL**).
2. **Editör/Runtime Ayrımı:** `p3ge-editor` yalnızca `--features editor` ile ayrı `editor/web/pkg/` derlemesine girer; dışa aktarılan oyun paketlerinde **0 bayt** editör kodu bulunur.
3. **Tür Bağımsızlık:** Çekirdek araçlar (`P3geGame`, `InputState`, `CameraRig`, `CharacterController`, `AtmosphereConfig`, `AudioEngine`, `GameFlow`, `SaveStore`) araç/yarış bağımlılığı olmadan her 3B oyun türünde çalışır; `p3ge-vehicle` ve `p3ge-ai` isteğe bağlı eklentilerdir.
4. **Deterministik 60 Hz Sabit Adım:** Simülasyon yenileme hızından bağımsız `FixedTimestep(60.0)` biriktiricisiyle çalışır; `Mulberry32` PRNG ve başsız `stepFixed(n)` API'si ile tarayıcı testleri deterministiktir.

---

## 2. Workspace Crate Haritası (14 Crate)

| Crate | Konum | Sorumluluk | Öne Çıkan Türler & API |
|---|---|---|---|
| `p3ge` | `crates/p3ge` | Tek girişli çatı crate (`p3ge::prelude::*`) | Tüm alt modüllerin ve temel tiplerin yeniden ihracı |
| `p3ge-math` | `crates/p3ge-math` | Sağ-elli 3B matematik & matris yardımcıları (`glam`) | `Vec3`, `Quat`, `Mat3`, `Mat4`, `wrap_angle`, `perspective_rh_webgpu`, `perspective_rh_gl`, `look_at_rh` |
| `p3ge-core` | `crates/p3ge-core` | Çekirdek döngü, girdi, oyun akışı, PRNG, telemetri (0 dış bağımlılık) | `FixedTimestep`, `Mulberry32`, `FrameMetrics`, `RuntimeStatus`, `InputState`, `ActionMap`, `GameState`, `GameFlow`, `Timer`, `Cooldown`, `ScoreTracker` |
| `p3ge-assets` | `crates/p3ge-assets` | glTF 2.0 / GLB ayrıştırıcı ve Blender sözleşme doğrulayıcısı | `load_glb_bytes`, `LoadedGlb`, `MaterialAsset`, `SkinAsset`, `AnimationClipAsset`, `CameraAsset`, `validate_vehicle_asset` |
| `p3ge-scene` | `crates/p3ge-scene` | Sahne grafiği, frustum eleme, kameralar, paylaşılan proje şeması | `SceneGraph`, `NodeId`, `Transform`, `Frustum`, `ChaseCamera`, `CameraRig` (5 kip), `ProjectManifest`, `SceneDocument`, `SceneEntity`, `EntityKind` |
| `p3ge-world` | `crates/p3ge-world` | Statik dünya, arazi ızgarası, kaldırım/duvar çarpışması, pist | `World`, `WorldData`, `Ground`, `RectGrid`, `TreeGrid`, `TerrainGrid`, `Track`, `CURB_HEIGHT (0.15m)` |
| `p3ge-physics` | `crates/p3ge-physics` | Kapsül karakter, dinamik katı cisimler, tetikleyiciler, ragdoll'lar | `CharacterController`, `RigidWorld`, `RigidBody`, `TriggerVolume`, `Body` (15 eklem Verlet), `RiderRagdoll` (19 kemik, 120 Hz), `SpatialHashGrid`, `PhysicsDebugDraw` |
| `p3ge-animation` | `crates/p3ge-animation` | Anahtar kare örnekleme, durum makinesi, CPU skinning, ara sahneler | `AnimationStateMachine`, `SpringVec3`, `CpuSkinner`, `RiderAnimator` (7 eklemeli katman), `CutscenePlayer` |
| `p3ge-renderer` | `crates/p3ge-renderer` | WebGPU HDR/CSM + saf-MIT WebGL2 çizici, doku, atmosfer, çimen, FX | `SceneRenderer`, `MeshHandle`, `SceneInstance`, `TextureHandle`, `AtmosphereConfig`, `WeatherKind`, `QualityTier`, `GrassSystem`, `FxSystem`, `build_decal_batch_geometry` |
| `p3ge-audio` | `crates/p3ge-audio` | WebAudio motor sentezi, ses bankası, 3B uzamsal ses, radyo, TTS | `AudioEngine`, `ListenerPose`, `SpatialParams`, `Radio`, `compute_engine_synth`, `compute_spatial_attenuation` |
| `p3ge-vehicle` | `crates/p3ge-vehicle` | İki katmanlı araç fiziği & deterministik göçük sistemi | `Vehicle`, `VehicleSpec`, `PhysicsModel::LegacyCompat`, `PhysicsModel::DynamicSim`, `DentableBody`, `VehicleRigHandles` |
| `p3ge-ai` | `crates/p3ge-ai` | IDM trafik, yaya kalabalığı ve otopilot | `Traffic` (kavşak ışıkları + agresif şerit değişimi), `Crowd` (Verlet ragdoll + panik + konuşma balonu), `Autopilot` (pure-pursuit) |
| `p3ge-web` | `crates/p3ge-web` | WASM tarayıcı çalıştırıcısı, `SaveStore`, HUD, örnek & editör köprüleri | `P3geGame`, `GameContext`, `run_p3ge_game`, `upload_glb_textures`, `SaveStore`, `HudOverlay`, `start_p3ge_project`, `start_p3ge_editor` |
| `p3ge-editor` | `editor/p3ge-editor` | Tarayıcı-yerli editör çekirdeği & sıfır bağımlılıklı ZIP dışa aktarıcı | `EditorSession`, `UndoStack`, `screen_to_ray`, `pick_entity`, `GizmoMode`, `build_zip_archive`, `generate_exported_index_html` |

---

## 3. Çizim Boru Hattı (`p3ge-renderer`)

### 3.1 İkili Backend Stratejisi
- **Birincil: WebGPU (`wgpu 31.0.1`, `features = ["std", "webgpu", "wgsl"]`, `default-features = false`)**
  - `naga` ve Apache-2.0-only `codespan-reporting` bağımlılıklarını dışlamak için `wgpu/webgl` devre dışı bırakılmıştır.
  - Adapter ve aygıt sorgusu `create_surface(canvas)` çağrısından **önce** yapılır; böylece WebGPU bulunmayan tarayıcılarda `<canvas>` kilitlenmeden WebGL2 yedeğine düşer.
- **Yedek: Dahili Saf-MIT WebGL2 (`web-sys::WebGl2RenderingContext`)**
  - GLSL ES 3.00 üzerinde aynı PBR + gölge haritası + triplanar + çimen + parçacık + dinamik atmosfer + doku + decal batching akışını 0 ek crate ile yürütür.

### 3.2 Render Geçişleri (WebGPU)
1. **Pass 0 — Cascaded Shadow Maps (CSM):** `Depth32Float` 3 katmanlı 2B dizi doku, texel-snapped ortografik izdüşüm, 4-tap PCF (WGSL uniform control flow uyumlu koşulsuz örnekleme + `select`).
2. **Pass 1 — HDR Sahne (`Rgba16Float` + `Depth24Plus`):**
   - `shaders/sky.wgsl`: Parametrik gece-gündüz/hava HDR gökyüzü kubbesi + güneş diski & Mie halesi.
   - `shaders/pbr.wgsl`: Cook-Torrance GGX PBR, clearcoat, emissive, `@group(2)` albedo dokusu, 3 kademeli CSM gölge, 8 noktasal ışık (`GpuPointLight`), triplanar prosedürel dünya yüzeyleri (asfalt/su birikintisi, test pisti ızgarası, çimen/toprak, beton/vitrin cephe), yerel araç kiri (`mud`, `foam`, `wet`), gökyüzü IBL ve atmosferik mesafe sisi.
   - `shaders/grass.wgsl`: 12 m uzamsal parçalı (`GrassSystem`) instanced 5-saplı çimen, GPU rüzgâr dalgası ve araç/karakter itme vektörü.
   - `shaders/particles.wgsl`: Havuzlu kamera-yüzlü billboard parçacıklar (yumuşak alfa duman/toz + eklemeli parlayan kıvılcım/efekt).
3. **Pass 2 — Yarı Çözünürlüklü Bloom (`med`/`high`):** `shaders/postprocess.wgsl` parlaklık çıkarımı + 9-tap Dual-Kawase bulanıklaştırma.
4. **Pass 3 — Son İşlem Kompoziti:** HDR + Bloom + ekran-uzayı Cavity AO (`high`) + `>95 km/s` radyal hız çizgileri + pozlama + ACESFilmic ton eşleme + vinyet + sRGB gamma.

### 3.3 Kalite Kademeleri (`QualityTier`)

| Kademe | CSM Kademesi | Gölge Çözünürlüğü | Bloom | Cavity AO | Çimen Yarıçapı |
|---|---:|---:|---|---|---:|
| `Low` | 1 | `512×512` | Kapalı | Kapalı | Dar |
| `Med` | 2 | `1024×1024` | Açık | Kapalı | Orta |
| `High` | 3 | `2048×2048` | Açık | Açık | Geniş |

`DynamicQualityController` EMA kare süresi takibiyle gerektiğinde otomatik kademe düşürüp yükseltebilir.

### 3.4 GPU Bellek Yerleşimi & Performans
- `FrameUniforms`: **784 bayt** (16-bayt hizalı, tüm 5 WGSL shader ile birebir doğrulamalı).
- `DrawUniforms`: **256 bayt** (WebGPU dinamik uniform ofset hizalaması; `MAX_DRAWS = 1024`).
- `MeshVertex`: **32 bayt** (`position: [f32; 3]`, `normal: [f32; 3]`, `uv: [f32; 2]`).
- **Çoklu Dinamik GLB (`MeshHandle` + `SceneInstance`):** `register_glb(&glb) -> MeshHandle` ile aynı sahnede sınırsız hareketli/animasyonlu GLB modeli kendi `SceneGraph` matrisleriyle çizilir; klasik `set_glb` slot `0`'da tam geriye uyumlu kalır.
- **PBR Doku Boru Hattı (`TextureHandle`):** `p3ge-assets` gömülü `base_color`, `normal`, `metallic_roughness`, `emissive` doku indekslerini okur; `upload_glb_textures` tarayıcının yerleşik `createImageBitmap` + 2D Canvas `getImageData` yolunu kullanarak **0 ek Rust görüntü crate'i** ile GPU dokularına yükler. Slot `0` her zaman 1×1 beyaz fallback dokudur.
- **Dinamik Atmosfer (`AtmosphereConfig`):** `time_of_day` (`0..24`), `WeatherKind` (`Clear`, `Overcast`, `Rain`, `Foggy`), `advance_time(dt_hours)` ve hazır preset'ler (`golden_hour`, `noon`, `sunset`, `midnight`, `rainy`) güneş/ay yönünü, gökyüzü gradyanını, ortam ışığını ve sis yoğunluğunu canlı sürer.
- **Decal Draw-Call Batching (`DrawSource::DynamicBatch`):** `build_decal_batch_geometry` en fazla 160 lastik izi (`SkidQuad`) + 96 kan lekesini (`GoreSplat`) önceden tahsis edilmiş dinamik tamponda birleştirerek **256 ayrı draw call'ı en fazla 2 draw call'a** indirir.

---

## 4. Fizik, Dünya ve Animasyon

### 4.1 Kapsül Karakter Kontrolcüsü (`p3ge-physics::CharacterController`)
- Araçlardan tamamen bağımsız yürüme, koşma (`sprint`), zıplama, **coyote time** (`0.12 sn`), **jump buffer** (`0.12 sn`), yer/hava ivme ayrımı.
- `World::collide_bike` ile duvar/prop/ağaç/dünya sınırı çarpışması + teğetsel **duvar kayması** (wall-sliding).
- `CURB_HEIGHT (+0.15 m)` kaldırım ve eğim tırmanma (`max_step_height`), isteğe bağlı `RigidWorld` kutu/küre itme ve `anim_state()` (`"idle"`, `"walk"`, `"run"`, `"jump"`, `"fall"`).

### 4.2 Dinamik Katı Cisimler, Tetikleyiciler & Ragdoll'lar (`p3ge-physics`)
- **`RigidWorld` / `RigidBody`:** Dinamik kutu (`Box`) ve küre (`Sphere`) cisimleri, yerçekimi, sekme/sürtünme/uyku (`sleeping`), `16 m` hücreli `SpatialHashGrid` ile cisim–cisim impulse, `raycast` (`RigidHit`) ve `TriggerVolume` (`Enter` / `Stay` / `Exit` olayları).
- **`Body`:** 15 eklemli yordamsal poz + Verlet ragdoll + 10 kapsüllü ışın çarpışma testi (yayalar ve çarpışma mankenleri).
- **`RiderRagdoll`:** 19 kemikli + 5 uç parçacıklı **120 Hz** iskelet ragdoll; kaza anında `Rider_Armature` araçtan kopar, savrulup durulur ve `stop()` ile geri takılır.

### 4.3 İki Katmanlı Araç Fiziği (`p3ge-vehicle`)
- **`LegacyCompat`:** Orijinal `engine/vehicle/vehicle.js` modelinin `f64` hassasiyetli Rust portu (6 ileri vites/devir/motor freni, motosiklet yatışı, arka aks pivotlu tek teker/wheelie + devrilme, ATV 4 teker, geri vites, deterministik `Mulberry32` göçük `DentableBody`). Node.js referansıyla 6 senaryoda (3.300 sabit adım) makine hassasiyetinde eşlik doğrulanmıştır.
- **`DynamicSim`:** 2/4 teker zemin teması, asimetrik sıkışma/geri tepme süspansiyonu, boyuna/enine ağırlık transferi, 8× iç alt adımlı teker açısal hızı, Pacejka kayma oranı/açısı + sürtünme elipsi ve balistik rampa sıçraması.

### 4.4 Dünya (`p3ge-world`)
- `world.json` / `track.json` uyumlu (boş `{}` düz asfalt zemin olarak geçerlidir).
- `24 m` `RectGrid` + yuvarlatılmış dikdörtgen itme (`RoundedRect`), `+0.15 m` kaldırım, `20 m` `ribbons`, `pads`, `bumps`, `offroad` korkuluk/yamaç, Blender ile birebir `u+v<1` üçgen köşegenli `TerrainGrid` (`tgrid`) ve kapalı pist izleyici `Track` (`locate`/`probe`/`reset`).

### 4.5 Animasyon & Ara Sahneler (`p3ge-animation`)
- **`AnimationStateMachine`:** İsimli klip geçişleri ve ağırlıklı crossfade.
- **`SpringVec3`:** İkinci dereceden yay-sönümleyici hareket yumuşatma.
- **`CpuSkinner` & `RiderAnimator`:** `Ride` + 7 eklemeli poz katmanı (`Steer_L/R`, `Lean_L/R`, `Tuck`, `FootDown_L`, `Wheelie`) + nefes/hız duyarlı kafa mikro-hareketi; sıfır ayırmalı CPU doğrusal harmanlama ile canlı GPU VBO güncellemesi.
- **`CutscenePlayer`:** GLB içine gömülü kameralı/animasyonlu ara sahneler ve zamanlı altyazılar.

---

## 5. Kamera, Girdi, Ses ve Oyun Araçları

- **Kameralar (`p3ge-scene`):**
  - `CameraRig`: Tür bağımsız 5 kip (**FPS**, **TPS**, **TopDown**, **Orbit**, **FreeFly**), duvar ışın kesmesi (`clamp_ray`), tekerlek yakınlaştırma ve `forward_xz()` / `right_xz()` / `forward_3d()` yön vektörleri.
  - `ChaseCamera`: Hıza duyarlı araç takip, serbest bakış + 2,5 sn otomatik geri dönüş, vitrin (`Orbit`) ve hedef (`Target`) kipleri.
- **Girdi (`p3ge-core::input` + `p3ge-web::app_runner`):**
  - `InputState` & `ActionMap`: Klavye (`down` / `just_pressed` / `just_released`), fare/tekerlek, **Pointer Lock** (`request_pointer_lock` + `movement_x/y`), sanal dokunmatik eksen/buton ve **Gamepad API** (`navigator.getGamepads()` ölü bölge + standart tuş eşlemesi).
- **Ses (`p3ge-audio`):**
  - Harmonik WebAudio `EngineSound`, prosedürel korna/kaza/vites SFX, `Radio` (`Rock FM` / `Soft FM` / `Gece FM`), Web Speech TTS (`speak`).
  - **Örnek Bankası & 3B Uzamsal Ses:** `register_pcm_mono`, `decode_audio_bytes` (`.ogg`/`.wav`/`.mp3`), `play_sample`, `set_listener(ListenerPose)` ve HRTF `PannerNode` tabanlı `play_sample_at(name, SpatialParams)`.
- **Oyun Akışı & Kalıcılık (`p3ge-core::flow` + `p3ge-web::save_store`):**
  - `GameState` (`Menu` / `Playing` / `Paused` / `GameOver`), `GameFlow`, `Timer` (`once`/`repeating`), `Cooldown`, `ScoreTracker`.
  - `SaveStore`: Ad alanı ön ekli (`p3ge:<ns>:<key>`) `localStorage` JSON kayıt/yükleme + hafif DOM `HudOverlay`.

---

## 6. Tarayıcı-Yerli Görsel Editör & Statik `.zip` Dışa Aktarıcı

`editor/web/` altında çalışan **7 panelli saf-MIT görsel editör** (`start_p3ge_editor`):
1. **Scene Viewport:** Canlı WebGPU/WebGL2 görünümü, 3B ışın seçimi (`screen_to_ray` / `pick_entity`), RGB transform gizmosu (`Move`/`Rotate`/`Scale`), Play / Pause / Step / Stop (Stop anında pre-play `SceneDocument` birebir geri yüklenir).
2. **Hierarchy:** Varlık oluşturma (`+Box`, `+Sph`, `+Light`, `+Wall`, `+Trig`, `+Spawn`), filtreleme, çoğaltma, silme ve sınırsız `Undo`/`Redo`.
3. **Inspector:** Kimlik, görünürlük, konum/dönme/ölçek, PBR pürüzlülük/metallik, ışık yarıçap/yoğunluk ve araç fizik modeli düzenleme.
4. **Asset Browser:** Araç GLB sözleşme rozetleri, `world.json` içe aktarma, statik `.glb` ekleme ve proje JSON yükleme.
5. **Console:** Yapılandırılmış motor/editör günlük akışı.
6. **Performance Monitor:** Canlı FPS sparkline ve çizim istatistikleri.
7. **Physics Debugger:** Çarpışma duvarları, `TriggerVolume` ve `SpawnPoint` görselleştirmesi.

- **Kalıcılık:** OPFS (`navigator.storage.getDirectory()`) + otomatik `localStorage` yedeği (`p3ge.project.json`).
- **Statik Oyun Dışa Aktarma (`Export .zip`):** `editor/p3ge-editor/src/exporter.rs` içinde **sıfır dış bağımlılıklı saf Rust PKZIP + IEEE 802.3 CRC32** üreticisi. Çıktı paketi (`index.html`, `p3ge.project.json`, runtime-only `pkg/`, `assets/`, `THIRD_PARTY_LICENSES.md`) doğrudan herhangi bir statik HTTP sunucuda (masaüstü + dik mobil yatay döndürme + dokunmatik kontrollerle) çalışır.

---

## 7. Blender Varlık Hattı ve Sözleşmesi

Elle `.blend` dosyası saklamak yerine `blender/p3ge/` (`lib.py`, `parts.py`, `rider.py`, `preview.py`, `inspect_glb.py`) Python `bmesh` betikleriyle tekrar üretilebilir `.glb` dosyaları üretilir.
- Rust çalışma zamanı katı MIT nedeniyle `KHR_draco_mesh_compression` eklentisini açıkça reddeder (`P3GE_NO_DRACO=1`).
- Araç GLB'leri `p3ge` (veya eski `pmg`) kök `extras` ve düğüm hiyerarşisi (`Body`, `Steer`, `Wheel_Front`, `Wheel_Rear`, `Knuckle_L/R`, `Wheel_FL/FR`, `Rider_Armature`, `Rider`) üzerinden `validate_vehicle_asset` ile doğrulanır.
- Ayrıntılı varlık ve veri biçimi sözleşmeleri: [docs/VARLIKLAR.md](VARLIKLAR.md) ve [docs/BICIMLER.md](BICIMLER.md).

---

## 8. Bağımsız Oyun Geliştirme, Derleme ve Doğrulama Komutları

### Yeni Bağımsız Oyun Oluşturma
```bash
python3 tools/new_game.py yeni-oyun --out ~/Projects/yeni-oyun
# Yerel P3GE kopyasına karşı geliştirmek için:
python3 tools/new_game.py yeni-oyun --out ~/Projects/yeni-oyun --p3ge-path ~/Projects/p3ge
```

### Motor Derleme & Doğrulama Komutları
```bash
# 1. Host birim ve sözleşme testleri (62/62 test, 0 uyarı)
cargo test --workspace

# 2. WASM hedefi + editör özelliği derleme kontrolü
cargo check --target wasm32-unknown-unknown --workspace --all-features

# 3. Katı MIT geçişli lisans denetimi (65 crate, 0 ihlal)
python3 tools/audit_licenses.py

# 4. Release Runtime & Editor WASM paketlerini üret (~483 KiB / ~517 KiB gzip)
python3 tools/build_wasm.py

# 5. Tam başsız Chrome doğrulaması (14/14: WebGL2 + WebGPU + Mobil + Editör + .zip Export)
python3 tools/smoke_rust.py

# 6. Yerel HTTP sunucu (örnekler & editör: http://127.0.0.1:8080/editor/web/)
python3 tools/serve.py
```

---

## 9. Bilinen Sınırlar & Tasarım Tercihleri

- **Draco sıkıştırması yok:** Google Draco kod çözücüsü Apache-2.0 olduğu için MIT Rust çalışma zamanından bilinçli olarak çıkarılmıştır.
- **İskelet skinning CPU'da:** `CpuSkinner` doğrusal harmanlamayı CPU'da yapıp VBO'ya yazar; çok sayıda (yüzlerce) bağımsız kemikli karakter aynı anda çizilecekse ileride GPU storage-buffer skinning'e geçilebilir.
- **Çok oyunculu ağ (multiplayer) yok:** Motor bilinçli olarak tek oyunculu / yerel tarayıcı ve mobil oyunlara odaklı, küçük ve şişmesiz tutulmuştur.
- **Eski Three.js sürümü:** Orijinal JS prototipi `legacy/threejs/` altında arşivlenmiştir; yeni tüm oyun ve araç geliştirme Rust + WASM + `wgpu` çekirdeği üzerinde yürür.

---

## 10. İlgili Belgeler
- [docs/GUIDE.md](GUIDE.md) — Kopyala-çalıştır kütüphane kullanım rehberi
- [docs/architecture/V2_GAME_ROADMAP.md](architecture/V2_GAME_ROADMAP.md) — V2 Faz T1–T9 yol haritası ve tamamlanma durumu
- [docs/architecture/LICENSE_POLICY.md](architecture/LICENSE_POLICY.md) & [THIRD_PARTY_LICENSES.md](../THIRD_PARTY_LICENSES.md) — Katı MIT politikası ve otomatik crate listesi
- [docs/VARLIKLAR.md](VARLIKLAR.md) & [docs/BICIMLER.md](BICIMLER.md) — Blender model hiyerarşisi ve `world.json`/`track.json` şeması
