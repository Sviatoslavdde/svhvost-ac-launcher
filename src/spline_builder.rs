use crate::scanner::parse_ac_json;
use serde_json::Value;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackSplineSource {
    NativeAip,
    NativeFastLaneAi,
    ConvertedFromTrafficJson,
    ConvertedFromOtherAi,
    None,
}

impl TrackSplineSource {
    pub fn badge(&self) -> &'static str {
        match self {
            TrackSplineSource::NativeAip => "AI Traffic (AIP)",
            TrackSplineSource::NativeFastLaneAi => "AI Traffic (AI)",
            TrackSplineSource::ConvertedFromTrafficJson => "2REAL -> AI Traffic",
            TrackSplineSource::ConvertedFromOtherAi => "Spline -> AI Traffic",
            TrackSplineSource::None => "No Spline",
        }
    }

    pub fn has_traffic(&self) -> bool {
        !matches!(self, TrackSplineSource::None)
    }
}

#[derive(Debug, Clone, Default)]
pub struct DiscoveredTrackSplines {
    pub aip_files: Vec<PathBuf>,
    pub fast_lane_files: Vec<PathBuf>,
    pub other_ai_files: Vec<PathBuf>,
    pub traffic_json_files: Vec<PathBuf>,
}

impl DiscoveredTrackSplines {
    pub fn best_source(&self) -> TrackSplineSource {
        if !self.aip_files.is_empty() {
            TrackSplineSource::NativeAip
        } else if !self.fast_lane_files.is_empty() {
            TrackSplineSource::NativeFastLaneAi
        } else if !self.traffic_json_files.is_empty() {
            TrackSplineSource::ConvertedFromTrafficJson
        } else if !self.other_ai_files.is_empty() {
            TrackSplineSource::ConvertedFromOtherAi
        } else {
            TrackSplineSource::None
        }
    }
}

/// Recursively scan a track directory (up to depth 6) for ANY traffic spline assets:
/// `fast_lane.aip`, `fast_lane*.ai`, `*.ai.candidate`, `pit_lane.ai`, `ideal_line.ai`, `traffic.json`!
pub fn discover_track_splines(track_root: &Path, preferred_layout: &str) -> DiscoveredTrackSplines {
    let mut found = DiscoveredTrackSplines::default();
    if !track_root.is_dir() {
        return found;
    }

    walk_for_splines(track_root, &mut found, 0);
    sort_discovered_for_layout(&mut found, preferred_layout);
    found
}

fn sort_discovered_for_layout(found: &mut DiscoveredTrackSplines, preferred_layout: &str) {
    let layout_lower = preferred_layout.trim().to_lowercase();
    let score_path = |p: &PathBuf| -> u8 {
        let s = p.to_string_lossy().to_lowercase();
        if !layout_lower.is_empty() && s.contains(&layout_lower) {
            0
        } else if s.contains("traffic") {
            1
        } else if s.contains("\\ai\\") || s.contains("/ai/") {
            2
        } else {
            3
        }
    };

    found.aip_files.sort_by_key(&score_path);
    found.fast_lane_files.sort_by_key(&score_path);
    found.traffic_json_files.sort_by_key(&score_path);
    found.other_ai_files.sort_by_key(&score_path);
}

