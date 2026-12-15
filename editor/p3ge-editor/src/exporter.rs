//! Phase 8 Zero-Dependency Static Web Game Exporter & PKZIP Store Archiver (Strict MIT).

use crate::document::ProjectManifest;

/// Computes standard IEEE 802.3 CRC-32 checksum without external dependencies.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFF_u32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Builds a valid PKZIP (method=0 Store) archive in memory from `(path, bytes)` entries.
pub fn build_zip_archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();

    for &(name, data) in entries {
        let name_bytes = name.as_bytes();
        let crc = crc32(data);
        let size = data.len() as u32;
        let offset = out.len() as u32;

        // Local File Header (30 bytes + name)
        out.extend_from_slice(&0x0403_4B50_u32.to_le_bytes()); // signature
        out.extend_from_slice(&20_u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0x0800_u16.to_le_bytes()); // UTF-8 flag
        out.extend_from_slice(&0_u16.to_le_bytes()); // compression method 0 (Store)
        out.extend_from_slice(&0_u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0x5421_u16.to_le_bytes()); // mod date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes()); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);

        // Central Directory File Header (46 bytes + name)
        central.extend_from_slice(&0x0201_4B50_u32.to_le_bytes());
        central.extend_from_slice(&20_u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20_u16.to_le_bytes()); // version needed
        central.extend_from_slice(&0x0800_u16.to_le_bytes()); // UTF-8 flag
        central.extend_from_slice(&0_u16.to_le_bytes()); // method 0
        central.extend_from_slice(&0_u16.to_le_bytes()); // mod time
        central.extend_from_slice(&0x5421_u16.to_le_bytes()); // mod date
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes()); // extra len
        central.extend_from_slice(&0_u16.to_le_bytes()); // comment len
        central.extend_from_slice(&0_u16.to_le_bytes()); // disk number
        central.extend_from_slice(&0_u16.to_le_bytes()); // internal attrs
        central.extend_from_slice(&0_u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }

    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    let count = entries.len() as u16;
    out.extend_from_slice(&central);

    // End of Central Directory Record (22 bytes)
    out.extend_from_slice(&0x0605_4B50_u32.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out
}

