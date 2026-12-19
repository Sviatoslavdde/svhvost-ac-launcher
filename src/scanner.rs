use crate::models::{CarInfo, TrackInfo, TrackLayout};
use crate::spline_builder::{discover_track_splines, TrackSplineSource};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

/// Try to locate the Assetto Corsa installation directory on Windows automatically.
pub fn detect_ac_directory() -> Option<PathBuf> {
    let candidates = [
        r"C:\Program Files (x86)\Steam\steamapps\common\assettocorsa",
        r"C:\Program Files\Steam\steamapps\common\assettocorsa",
        r"D:\SteamLibrary\steamapps\common\assettocorsa",
        r"D:\Steam\steamapps\common\assettocorsa",
        r"E:\SteamLibrary\steamapps\common\assettocorsa",
        r"E:\Games\SteamLibrary\steamapps\common\assettocorsa",
        r"F:\SteamLibrary\steamapps\common\assettocorsa",
        r"C:\Games\Assetto Corsa",
        r"D:\Games\Assetto Corsa",
    ];

    for c in candidates {
        let p = PathBuf::from(c);
        if p.join("content").join("tracks").is_dir() {
            return Some(p);
        }
    }

    // Parse Steam libraryfolders.vdf if present
    let vdf_paths = [
        r"C:\Program Files (x86)\Steam\steamapps\libraryfolders.vdf",
        r"C:\Program Files\Steam\steamapps\libraryfolders.vdf",
    ];
    for vdf in vdf_paths {
        if let Ok(content) = fs::read_to_string(vdf) {
            for line in content.lines() {
                if line.contains("\"path\"") {
                    let parts: Vec<&str> = line.split('"').collect();
                    if parts.len() >= 4 {
                        let lib_path = parts[3].replace("\\\\", "\\");
                        let ac = PathBuf::from(lib_path)
                            .join("steamapps")
                            .join("common")
                            .join("assettocorsa");
                        if ac.join("content").join("tracks").is_dir() {
                            return Some(ac);
                        }
                    }
                }
            }
        }
    }

    None
}

/// Try to find an AssettoServer or acServer directory near the launcher or inside AC dir.
pub fn detect_server_directory(ac_dir: Option<&Path>) -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            if parent.join("AssettoServer.exe").is_file() || parent.join("acServer.exe").is_file() {
                return Some(parent.to_path_buf());
            }
            let sub = parent.join("server");
            if sub.join("AssettoServer.exe").is_file() || sub.join("acServer.exe").is_file() {
                return Some(sub);
            }
        }
    }

    if let Some(ac) = ac_dir {
        let server_dir = ac.join("server");
        if server_dir.is_dir() {
            return Some(server_dir);
        }
    }
    None
}

/// Clean messy AC mod JSON (strips UTF-8 BOM, unescaped control chars in strings, trailing commas).
pub fn parse_ac_json(raw: &str) -> Option<Value> {
    let trimmed = raw.trim_start_matches('\u{feff}').trim();
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        return Some(v);
    }

    // Sanitize raw newlines/tabs inside JSON strings & trailing commas
    let mut cleaned = String::with_capacity(trimmed.len());
    let mut in_string = false;
    let mut escaped = false;

    for ch in trimmed.chars() {
        if in_string {
            if escaped {
                cleaned.push(ch);
                escaped = false;
            } else if ch == '\\' {
                cleaned.push(ch);
                escaped = true;
            } else if ch == '"' {
                in_string = false;
                cleaned.push(ch);
            } else if ch == '\n' {
                cleaned.push_str("\\n");
            } else if ch == '\r' {
                // skip raw CR inside strings
            } else if ch == '\t' {
                cleaned.push_str("\\t");
            } else if (ch as u32) < 0x20 {
                cleaned.push(' ');
            } else {
                cleaned.push(ch);
            }
        } else {
            if ch == '"' {
                in_string = true;
            }
            cleaned.push(ch);
        }
    }

    // Strip simple trailing commas before } or ]
    let mut out = String::with_capacity(cleaned.len());
    let chars: Vec<char> = cleaned.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == ',' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && (chars[j] == '}' || chars[j] == ']') {
                i += 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }

    serde_json::from_str::<Value>(&out).ok()
}

