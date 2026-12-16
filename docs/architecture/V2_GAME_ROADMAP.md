# P3GE Toolkit & Engine Roadmap — V2 (Faz T1 – T9)

**Hedef:** P3GE'yi tek bir oyun türüne (motosiklet/trafik) bağlı olmaktan çıkarıp, ileride herhangi bir 3B web/mobil oyun yaparken doğrudan kullanabileceğin **hazır araçlara sahip, çok-aktörlü, PBR dokulu, dinamik atmosferli, sade ve modüler bir Rust + WASM oyun motoru/kütüphanesi** haline getirmek.

> Faz 0–9 (WebGPU + saf-MIT WebGL2, PBR/CSM/FX, GLB yükleyici, fizik/ragdoll/RigidWorld, animasyon/StateMachine, 7 panelli editör, `.zip` statik export ve evrensel `world.json` + statik GLB yükleme) ile **Faz T1** tamamlandı.
> Aşağıdaki **Faz T2 – T9**, toolkit yol haritasını motorun çekirdek darboğazlarıyla birleştirerek sırayla uygular.

---

## Faz Özeti

| Faz | Durum | Adı | Hazır Araçlar & Çıktılar | Bitiş Ölçütü |
|---|---|---|---|---|
| **Faz T1** | *Tamamlandı* | **Birleşik Oyun Döngüsü & Girdi (`AppRunner` + `InputState`)** | `p3ge-core::input` (`InputState` + `ActionMap`), `p3ge-web::app_runner` (`P3geGame`, `GameContext`, `run_p3ge_game`), çatı crate `crates/p3ge` (`p3ge::prelude::*`), `project_demo.rs` refaktörü | `54/54` host testi, `65` crate `0` MIT ihlali, `14/14` smoke |
| **Faz T2** | *Tamamlandı* | **Evrensel Kamera, Kapsül Karakter & Girdi Yükseltmesi** | `p3ge-scene::CameraRig` (**FPS**, **TPS**, **Top-Down**, **Orbit**, **FreeFly**), `p3ge-physics::CharacterController` (yürüme, zıplama, coyote/buffer, eğim & kaldırım tırmanma, duvar kayması), `InputState` Pointer Lock + Gamepad API desteği | `57/57` host testi, `wasm32 --all-features` 0 uyarı, `65` crate `0` MIT ihlali |
| **Faz T3** | *Tamamlandı* | **Çoklu Dinamik GLB & Mesh Registry** | `MeshHandle` kayıt defteri (`register_glb`/`unregister_glb`), `SceneInstance`, `DrawSource::Asset(usize)` (WebGPU + WebGL2) ve geriye uyumlu `set_glb` | `58/58` host testi (çoklu `chopper`+`atv` instance testi dahil), `wasm32` 0 uyarı, `0` MIT ihlali |
| **Faz T4** | *Tamamlandı* | **GLB PBR Doku Boru Hattı (`ImageBitmap`)** | `MaterialAsset` normal/metallic-roughness/emissive indeksleri, `TextureHandle` (`WHITE` 1×1 fallback), `register_texture_rgba` / `set_asset_texture_map`, `pbr.wgsl` (`@group(2)`) + WebGL2 `TEXTURE1` örnekleme ve `upload_glb_textures` (`createImageBitmap`) | `58/58` host testi (doku slot eşleme testi dahil), `wasm32` 0 uyarı, `0` MIT ihlali |
| **Faz T5** | *Tamamlandı* | **Dinamik Atmosfer (`AtmosphereConfig`: Gece-Gündüz & Hava)** | `p3ge-renderer::atmosphere` (`AtmosphereConfig`, `WeatherKind`, `from_time_of_day`, `advance_time`, preset'ler: `golden_hour`/`noon`/`sunset`/`midnight`/`rainy`), `FrameUniforms` (`784 B`) + 5 WGSL shader + WebGL2 bağlantısı | `59/59` host testi, `wasm32` 0 uyarı, `0` MIT ihlali |
| **Faz T6** | *Tamamlandı* | **Örnek Tabanlı Ses (`SoundBank`) & 3B Uzamsal Ses** | `p3ge-audio` içinde `register_pcm_mono`, `decode_audio_bytes` (`.ogg`/`.wav`/`.mp3`), `play_sample`, `play_sample_at` (`PannerNode` HRTF), `set_listener` (`ListenerPose`) ve deterministik `compute_spatial_attenuation` | `60/60` host testi, `wasm32` 0 uyarı, `0` MIT ihlali |
| **Faz T7** | *Tamamlandı* | **Oyun Akışı (`GameFlow`), Zamanlayıcı, `SaveStore` & Hafif HUD** | `p3ge-core::flow` (`GameState`: `Menu`/`Playing`/`Paused`/`GameOver`, `GameFlow`, `Timer`, `Cooldown`, `ScoreTracker`), `p3ge-web::save_store` (`localStorage` JSON `SaveStore`, `HudOverlay`) ve `p3ge::prelude` bağlantısı | `61/61` host testi, `wasm32` 0 uyarı, `0` MIT ihlali |
| **Faz T8** | *Tamamlandı* | **Editör Varlıkları (`TriggerVolume`/`SpawnPoint`) & Draw-Call Batching** | `EntityKind::TriggerVolume` ve `EntityKind::SpawnPoint` (şema, editör UI `+Trig`/`+Spawn`, `RigidWorld` bağlantısı); `build_decal_batch_geometry` + `DrawSource::DynamicBatch` ile 256'ya kadar skid/splat → **2 draw call** | `62/62` host testi, `wasm32` 0 uyarı, `0` MIT ihlali |
| **Faz T9** | *Sırada* | **Yeni Oyun Üreteci (`tools/new_game.py`) & Kütüphane Rehberi (`docs/GUIDE.md`)** | Oyun kodu P3GE deposuna konmadan bağımsız dış depo iskeleti üreten `tools/new_game.py` (`CameraRig` + `CharacterController` + `AtmosphereConfig` + `GameFlow`/`SaveStore`) + her aracın 5–10 satırlık örneğini içeren `docs/GUIDE.md` + tam release WASM & `smoke_rust.py` doğrulaması | Tek komutla bağımsız oyun reposu üretilir ve derlenir; `smoke_rust.py` 14/14 oturum 0 hatayla geçer |

---

## Tasarım İlkeleri (Katı MIT & Sıfır Şişme)

1. **Tür bağımsızlık:** Yeni eklenen her araç (`AppRunner`, `InputState`, `CameraRig`, `CharacterController`, `AtmosphereConfig`, `SoundBank`, `GameState`, `SaveStore`) tek bir oyun türüne zorunlu bağlı olmayacak; `p3ge-vehicle`, `p3ge-ai` gibi modüller **isteğe bağlı araç** olarak kalacak.
2. **Katı MIT sınırı korunur:** Yeni dış bağımlılık eklenmez (`python3 tools/audit_licenses.py` = `0` ihlal, `65` crate).
3. **Her faz oynanabilir, küçük ve doğrulanmış:** Her faz sonunda `cargo test --workspace` (0 uyarı), `audit_licenses.py`, `build_wasm.py` ve `smoke_rust.py` koşulur, ardından tek temiz commit ile `main`'e push edilir.
