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
}