fn parse_track_layout_json(
    json_path: &Path,
    layout_id: String,
    spline_source: TrackSplineSource,
) -> TrackLayout {
    let mut name = if layout_id.is_empty() {
        "Default".to_string()
    } else {
        layout_id.clone()
    };
    let mut pitboxes = 24u32;
    let mut length = String::new();

    if let Ok(raw) = fs::read_to_string(json_path) {
        if let Some(v) = parse_ac_json(&raw) {
            if let Some(n) = v.get("name").and_then(|x| x.as_str()) {
                if !n.trim().is_empty() {
                    name = n.trim().to_string();
                }
            }
            if let Some(p) = v.get("pitboxes") {
                if let Some(n) = p.as_u64() {
                    pitboxes = n as u32;
                } else if let Some(s) = p.as_str() {
                    if let Ok(n) = s.trim().parse::<u32>() {
                        pitboxes = n;
                    }
                }
            }
            if let Some(l) = v.get("length").and_then(|x| x.as_str()) {
                length = l.trim().to_string();
            }
        }
    }

    TrackLayout {
        id: layout_id,
        name,
        pitboxes,
        length,
        has_ai_spline: spline_source.has_traffic(),
        spline_badge: spline_source.badge().to_string(),
    }
}

/// Scan `<ac_root>/content/tracks` for all installed vanilla + modded tracks.
pub fn scan_tracks(ac_root: &Path) -> Vec<TrackInfo> {
    let tracks_dir = ac_root.join("content").join("tracks");
    let Ok(entries) = fs::read_dir(&tracks_dir) else {
        return Vec::new();
    };

    let mut tracks = Vec::new();
    for entry in entries.flatten() {
        let track_path = entry.path();
        if !track_path.is_dir() {
            continue;
        }
        let Some(track_id) = entry.file_name().to_str().map(|s| s.to_string()) else {
            continue;
        };
        if track_id.starts_with('.') {
            continue;
        }

        let ui_dir = track_path.join("ui");
        let root_json = ui_dir.join("ui_track.json");
        let mut layouts = Vec::new();
        let mut track_name = track_id.clone();
        let mut country = String::new();
        // Walk each track directory once instead of once per layout.
        let track_spline_source = discover_track_splines(&track_path, "").best_source();

        if root_json.is_file() {
            if let Ok(raw) = fs::read_to_string(&root_json) {
                if let Some(v) = parse_ac_json(&raw) {
                    if let Some(n) = v.get("name").and_then(|x| x.as_str()) {
                        if !n.trim().is_empty() {
                            track_name = n.trim().to_string();
                        }
                    }
                    if let Some(c) = v.get("country").and_then(|x| x.as_str()) {
                        country = c.trim().to_string();
                    }
                }
            }
            layouts.push(parse_track_layout_json(
                &root_json,
                String::new(),
                track_spline_source,
            ));
        } else if ui_dir.is_dir() {
            if let Ok(sub_entries) = fs::read_dir(&ui_dir) {
                for sub in sub_entries.flatten() {
                    let sub_path = sub.path();
                    if !sub_path.is_dir() {
                        continue;
                    }
                    let layout_json = sub_path.join("ui_track.json");
                    if layout_json.is_file() {
                        let layout_id = sub.file_name().to_string_lossy().to_string();
                        if country.is_empty() {
                            if let Ok(raw) = fs::read_to_string(&layout_json) {
                                if let Some(v) = parse_ac_json(&raw) {
                                    if let Some(c) = v.get("country").and_then(|x| x.as_str()) {
                                        country = c.trim().to_string();
                                    }
                                }
                            }
                        }
                        layouts.push(parse_track_layout_json(
                            &layout_json,
                            layout_id,
                            track_spline_source,
                        ));
                    }
                }
            }
            if let Some(first) = layouts.first() {
                track_name = first
                    .name
                    .split(" - ")
                    .next()
                    .unwrap_or(&track_id)
                    .to_string();
            }
        }

        if layouts.is_empty() {
            layouts.push(TrackLayout {
                id: String::new(),
                name: "Default".into(),
                pitboxes: 24,
                length: String::new(),
                has_ai_spline: track_spline_source.has_traffic(),
                spline_badge: track_spline_source.badge().to_string(),
            });
        } else {
            layouts.sort_by_cached_key(|a| a.name.to_lowercase());
        }

        tracks.push(TrackInfo {
            id: track_id,
            name: track_name,
            country,
            layouts,
        });
    }

    tracks.sort_by_cached_key(|a| a.name.to_lowercase());
    tracks
}

