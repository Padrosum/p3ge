# P3GE Toolkit & Engine Roadmap — V2 (Faz T1 – T9)

**Hedef:** P3GE'yi tek bir oyun türüne (motosiklet/trafik) bağlı olmaktan çıkarıp, ileride herhangi bir 3B web/mobil oyun yaparken doğrudan kullanabileceğin **hazır araçlara sahip, çok-aktörlü, PBR dokulu, dinamik atmosferli, sade ve modüler bir Rust + WASM oyun motoru/kütüphanesi** haline getirmek.

> Faz 0–9 (WebGPU + saf-MIT WebGL2, PBR/CSM/FX, GLB yükleyici, fizik/ragdoll/RigidWorld, animasyon/StateMachine, 7 panelli editör, `.zip` statik export ve evrensel `world.json` + statik GLB yükleme) ile **Faz T1** tamamlandı.
> Aşağıdaki **Faz T2 – T9**, toolkit yol haritasını motorun çekirdek darboğazlarıyla birleştirerek sırayla uygular.

---

## Faz Özeti

| Faz | Durum | Adı | Hazır Araçlar & Çıktılar | Bitiş Ölçütü |
|---|---|---|---|---|
| **Faz T1** | *Tamamlandı* | **Birleşik Oyun Döngüsü & Girdi (`AppRunner` + `InputState`)** | `p3ge-core::input` (`InputState` + `ActionMap`), `p3ge-web::app_runner` (`P3geGame`, `GameContext`, `run_p3ge_game`), çatı crate `crates/p3ge` (`p3ge::prelude::*`), `project_demo.rs` refaktörü | `54/54` host testi, `65` crate `0` MIT ihlali, `14/14` smoke |
| **Faz T2** | *Sırada* | **Evrensel Kamera, Kapsül Karakter & Girdi Yükseltmesi** | `p3ge-scene::CameraRig` (**FPS**, **TPS**, **Top-Down**, **Orbit**, **FreeFly**), `p3ge-physics::CharacterController` (yürüme, zıplama, coyote/buffer, eğim & kaldırım tırmanma, duvar kayması), `InputState` Pointer Lock + Gamepad API desteği | Araçsız yürüyüp zıplayan kapsül karakter + 5 kamera kipi host testleri ve WASM/smoke ile geçer |
| **Faz T3** | *Planlandı* | **Çoklu Dinamik GLB & Mesh Registry** | `SceneRenderer` tek aktif GLB sınırından çıkarılır: `MeshHandle` kayıt defteri (`register_glb`) + çoklu `SceneInstance` çizimi (geriye uyumlu `set_glb` korunur) | Aynı sahnede birden fazla hareketli GLB kendi `SceneGraph` transformuyla WebGPU + WebGL2'de çizilir |
| **Faz T4** | *Planlandı* | **GLB PBR Doku Boru Hattı (`ImageBitmap`)** | `p3ge-assets` albedo/normal/metallic-roughness/emissive doku indeksleri; 0 yeni Rust bağımlılığıyla tarayıcı `ImageBitmap` / ham RGBA doku yükleme (`upload_texture_rgba`), `pbr.wgsl` + WebGL2 doku örnekleme + 1×1 beyaz fallback | Dokulu GLB modelleri WebGPU ve WebGL2'de doğru UV/sRGB ile çizilir; dokusuz modeller 0 regresyonla çalışır |
| **Faz T5** | *Planlandı* | **Dinamik Atmosfer (`AtmosphereConfig`: Gece-Gündüz & Hava)** | `p3ge-renderer::atmosphere` (`AtmosphereConfig`, `WeatherKind`, `time_of_day` 0–24, güneş açısı/rengi, gökyüzü gradyanı, sis, preset'ler: `GoldenHour`, `Noon`, `Sunset`, `Midnight`, `Rainy`), `sky.wgsl` + `pbr.wgsl` + WebGL2 bağlantısı | Gün saati ve hava durumu canlı değiştirilebilir; varsayılan `GoldenHour` mevcut görseli korur |
| **Faz T6** | *Planlandı* | **Örnek Tabanlı Ses (`SoundBank`) & 3B Uzamsal Ses** | `p3ge-audio` içinde WebAudio `decode_audio_data` / PCM tampon kaydı (`SoundBank`), tek atım + döngü oynatma, `PannerNode` + `AudioListener` tabanlı 3B konumlu ses (`play_sound_at`, `set_listener`) | Ses bankası, uzamsal zayıflama ve dinleyici yönelimi host testleri + WASM ile doğrulanır |
| **Faz T7** | *Planlandı* | **Oyun Akışı (`GameFlow`), Zamanlayıcı, `SaveStore` & Hafif HUD** | `p3ge-core::flow` (`GameState`: `Menu`/`Playing`/`Paused`/`GameOver`, `Timer`, `Cooldown`, `ScoreTracker`), `p3ge-web::save_store` (`localStorage` JSON `SaveStore`) ve hızlı prototip DOM `HudOverlay` | Menü → Oyun → Duraklat → Bitiş geçişleri, zamanlayıcı ve kalıcı yüksek skor testlerden geçer |
| **Faz T8** | *Planlandı* | **Editör Varlıkları (`TriggerVolume`/`SpawnPoint`) & Draw-Call Batching** | `EntityKind::TriggerVolume` ve `EntityKind::SpawnPoint` şema/editör/export desteği; `skids` ve `splats` için `MAX_DRAWS` tasarrufu sağlayan birleştirilmiş dinamik batch çizimi | Editörde trigger/spawn eklenip export edilir; 100+ skid/splat tek/düşük draw-call ile çizilir |
| **Faz T9** | *Planlandı* | **Başlangıç Oyun Şablonu (`examples/starter`), `new_game.py` & `GUIDE.md`** | Araçsız eksiksiz başlangıç oyunu (`examples/starter/`: `CameraRig` + `CharacterController` + çoklu GLB + `AtmosphereConfig` + `GameState`/`SaveStore`), `tools/new_game.py` iskelet üreteci ve `docs/GUIDE.md` | Tek komutla yeni oyun üretilir; `examples/starter/` WebGL2 + WebGPU smoke testlerinden 0 hatayla geçer |

---

## Tasarım İlkeleri (Katı MIT & Sıfır Şişme)

1. **Tür bağımsızlık:** Yeni eklenen her araç (`AppRunner`, `InputState`, `CameraRig`, `CharacterController`, `AtmosphereConfig`, `SoundBank`, `GameState`, `SaveStore`) tek bir oyun türüne zorunlu bağlı olmayacak; `p3ge-vehicle`, `p3ge-ai` gibi modüller **isteğe bağlı araç** olarak kalacak.
2. **Katı MIT sınırı korunur:** Yeni dış bağımlılık eklenmez (`python3 tools/audit_licenses.py` = `0` ihlal, `65` crate).
3. **Her faz oynanabilir, küçük ve doğrulanmış:** Her faz sonunda `cargo test --workspace` (0 uyarı), `audit_licenses.py`, `build_wasm.py` ve `smoke_rust.py` koşulur, ardından tek temiz commit ile `main`'e push edilir.