fn walk_for_splines(dir: &Path, out: &mut DiscoveredTrackSplines, depth: u32) {
    if depth > 6 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            // Skip asset-heavy folders that never contain AI traffic splines
            if matches!(
                name.as_str(),
                "skins"
                    | "ui"
                    | "sfx"
                    | "texture"
                    | "textures"
                    | "animations"
                    | "cameras"
                    | "extension"
                    | "ghosts"
                    | "replays"
                    | "templates"
                    | "kn5"
                    | "preview"
            ) {
                continue;
            }
            walk_for_splines(&entry.path(), out, depth + 1);
        } else if ft.is_file() {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if name == "fast_lane.aip" || name.ends_with(".aip") {
                out.aip_files.push(entry.path());
            } else if (name.starts_with("fast_lane")
                && (name.ends_with(".ai") || name.ends_with(".ai.candidate")))
                || name == "fast_lane.ai"
            {
                out.fast_lane_files.push(entry.path());
            } else if name == "traffic.json" || (name.contains("traffic") && name.ends_with(".json"))
            {
                out.traffic_json_files.push(entry.path());
            } else if name.ends_with(".ai") || name.ends_with(".ai.candidate") {
                out.other_ai_files.push(entry.path());
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    fn sub(self, o: Self) -> Self {
        Self {
            x: self.x - o.x,
            y: self.y - o.y,
            z: self.z - o.z,
        }
    }

    fn add(self, o: Self) -> Self {
        Self {
            x: self.x + o.x,
            y: self.y + o.y,
            z: self.z + o.z,
        }
    }

    fn dist(self, o: Self) -> f32 {
        let d = self.sub(o);
        (d.x * d.x + d.y * d.y + d.z * d.z).sqrt()
    }

    fn lerp(self, o: Self, t: f32) -> Self {
        Self {
            x: self.x + (o.x - self.x) * t,
            y: self.y + (o.y - self.y) * t,
            z: self.z + (o.z - self.z) * t,
        }
    }
}

/// Write a native AssettoServer Version -1 (`FromFileVn1` in `FastLaneParser.cs`) binary AI spline!
/// Exact layout:
/// - `i32` version = -1
/// - `i32` detailCount = N
/// - N times: `f32 x`, `f32 y`, `f32 z`, `f32 radius`, `f32 camber`
pub fn write_fast_lane_vn1(path: &Path, raw_points: &[Vec3], loop_closed: bool) -> Result<usize, String> {
    if raw_points.len() < 4 {
        return Err("Not enough points for an AI spline (minimum 4 required).".into());
    }

    // Resample polyline to evenly spaced ~5m points so AssettoServer spawns & tracks traffic smoothly!
    let pts = resample_polyline(raw_points, 5.0, loop_closed);
    if pts.len() < 4 {
        return Err("Spline is too short after resampling.".into());
    }

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    let mut file = fs::File::create(path)
        .map_err(|e| format!("Failed to create {}: {}", path.display(), e))?;

    // Version -1
    file.write_all(&(-1_i32).to_le_bytes())
        .map_err(|e| e.to_string())?;
    file.write_all(&(pts.len() as i32).to_le_bytes())
        .map_err(|e| e.to_string())?;

    let n = pts.len();
    for i in 0..n {
        let p = pts[i];
        let prev = if i == 0 {
            if loop_closed { pts[n - 1] } else { pts[0] }
        } else {
            pts[i - 1]
        };
        let next = if i + 1 == n {
            if loop_closed { pts[0] } else { pts[n - 1] }
        } else {
            pts[i + 1]
        };

        let radius = estimate_turn_radius(prev, p, next);
        let camber: f32 = 0.0;

        file.write_all(&p.x.to_le_bytes()).map_err(|e| e.to_string())?;
        file.write_all(&p.y.to_le_bytes()).map_err(|e| e.to_string())?;
        file.write_all(&p.z.to_le_bytes()).map_err(|e| e.to_string())?;
        file.write_all(&radius.to_le_bytes()).map_err(|e| e.to_string())?;
        file.write_all(&camber.to_le_bytes()).map_err(|e| e.to_string())?;
    }

    Ok(pts.len())
}

fn resample_polyline(raw: &[Vec3], step_m: f32, loop_closed: bool) -> Vec<Vec3> {
    let mut out = Vec::with_capacity(raw.len() * 2);
    if raw.is_empty() {
        return out;
    }
    out.push(raw[0]);

    let seg_count = if loop_closed { raw.len() } else { raw.len() - 1 };
    let mut carry = 0.0_f32;

    for i in 0..seg_count {
        let a = raw[i];
        let b = raw[(i + 1) % raw.len()];
        let seg_len = a.dist(b);
        if seg_len < 0.05 {
            continue;
        }
        let mut d = step_m - carry;
        while d <= seg_len {
            let t = (d / seg_len).clamp(0.0, 1.0);
            out.push(a.lerp(b, t));
            d += step_m;
        }
        carry = seg_len - (d - step_m);
    }

    if !loop_closed {
        if let Some(&last) = raw.last() {
            if out.last().map(|p| p.dist(last)).unwrap_or(99.0) > 1.0 {
                out.push(last);
            }
        }
    }

    out
}

fn estimate_turn_radius(a: Vec3, b: Vec3, c: Vec3) -> f32 {
    let ab = b.sub(a);
    let bc = c.sub(b);
    let l1 = (ab.x * ab.x + ab.z * ab.z).sqrt();
    let l2 = (bc.x * bc.x + bc.z * bc.z).sqrt();
    if l1 < 0.1 || l2 < 0.1 {
        return 500.0;
    }
    let dot = ((ab.x * bc.x + ab.z * bc.z) / (l1 * l2)).clamp(-1.0, 1.0);
    let angle = dot.acos();
    if angle < 0.005 {
        500.0
    } else {
        ((l1 + l2) * 0.5 / angle).clamp(18.0, 500.0)
    }
}

/// Offset a spline laterally on the XZ plane (positive = right, negative = left) to generate multi-lane traffic!
pub fn offset_spline_lateral(points: &[Vec3], offset_m: f32, loop_closed: bool) -> Vec<Vec3> {
    let n = points.len();
    if n < 2 {
        return points.to_vec();
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let prev = if i == 0 {
            if loop_closed { points[n - 1] } else { points[0] }
        } else {
            points[i - 1]
        };
        let next = if i + 1 == n {
            if loop_closed { points[0] } else { points[n - 1] }
        } else {
            points[i + 1]
        };
        let dir = next.sub(prev);
        let horiz_len = (dir.x * dir.x + dir.z * dir.z).sqrt();
        if horiz_len < 0.001 {
            out.push(points[i]);
        } else {
            // Right-hand perpendicular in AC XZ plane
            let rx = -dir.z / horiz_len;
            let rz = dir.x / horiz_len;
            out.push(points[i].add(Vec3 {
                x: rx * offset_m,
                y: 0.0,
                z: rz * offset_m,
            }));
        }
    }
    out
}

/// Read point positions from an existing Assetto Corsa `fast_lane.ai` (Version 7 or Version -1).
pub fn read_fast_lane_points(path: &Path) -> Result<(Vec<Vec3>, bool), String> {
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    let version = read_i32(&mut file).map_err(|e| e.to_string())?;
    let mut pts = Vec::new();

    match version {
        7 => {
            let count = read_i32(&mut file).map_err(|e| e.to_string())?;
            let _lap_time = read_i32(&mut file).map_err(|e| e.to_string())?;
            let _sample_cnt = read_i32(&mut file).map_err(|e| e.to_string())?;
            if count <= 0 || count > 2_000_000 {
                return Err("Invalid point count in fast_lane.ai".into());
            }
            pts.reserve(count as usize);
            for _ in 0..count {
                let x = read_f32(&mut file).map_err(|e| e.to_string())?;
                let y = read_f32(&mut file).map_err(|e| e.to_string())?;
                let z = read_f32(&mut file).map_err(|e| e.to_string())?;
                let _dist = read_f32(&mut file).map_err(|e| e.to_string())?;
                let _id = read_i32(&mut file).map_err(|e| e.to_string())?;
                pts.push(Vec3 { x, y, z });
            }
        }
        -1 => {
            let count = read_i32(&mut file).map_err(|e| e.to_string())?;
            if count <= 0 || count > 2_000_000 {
                return Err("Invalid point count in fast_lane.ai (V-1)".into());
            }
            pts.reserve(count as usize);
            for _ in 0..count {
                let x = read_f32(&mut file).map_err(|e| e.to_string())?;
                let y = read_f32(&mut file).map_err(|e| e.to_string())?;
                let z = read_f32(&mut file).map_err(|e| e.to_string())?;
                let _radius = read_f32(&mut file).map_err(|e| e.to_string())?;
                let _camber = read_f32(&mut file).map_err(|e| e.to_string())?;
                pts.push(Vec3 { x, y, z });
            }
        }
        other => {
            return Err(format!("Unknown AI spline version: {}", other));
        }
    }

    let closed = if pts.len() >= 2 {
        pts[0].dist(*pts.last().unwrap()) < 50.0
    } else {
        false
    };
    Ok((pts, closed))
}

fn read_i32<R: Read>(r: &mut R) -> io::Result<i32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(i32::from_le_bytes(b))
}