/// Scan `<ac_root>/content/cars` for all installed vanilla + modded cars and skins.
pub fn scan_cars(ac_root: &Path) -> Vec<CarInfo> {
    let cars_dir = ac_root.join("content").join("cars");
    let Ok(entries) = fs::read_dir(&cars_dir) else {
        return Vec::new();
    };

    let mut cars = Vec::new();
    for entry in entries.flatten() {
        let car_path = entry.path();
        if !car_path.is_dir() {
            continue;
        }
        let Some(car_id) = entry.file_name().to_str().map(|s| s.to_string()) else {
            continue;
        };
        if car_id.starts_with('.') {
            continue;
        }

        let mut name = car_id.clone();
        let mut brand = String::new();
        let mut class = String::new();
        let mut tags = Vec::new();

        let ui_json = car_path.join("ui").join("ui_car.json");
        if let Ok(raw) = fs::read_to_string(&ui_json) {
            if let Some(v) = parse_ac_json(&raw) {
                if let Some(n) = v.get("name").and_then(|x| x.as_str()) {
                    if !n.trim().is_empty() {
                        name = n.trim().to_string();
                    }
                }
                if let Some(b) = v.get("brand").and_then(|x| x.as_str()) {
                    brand = b.trim().to_string();
                }
                if let Some(c) = v.get("class").and_then(|x| x.as_str()) {
                    class = c.trim().to_string();
                }
                if let Some(arr) = v.get("tags").and_then(|x| x.as_array()) {
                    for t in arr {
                        if let Some(ts) = t.as_str() {
                            tags.push(ts.trim().to_string());
                        }
                    }
                }
            }
        }

        let mut skins = Vec::new();
        let skins_dir = car_path.join("skins");
        if let Ok(skin_entries) = fs::read_dir(&skins_dir) {
            for s in skin_entries.flatten() {
                if s.file_type().map(|ft| ft.is_dir()).unwrap_or(false) {
                    skins.push(s.file_name().to_string_lossy().to_string());
                }
            }
        }
        skins.sort();

        cars.push(CarInfo {
            online_locked: detect_online_throttle_lock(&car_path, &car_id),
            id: car_id,
            name,
            brand,
            class,
            skins,
            tags,
        });
    }

    cars.sort_by_cached_key(|a| a.name.to_lowercase());
    cars
}

fn acd_key(folder_name: &str) -> Vec<u8> {
    let b = folder_name.as_bytes();
    let n = b.len();
    let mut k1: i32 = 0;
    for &c in b {
        k1 = k1.wrapping_add(c as i32);
    }
    let mut k2: i32 = 0;
    let mut i = 0;
    while i + 1 < n {
        k2 = k2.wrapping_mul(b[i] as i32).wrapping_sub(b[i + 1] as i32);
        i += 2;
    }
    let mut k3: i32 = 0;
    i = 1;
    while i + 3 < n {
        let denom = (b[i + 1] as i32).wrapping_add(0x1b);
        if denom != 0 {
            k3 = k3
                .wrapping_mul(b[i] as i32)
                .wrapping_div(denom)
                .wrapping_sub(0x1b)
                .wrapping_sub(b[i - 1] as i32);
        }
        i += 3;
    }
    let mut k4: i32 = 0x1683;
    for &c in b.iter().skip(1) {
        k4 = k4.wrapping_sub(c as i32);
    }
    let mut k5: i32 = 0x42;
    i = 1;
    while i + 4 < n {
        k5 = (b[i] as i32)
            .wrapping_add(0x0f)
            .wrapping_mul(k5)
            .wrapping_mul((b[i - 1] as i32).wrapping_add(0x0f))
            .wrapping_add(0x16);
        i += 4;
    }
    let mut k6: i32 = 0x65;
    i = 0;
    while i + 2 < n {
        k6 = k6.wrapping_sub(b[i] as i32);
        i += 2;
    }
    let mut k7: i32 = 0xab;
    i = 0;
    while i + 2 < n {
        let d = b[i] as i32;
        if d != 0 {
            k7 %= d;
        }
        i += 2;
    }
    let mut k8: i32 = 0xab;
    i = 0;
    while i + 1 < n {
        let d = b[i] as i32;
        if d != 0 {
            k8 = k8.wrapping_div(d).wrapping_add(b[i + 1] as i32);
        }
        i += 1;
    }
    format!(
        "{}-{}-{}-{}-{}-{}-{}-{}",
        k1 & 0xff,
        k2 & 0xff,
        k3 & 0xff,
        k4 & 0xff,
        k5 & 0xff,
        k6 & 0xff,
        k7 & 0xff,
        k8 & 0xff
    )
    .into_bytes()
}

fn script_has_online_throttle_lock(src: &str) -> bool {
    src.contains("ACI_ENTITLEMENTS")
        || src.contains("Luraph Obfuscator")
        || src.contains("lura.ph")
        || (src.contains("onlineExtras") && (src.contains(".gas=0") || src.contains(".gas = 0")))
}

