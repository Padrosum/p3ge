# P3GE Toolkit Roadmap — Küçük, Hazır Araçlı Oyun Motoru & Kütüphanesi

**Hedef:** P3GE'yi tek bir oyun türüne (motosiklet/trafik) bağlı olmaktan çıkarıp, ileride herhangi bir 3B web/mobil oyun yaparken doğrudan kullanabileceğin **hazır araçlara sahip, sade ve modüler bir Rust + WASM oyun motoru/kütüphanesi** haline getirmek.

> Faz 0–9 tamamlandı (WebGPU + saf-MIT WebGL2, PBR/CSM/FX, GLB yükleyici, fizik/ragdoll/RigidWorld, animasyon/StateMachine, editör, `.zip` statik export ve evrensel `world.json` + statik GLB yükleme hazır).
> Aşağıdaki **4 Kısa Faz (Faz T1 – T4)** motoru doğrudan *kendi oyunların için yeniden kullanılabilir bir kütüphaneye* dönüştürür.

---

## Faz Özeti

| Faz | Adı | Hazır Araçlar & Çıktılar | Bitiş Ölçütü |
|---|---|---|---|
| **Faz T1** | **Birleşik Oyun Döngüsü & Girdi (`AppRunner` + `InputState`)** | `p3ge-web` içindeki dağınık demo tekrarlarını tek bir `P3geApp` yaşam döngüsü (`init`, `fixed_update`, `render`) ve `ActionMap` tabanlı `InputState` (klavye, fare/Pointer Lock, tekerlek, dokunmatik sanal düğme/analog) altında toplamak; tek girişli `p3ge` çatı crate'i (`pub use p3ge_*`) | `30–50` satırlık bir `Game` implementasyonuyla harici boilerplate yazmadan WebGPU/WebGL2 + sabit `60 Hz` döngü + girdi çalışır |
| **Faz T2** | **Evrensel Kamera & Karakter Kontrolcüsü (`CameraRig` + `CharacterController`)** | Araç bağımlılığı olmayan hazır kamera kipleri (**FPS**, **TPS**, **Top-Down**, **Orbit**, **FreeFly**) + yürüyen, zıplayan, eğim/kaldırım çıkan kapsül **Karakter Kontrolcüsü** (`p3ge-physics`) + `AnimationStateMachine` bağlantısı | Sadece sahne + karakter + kamerayla düz veya `world.json` zeminde yürünüp zıplanabilen, araçsız demo çalışır |
| **Faz T3** | **Oyun Akışı, Kayıt, Zamanlayıcı & Basit HUD Araçları** | Sahne/durum yöneticisi (`Menu`/`Playing`/`Paused`/`GameOver`), `Timer`/`Cooldown` yardımcıları, `localStorage`/OPFS `SaveStore`, `TriggerVolume` olay kancaları ve hızlı prototip için hafif DOM/Canvas **HUD/Menü şablonu** | Menüden başlayıp checkpoint tetikleyen, skor/süre sayan ve yüksek skoru kaydeden eksiksiz mini döngü çalışır |
| **Faz T4** | **Başlangıç Oyun Şablonu & Kütüphane Rehberi (`examples/starter` + `GUIDE.md`)** | İleride yeni oyun açarken kopyalanacak temiz `examples/starter/` şablonu (veya `tools/new_game.py` üreteci) + her aracın 5–10 satırlık kullanım örneğini içeren `docs/GUIDE.md` | Tek komutla yeni boş oyun iskeleti üretilip derlenebilir ve `.zip` olarak dışa aktarılabilir |

---

## Tasarım İlkeleri (Şişmeyi Önlemek İçin)

1. **Tür bağımsızlık:** Yeni eklenen her araç (`AppRunner`, `InputState`, `CameraRig`, `CharacterController`, `SaveStore`) araç/trafik/silah gibi tek bir türe zorunlu bağlı olmayacak; `p3ge-vehicle`, `p3ge-ai` gibi modüller **isteğe bağlı araç** olarak kalacak.
2. **Katı MIT sınırı korunur:** Yeni dış bağımlılık eklenmez (`audit_licenses.py` = `0` ihlal).
3. **Her faz oynanabilir ve küçük:** Faz başına 1–2 temiz modül + birim testi + tarayıcı smoke kontrolü; kullanmayacağın ağır sistemler (ağ kodu, karmaşık betik dili, özel shader editörü vb.) eklenmez.