fn read_f32<R: Read>(r: &mut R) -> io::Result<f32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(f32::from_le_bytes(b))
}

fn parse_point_value(v: &Value) -> Option<Vec3> {
    if let Some(arr) = v.as_array() {
        if arr.len() >= 3 {
            let x = arr[0].as_f64()? as f32;
            let y = arr[1].as_f64()? as f32;
            let z = arr[2].as_f64()? as f32;
            return Some(Vec3 { x, y, z });
        }
    } else if let Some(obj) = v.as_object() {
        let x = obj.get("x").or_else(|| obj.get("X"))?.as_f64()? as f32;
        let y = obj.get("y").or_else(|| obj.get("Y"))?.as_f64()? as f32;
        let z = obj.get("z").or_else(|| obj.get("Z"))?.as_f64()? as f32;
        return Some(Vec3 { x, y, z });
    }
    None
}

/// Convert a CSP Traffic Planner / 2REAL `traffic.json` file into AssettoServer-ready `fast_lane_*.ai` files!
pub fn convert_traffic_json_to_fast_lanes(
    traffic_json_path: &Path,
    dest_ai_dir: &Path,
    lane_width_m: f32,
) -> Result<u32, String> {
    let raw = fs::read_to_string(traffic_json_path)
        .map_err(|e| format!("Failed to read {}: {}", traffic_json_path.display(), e))?;
    let json = parse_ac_json(&raw)
        .ok_or_else(|| format!("JSON parse error in {}", traffic_json_path.display()))?;

    let mut extracted_lanes: Vec<(Vec<Vec3>, bool)> = Vec::new();

    // Format 1: { "lanes": [ { "points": [...], "loop": true } ] }
    // Format 2: { "lines": [ { "points": [...] } ] }
    let lane_arrays = [json.get("lanes"), json.get("lines")];
    for maybe_arr in lane_arrays.into_iter().flatten() {
        if let Some(lanes) = maybe_arr.as_array() {
            for lane in lanes {
                let loop_flag = lane.get("loop").and_then(|b| b.as_bool()).unwrap_or(false);
                let Some(pts_val) = lane.get("points").and_then(|p| p.as_array()) else {
                    continue;
                };
                let pts: Vec<Vec3> = pts_val.iter().filter_map(parse_point_value).collect();
                if pts.len() >= 4 {
                    let auto_closed = loop_flag || pts[0].dist(*pts.last().unwrap()) < 45.0;
                    extracted_lanes.push((pts, auto_closed));
                }
            }
        }
    }

    if extracted_lanes.is_empty() {
        return Err("No lanes/points found in traffic.json.".into());
    }

    fs::create_dir_all(dest_ai_dir).map_err(|e| e.to_string())?;
    let mut written = 0u32;

    for (idx, (pts, closed)) in extracted_lanes.iter().enumerate() {
        let fname = if idx == 0 {
            "fast_lane.ai".to_string()
        } else {
            format!("fast_lane_{}.ai", idx)
        };
        if write_fast_lane_vn1(&dest_ai_dir.join(fname), pts, *closed).is_ok() {
            written += 1;
        }
    }

    // If only 1 lane existed in traffic.json, add a parallel 2nd lane so players can weave!
    if written == 1 {
        let (pts, closed) = &extracted_lanes[0];
        let shifted = offset_spline_lateral(pts, lane_width_m.clamp(3.0, 4.2), *closed);
        if write_fast_lane_vn1(&dest_ai_dir.join("fast_lane_shashki_2.ai"), &shifted, *closed).is_ok() {
            written += 1;
        }
    }

    Ok(written)
}