/// Generates a minimal, standalone, mobile-ready `index.html` boot shell for exported P3GE games.
pub fn generate_exported_index_html(manifest: &ProjectManifest) -> String {
    let safe_title = manifest
        .project_name
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1.0, maximum-scale=1.0, user-scalable=no">
  <title>{title} — P3GE</title>
  <style>
    * {{ box-sizing: border-box; margin: 0; padding: 0; }}
    html, body {{ width: 100%; height: 100%; overflow: hidden; background: #0c0e14; color: #e8ecf4; font-family: system-ui, -apple-system, sans-serif; }}
    #app {{ position: fixed; inset: 0; width: 100vw; height: 100vh; overflow: hidden; }}
    @media (orientation: portrait) and (max-width: 900px) {{
      #app {{ width: 100vh; height: 100vw; transform-origin: top left; transform: rotate(90deg) translateY(-100%); }}
    }}
    #p3ge-canvas {{ width: 100%; height: 100%; display: block; touch-action: none; }}
    #hud {{ position: absolute; top: 12px; left: 12px; display: flex; gap: 10px; align-items: center; background: rgba(12,14,20,0.72); border: 1px solid rgba(255,255,255,0.12); padding: 6px 12px; border-radius: 6px; font-size: 13px; backdrop-filter: blur(6px); pointer-events: none; }}
    #hud .kmh {{ font-weight: 700; color: #ff9d3b; }}
    #loading {{ position: absolute; inset: 0; display: grid; place-items: center; background: #0c0e14; font-size: 15px; letter-spacing: 0.04em; z-index: 10; }}
    #loading.done {{ display: none; }}
    #touch-ui {{ position: absolute; inset: 0; pointer-events: none; display: none; }}
    @media (pointer: coarse) {{ #touch-ui {{ display: block; }} }}
    .tbtn {{ pointer-events: auto; position: absolute; bottom: 20px; width: 64px; height: 64px; border-radius: 50%; border: 1px solid rgba(255,255,255,0.28); background: rgba(18,22,32,0.58); color: #fff; font-weight: 700; font-size: 16px; user-select: none; touch-action: none; }}
    #t-left {{ left: 20px; }}
    #t-right {{ left: 96px; }}
    #t-brake {{ right: 96px; }}
    #t-gas {{ right: 20px; background: rgba(235,95,35,0.68); }}
  </style>
</head>
<body>
  <div id="app">
    <canvas id="p3ge-canvas"></canvas>
    <div id="hud">
      <span>{title}</span>
      <span class="kmh" id="hud-kmh">0 km/h</span>
      <span id="hud-meta">—</span>
    </div>
    <div id="touch-ui">
      <button id="t-left" class="tbtn" type="button">◀</button>
      <button id="t-right" class="tbtn" type="button">▶</button>
      <button id="t-brake" class="tbtn" type="button">BRK</button>
      <button id="t-gas" class="tbtn" type="button">GAS</button>
    </div>
    <div id="loading">Loading {title}…</div>
  </div>
  <script type="module">
    import init, {{ start_p3ge_project }} from "./pkg/p3ge_web.js";
    async function boot() {{
      await init();
      await start_p3ge_project("p3ge-canvas", "./p3ge.project.json");
      document.getElementById("loading").classList.add("done");
      const touch = {{ gas: 0, brake: 0, steer: 0, active: false }};
      const syncTouch = () => {{
        if (touch.active && window.p3geRust) window.p3geRust.setInput(touch.gas, touch.brake, touch.steer, 0);
      }};
      const bindBtn = (id, downFn, upFn) => {{
        const el = document.getElementById(id);
        el.addEventListener("pointerdown", (e) => {{ e.preventDefault(); touch.active = true; downFn(); syncTouch(); }});
        el.addEventListener("pointerup", () => {{ upFn(); syncTouch(); }});
        el.addEventListener("pointercancel", () => {{ upFn(); syncTouch(); }});
      }};
      bindBtn("t-gas", () => touch.gas = 1, () => touch.gas = 0);
      bindBtn("t-brake", () => touch.brake = 1, () => touch.brake = 0);
      bindBtn("t-left", () => touch.steer = 1, () => touch.steer = 0);
      bindBtn("t-right", () => touch.steer = -1, () => touch.steer = 0);
      setInterval(() => {{
        if (!window.p3geRust) return;
        const s = window.p3geRust.status();
        document.getElementById("hud-kmh").textContent = `${{Math.round(s.kmh)}} km/h`;
        document.getElementById("hud-meta").textContent = `${{s.backend}} · ${{s.fps.toFixed(0)}} FPS`;
      }}, 120);
    }}
    boot().catch((err) => {{
      const el = document.getElementById("loading");
      el.textContent = "Failed to load: " + err;
      console.error(err);
    }});
  </script>
</body>
</html>
"#,
        title = safe_title
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_archive_contains_valid_pkzip_headers_and_entries() {
        let manifest = ProjectManifest::new("Test Game");
        let html = generate_exported_index_html(&manifest);
        assert!(html.contains("start_p3ge_project"));
        assert!(html.contains("Test Game"));

        let json = manifest.to_json_pretty().unwrap();
        let zip = build_zip_archive(&[
            ("index.html", html.as_bytes()),
            ("p3ge.project.json", json.as_bytes()),
        ]);
        assert_eq!(&zip[0..4], &0x0403_4B50_u32.to_le_bytes());
        assert_eq!(&zip[zip.len() - 22..zip.len() - 18], &0x0605_4B50_u32.to_le_bytes());
        assert_eq!(u16::from_le_bytes([zip[zip.len() - 12], zip[zip.len() - 11]]), 2);
    }
}