/// Read-only check for cars that embed an `ACI_ENTITLEMENTS` (or `onlineExtras` gas=0)
/// Lua check in `data/script.lua` or `data.acd`. Never modifies any car file.
pub fn detect_online_throttle_lock(car_path: &Path, car_id: &str) -> bool {
    use std::io::{Read, Seek, SeekFrom};

    const MAX_SCRIPT_BYTES: u64 = 512 * 1024;
    let unpacked = car_path.join("data").join("script.lua");
    if unpacked.is_file() {
        if let Ok(f) = fs::File::open(&unpacked) {
            let mut buf = String::new();
            if f.take(MAX_SCRIPT_BYTES).read_to_string(&mut buf).is_ok() {
                return script_has_online_throttle_lock(&buf);
            }
        }
        return false;
    }

    let acd_path = car_path.join("data.acd");
    let Ok(mut f) = fs::File::open(&acd_path) else {
        return false;
    };
    let Ok(file_len) = f.metadata().map(|m| m.len()) else {
        return false;
    };
    if file_len < 8 {
        return false;
    }

    let mut hdr = [0u8; 4];
    if f.read_exact(&mut hdr).is_err() {
        return false;
    }
    let first = i32::from_le_bytes(hdr);
    let mut pos: u64 = if first == -1111 {
        if f.seek(SeekFrom::Start(8)).is_err() {
            return false;
        }
        8
    } else {
        if f.seek(SeekFrom::Start(0)).is_err() {
            return false;
        }
        0
    };

    while pos.saturating_add(8) <= file_len {
        if f.read_exact(&mut hdr).is_err() {
            break;
        }
        pos += 4;
        let name_len = i32::from_le_bytes(hdr);
        if name_len <= 0 || name_len > 200 {
            break;
        }
        let nl = name_len as u64;
        if pos.saturating_add(nl).saturating_add(4) > file_len {
            break;
        }
        let mut name_buf = vec![0u8; nl as usize];
        if f.read_exact(&mut name_buf).is_err() {
            break;
        }
        pos += nl;

        if f.read_exact(&mut hdr).is_err() {
            break;
        }
        pos += 4;
        let data_len = i32::from_le_bytes(hdr);
        if data_len < 0 {
            break;
        }
        let dl = data_len as u64;
        let Some(stride_bytes) = dl.checked_mul(4) else {
            break;
        };
        if pos.saturating_add(stride_bytes) > file_len {
            break;
        }

        let name = String::from_utf8_lossy(&name_buf);
        if name.eq_ignore_ascii_case("script.lua") {
            if dl == 0 || dl > MAX_SCRIPT_BYTES {
                return false;
            }
            let key = acd_key(car_id);
            if key.is_empty() {
                return false;
            }
            let mut enc = vec![0u8; stride_bytes as usize];
            if f.read_exact(&mut enc).is_err() {
                return false;
            }
            let mut raw = vec![0u8; dl as usize];
            for (i, out) in raw.iter_mut().enumerate() {
                *out = enc[i * 4].wrapping_sub(key[i % key.len()]);
            }
            let src = String::from_utf8_lossy(&raw);
            return script_has_online_throttle_lock(&src);
        }

        if f.seek(SeekFrom::Current(stride_bytes as i64)).is_err() {
            break;
        }
        pos += stride_bytes;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_messy_ac_mod_json() {
        let messy = "\u{feff}{\n  \"name\": \"Supra MK4\nTwin Turbo\",\n  \"brand\": \"Toyota\",\n  \"tags\": [\"jdm\", \"traffic\",],\n}";
        let parsed = parse_ac_json(messy).expect("should parse messy AC json");
        assert_eq!(parsed["brand"], "Toyota");
        assert_eq!(parsed["tags"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn detects_aci_online_throttle_lock_patterns() {
        assert!(script_has_online_throttle_lock(
            "local x = ac.INIConfig.onlineExtras(); cT:get('ACI_ENTITLEMENTS', id)"
        ));
        assert!(script_has_online_throttle_lock(
            "if ac.INIConfig.onlineExtras() == nil then ac.accessCarPhysics().gas=0 end"
        ));
        assert!(script_has_online_throttle_lock(
            "-- This file was protected using Luraph Obfuscator v14.7 [https://lura.ph/]"
        ));
        assert!(!script_has_online_throttle_lock(
            "function script.update(dt) local rpm = car.rpm end"
        ));
        assert!(!acd_key("nohesi_toyota_supra_mk5").is_empty());
    }
}