/// Build/populate `dest_ai_dir` with valid `AssettoServer` AI splines (`fast_lane.aip` or `fast_lane*.ai`)
/// from whatever spline/traffic files exist anywhere inside `src_track_root` (or existing `dst_track_root`).
/// Optionally expands a single racing spline into 2 parallel lanes for weaving.
pub fn build_server_ai_folder(
    src_track_root: &Path,
    dst_track_root: &Path,
    layout: &str,
    auto_multilane_shashki: bool,
    lane_width_m: f32,
) -> Result<(bool, String), String> {
    let mut found = discover_track_splines(src_track_root, layout);
    if found.best_source() == TrackSplineSource::None {
        found = discover_track_splines(dst_track_root, layout);
    }

    let root_ai_dir = dst_track_root.join("ai");
    let layout_ai_dir = if !layout.trim().is_empty() {
        Some(dst_track_root.join(layout.trim()).join("ai"))
    } else {
        None
    };

    // Clear stale generated shashki lanes before writing fresh ones
    let prepare_dir = |d: &Path| -> Result<(), String> {
        fs::create_dir_all(d).map_err(|e| e.to_string())?;
        Ok(())
    };

    match found.best_source() {
        TrackSplineSource::NativeAip => {
            let src_aip = &found.aip_files[0];
            prepare_dir(&root_ai_dir)?;
            let target_root = root_ai_dir.join("fast_lane.aip");
            if src_aip != &target_root {
                fs::copy(src_aip, &target_root).map_err(|e| e.to_string())?;
            }
            if let Some(lay_dir) = &layout_ai_dir {
                prepare_dir(lay_dir)?;
                let target_lay = lay_dir.join("fast_lane.aip");
                if src_aip != &target_lay {
                    fs::copy(src_aip, &target_lay).map_err(|e| e.to_string())?;
                }
            }
            Ok((
                true,
                format!(
                    "Loaded AI traffic package fast_lane.aip ({})",
                    src_aip.file_name().unwrap_or_default().to_string_lossy()
                ),
            ))
        }
        TrackSplineSource::NativeFastLaneAi => {
            // Take all fast_lane*.ai files in the best matching folder
            let best_parent = found.fast_lane_files[0].parent().unwrap_or(src_track_root);
            let same_folder_files: Vec<&PathBuf> = found
                .fast_lane_files
                .iter()
                .filter(|p| p.parent() == Some(best_parent))
                .collect();

            prepare_dir(&root_ai_dir)?;
            let mut copied_count = 0u32;
            let mut first_copied_path: Option<PathBuf> = None;

            for (idx, src_file) in same_folder_files.iter().enumerate() {
                let raw_name = src_file
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                let clean_name = if raw_name.to_lowercase().ends_with(".ai.candidate") {
                    raw_name.trim_end_matches(".candidate").to_string()
                } else if idx == 0 && !raw_name.to_lowercase().starts_with("fast_lane") {
                    "fast_lane.ai".to_string()
                } else {
                    raw_name
                };
                let dst_path = root_ai_dir.join(&clean_name);
                if src_file.as_path() != dst_path.as_path() {
                    fs::copy(src_file, &dst_path).map_err(|e| e.to_string())?;
                }
                if first_copied_path.is_none() {
                    first_copied_path = Some(dst_path);
                }
                copied_count += 1;
            }

            // Copy config.yml if present next to fast_lane*.ai
            let cfg_yml = best_parent.join("config.yml");
            if cfg_yml.is_file() {
                let _ = fs::copy(&cfg_yml, root_ai_dir.join("config.yml"));
            }

            // If only 1 lane exists and multi-lane shashki expansion is enabled, synthesize a parallel lane!
            let mut expanded_note = String::new();
            if copied_count == 1 && auto_multilane_shashki {
                if let Some(base_ai) = &first_copied_path {
                    if let Ok((pts, closed)) = read_fast_lane_points(base_ai) {
                        let shifted = offset_spline_lateral(&pts, lane_width_m.clamp(3.0, 4.0), closed);
                        if write_fast_lane_vn1(
                            &root_ai_dir.join("fast_lane_shashki_2.ai"),
                            &shifted,
                            closed,
                        )
                        .is_ok()
                        {
                            copied_count += 1;
                            expanded_note = " + parallel weaving lane".to_string();
                        }
                    }
                }
            }

            if let Some(lay_dir) = &layout_ai_dir {
                crate::mod_installer::copy_dir_recursive(&root_ai_dir, lay_dir)?;
            }

            Ok((
                true,
                format!(
                    "AI traffic ready ({} lane(s){}).",
                    copied_count, expanded_note
                ),
            ))
        }
        TrackSplineSource::ConvertedFromTrafficJson => {
            let src_json = &found.traffic_json_files[0];
            let lanes = convert_traffic_json_to_fast_lanes(src_json, &root_ai_dir, lane_width_m)?;
            if let Some(lay_dir) = &layout_ai_dir {
                crate::mod_installer::copy_dir_recursive(&root_ai_dir, lay_dir)?;
            }
            Ok((
                true,
                format!(
                    "Auto-converted 2REAL/CSP traffic.json -> {} AI traffic lane(s) for AssettoServer.",
                    lanes
                ),
            ))
        }
        TrackSplineSource::ConvertedFromOtherAi => {
            let src_ai = &found.other_ai_files[0];
            prepare_dir(&root_ai_dir)?;
            let dst_main = root_ai_dir.join("fast_lane.ai");
            fs::copy(src_ai, &dst_main).map_err(|e| e.to_string())?;
            let mut lanes = 1u32;

            if auto_multilane_shashki {
                if let Ok((pts, closed)) = read_fast_lane_points(&dst_main) {
                    let shifted = offset_spline_lateral(&pts, lane_width_m.clamp(3.0, 4.0), closed);
                    if write_fast_lane_vn1(
                        &root_ai_dir.join("fast_lane_shashki_2.ai"),
                        &shifted,
                        closed,
                    )
                    .is_ok()
                    {
                        lanes += 1;
                    }
                }
            }

            if let Some(lay_dir) = &layout_ai_dir {
                crate::mod_installer::copy_dir_recursive(&root_ai_dir, lay_dir)?;
            }

            Ok((
                true,
                format!(
                    "Adapted {} into {} AI traffic lane(s).",
                    src_ai.file_name().unwrap_or_default().to_string_lossy(),
                    lanes
                ),
            ))
        }
        TrackSplineSource::None => Ok((
            false,
            "No fast_lane.ai(p) or traffic.json found in this track folder.".to_string(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_traffic_json_into_valid_vn1_fast_lanes() {
        let dir = std::env::temp_dir().join("ac_launcher_spline_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let json_path = dir.join("traffic.json");
        let sample = r#"{
            "lanes": [
                {
                    "id": 1,
                    "loop": true,
                    "points": [
                        {"x": 0.0, "y": 0.0, "z": 0.0},
                        {"x": 100.0, "y": 0.0, "z": 0.0},
                        {"x": 100.0, "y": 0.0, "z": 100.0},
                        {"x": 0.0, "y": 0.0, "z": 100.0}
                    ]
                }
            ]
        }"#;
        fs::write(&json_path, sample).unwrap();

        let ai_dir = dir.join("ai");
        let count = convert_traffic_json_to_fast_lanes(&json_path, &ai_dir, 3.5).unwrap();
        assert_eq!(count, 2, "should generate main lane + parallel shashki lane");

        let (pts, closed) = read_fast_lane_points(&ai_dir.join("fast_lane.ai")).unwrap();
        assert!(closed);
        assert!(pts.len() >= 60, "should resample every ~5m: got {}", pts.len());

        let _ = fs::remove_dir_all(&dir);
    }
}
