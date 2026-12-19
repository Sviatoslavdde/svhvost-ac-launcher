use crate::generator::collect_required_cars;
use crate::models::ServerProfile;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Default)]
pub struct InstallReport {
    pub source_name: String,
    pub installed_cars: Vec<String>,
    pub installed_tracks: Vec<String>,
    pub installed_traffic_files: Vec<String>,
    pub installed_server: bool,
    pub notes: Vec<String>,
}

impl InstallReport {
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if self.installed_server {
            parts.push("AssettoServer".to_string());
        }
        if !self.installed_cars.is_empty() {
            parts.push(format!("cars: {}", self.installed_cars.join(", ")));
        }
        if !self.installed_tracks.is_empty() {
            parts.push(format!("tracks: {}", self.installed_tracks.join(", ")));
        }
        if !self.installed_traffic_files.is_empty() {
            parts.push(format!(
                "AI traffic ({} file(s))",
                self.installed_traffic_files.len()
            ));
        }
        if parts.is_empty() {
            format!("Processed '{}', no recognized AC mod files found.", self.source_name)
        } else {
            format!("Installed from '{}': {}", self.source_name, parts.join(" | "))
        }
    }
}

/// Extract a `.zip` archive safely using native Rust `zip` crate.
pub fn extract_zip_native(archive_path: &Path, dest_dir: &Path) -> Result<(), String> {
    let file = fs::File::open(archive_path)
        .map_err(|e| format!("Failed to open archive {}: {}", archive_path.display(), e))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| format!("ZIP read error {}: {}", archive_path.display(), e))?;

    fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel_path) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };
        let out_path = dest_dir.join(rel_path);

        if entry.is_dir() {
            fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut outfile = fs::File::create(&out_path).map_err(|e| e.to_string())?;
            io::copy(&mut entry, &mut outfile).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Extract `.zip`, `.7z`, `.rar`, or `.tar` into `dest_dir`.
pub fn extract_archive_any(archive_path: &Path, dest_dir: &Path) -> Result<(), String> {
    let ext = archive_path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();

    if ext == "zip" {
        return extract_zip_native(archive_path, dest_dir);
    }

    fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;

    // Native pure-Rust .7z extraction (works on EVERY PC without 7-Zip installed — ideal for SRP .7z!)
    if ext == "7z" {
        if sevenz_rust::decompress_file(archive_path, dest_dir).is_ok() {
            return Ok(());
        }
    }

    // Try 7-Zip first if installed (handles .7z, .rar, .zip reliably)
    let seven_zip_paths = [
        r"C:\Program Files\7-Zip\7z.exe",
        r"C:\Program Files (x86)\7-Zip\7z.exe",
        "7z",
    ];
    for sz in seven_zip_paths {
        if Path::new(sz).is_file() || sz == "7z" {
            let mut cmd = Command::new(sz);
            cmd.arg("x")
                .arg("-y")
                .arg(format!("-o{}", dest_dir.display()))
                .arg(archive_path);
            #[cfg(windows)]
            cmd.creation_flags(CREATE_NO_WINDOW);

            if let Ok(status) = cmd.status() {
                if status.success() {
                    return Ok(());
                }
            }
        }
    }

    // Try WinRAR / UnRAR for .rar
    if ext == "rar" {
        let rar_paths = [
            r"C:\Program Files\WinRAR\UnRAR.exe",
            r"C:\Program Files\WinRAR\WinRAR.exe",
            r"C:\Program Files (x86)\WinRAR\UnRAR.exe",
        ];
        for rar in rar_paths {
            if Path::new(rar).is_file() {
                let mut cmd = Command::new(rar);
                cmd.arg("x").arg("-y").arg(archive_path).arg(dest_dir);
                #[cfg(windows)]
                cmd.creation_flags(CREATE_NO_WINDOW);
                if let Ok(status) = cmd.status() {
                    if status.success() {
                        return Ok(());
                    }
                }
            }
        }
    }

    // Fallback: built-in Windows tar.exe (bsdtar supports .zip, .7z, .tar on Win10/11)
    let mut cmd = Command::new("tar");
    cmd.arg("-xf").arg(archive_path).arg("-C").arg(dest_dir);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    if let Ok(status) = cmd.status() {
        if status.success() {
            return Ok(());
        }
    }

    Err(format!(
        "Failed to extract .{}. Install 7-Zip or drop a .zip / extracted folder.",
        ext
    ))
}

/// Recursively copy a directory into destination, merging existing directories.
pub fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("Failed to create {}: {}", dst.display(), e))?;
    let entries = fs::read_dir(src)
        .map_err(|e| format!("Failed to read {}: {}", src.display(), e))?;

    for entry in entries.flatten() {
        let s_path = entry.path();
        let d_path = dst.join(entry.file_name());
        if s_path.is_dir() {
            copy_dir_recursive(&s_path, &d_path)?;
        } else {
            if let Some(p) = d_path.parent() {
                fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            fs::copy(&s_path, &d_path).map_err(|e| {
                format!(
                    "Copy failed {} -> {}: {}",
                    s_path.display(),
                    d_path.display(),
                    e
                )
            })?;
        }
    }
    Ok(())
}

/// Content Manager style smart installer: accepts a `.zip`/`.7z`/`.rar`, `.ai`/`.aip` spline, or folder!
pub fn install_dropped_path(
    dropped: &Path,
    ac_root: &Path,
    server_dir: &Path,
    active_track_id: &str,
    active_track_layout: &str,
) -> Result<InstallReport, String> {
    let source_name = dropped
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("mod")
        .to_string();

    let mut report = InstallReport {
        source_name: source_name.clone(),
        ..Default::default()
    };

    // Case 0: Direct single AI spline file dropped (.ai / .aip / traffic.json)
    if dropped.is_file() {
        let lower = source_name.to_lowercase();
        if lower.ends_with(".ai") || lower.ends_with(".aip") || lower == "traffic.json" {
            let track_id = if active_track_id.trim().is_empty() {
                return Err("Select a track first before installing an AI traffic spline.".into());
            } else {
                active_track_id.trim()
            };
            let mut target = ac_root.join("content").join("tracks").join(track_id);
            if !active_track_layout.trim().is_empty() && target.join(active_track_layout.trim()).is_dir() {
                target = target.join(active_track_layout.trim());
            }
            let target_dir = if lower == "traffic.json" {
                target.join("data")
            } else {
                target.join("ai")
            };
            fs::create_dir_all(&target_dir).map_err(|e| e.to_string())?;
            fs::copy(dropped, target_dir.join(&source_name)).map_err(|e| e.to_string())?;
            report.installed_traffic_files.push(source_name);
            report
                .notes
                .push(format!("Spline copied to {}", target_dir.display()));
            return Ok(report);
        }
    }

    // If archive, extract to temporary staging dir first
    let mut temp_staging: Option<PathBuf> = None;
    let scan_root = if dropped.is_file() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let stage = crate::presets::data_dir()
            .join("tmp_extract")
            .join(format!("mod_{}", stamp));
        extract_archive_any(dropped, &stage)?;
        temp_staging = Some(stage.clone());
        stage
    } else if dropped.is_dir() {
        dropped.to_path_buf()
    } else {
        return Err(format!("Path does not exist: {}", dropped.display()));
    };

    let result = inspect_and_install_tree(
        &scan_root,
        ac_root,
        server_dir,
        active_track_id,
        active_track_layout,
        &mut report,
        0,
    );

    if let Some(tmp) = temp_staging {
        let _ = fs::remove_dir_all(tmp);
    }

    result?;
    Ok(report)
}

fn is_car_dir(dir: &Path) -> bool {
    dir.join("ui").join("ui_car.json").is_file()
        || dir.join("data.acd").is_file()
        || dir.join("data").join("car.ini").is_file()
        || (dir.join("sfx").is_dir() && dir.join("skins").is_dir())
}

fn is_track_dir(dir: &Path) -> bool {
    if dir.join("ui").join("ui_track.json").is_file() || dir.join("models.ini").is_file() {
        return true;
    }
    let ui_dir = dir.join("ui");
    if ui_dir.is_dir() {
        if let Ok(entries) = fs::read_dir(&ui_dir) {
            for e in entries.flatten() {
                if e.path().join("ui_track.json").is_file() {
                    return true;
                }
            }
        }
    }
    false
}

fn inspect_and_install_tree(
    dir: &Path,
    ac_root: &Path,
    server_dir: &Path,
    active_track_id: &str,
    active_track_layout: &str,
    report: &mut InstallReport,
    depth: u32,
) -> Result<(), String> {
    if depth > 5 {
        return Ok(());
    }

    // 1. Check if this folder is AssettoServer / acServer
    if dir.join("AssettoServer.exe").is_file() || dir.join("acServer.exe").is_file() {
        copy_dir_recursive(dir, server_dir)?;
        report.installed_server = true;
        report
            .notes
            .push(format!("Server installed into {}", server_dir.display()));
        return Ok(());
    }

    // 2. Check if this folder mirrors AC root (`content/`, `extension/`, `apps/`, `system/`)
    let has_content = dir.join("content").is_dir();
    let has_extension = dir.join("extension").is_dir();
    let has_apps = dir.join("apps").is_dir();
    if has_content || has_extension || has_apps {
        if !ac_root.is_dir() {
            return Err("Set your Assetto Corsa folder in Settings first.".into());
        }
        if has_content {
            let cars_src = dir.join("content").join("cars");
            if cars_src.is_dir() {
                if let Ok(entries) = fs::read_dir(&cars_src) {
                    for e in entries.flatten() {
                        if e.path().is_dir() {
                            let id = e.file_name().to_string_lossy().to_string();
                            copy_dir_recursive(&e.path(), &ac_root.join("content").join("cars").join(&id))?;
                            report.installed_cars.push(id);
                        }
                    }
                }
            }
            let tracks_src = dir.join("content").join("tracks");
            if tracks_src.is_dir() {
                if let Ok(entries) = fs::read_dir(&tracks_src) {
                    for e in entries.flatten() {
                        if e.path().is_dir() {
                            let id = e.file_name().to_string_lossy().to_string();
                            copy_dir_recursive(
                                &e.path(),
                                &ac_root.join("content").join("tracks").join(&id),
                            )?;
                            report.installed_tracks.push(id);
                        }
                    }
                }
            }
            // Copy any other subfolders inside content/ (e.g. weather, fonts, driver, gui)
            if let Ok(entries) = fs::read_dir(dir.join("content")) {
                for e in entries.flatten() {
                    let name = e.file_name().to_string_lossy().to_lowercase();
                    if name != "cars" && name != "tracks" {
                        let dst = ac_root.join("content").join(e.file_name());
                        if e.path().is_dir() {
                            copy_dir_recursive(&e.path(), &dst)?;
                        } else {
                            let _ = fs::copy(e.path(), dst);
                        }
                    }
                }
            }
        }
        if has_extension {
            copy_dir_recursive(&dir.join("extension"), &ac_root.join("extension"))?;
            report.notes.push("Installed CSP files (extension/)".into());
        }
        if has_apps {
            copy_dir_recursive(&dir.join("apps"), &ac_root.join("apps"))?;
            report.notes.push("Installed AC apps (apps/)".into());
        }
        return Ok(());
    }

    // 3. Check if `dir` itself is a Car mod
    if is_car_dir(dir) {
        if !ac_root.is_dir() {
            return Err("Set your Assetto Corsa folder first.".into());
        }
        let id = dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("custom_car")
            .to_string();
        copy_dir_recursive(dir, &ac_root.join("content").join("cars").join(&id))?;
        report.installed_cars.push(id);
        return Ok(());
    }

    // 4. Check if `dir` itself is a Track mod
    if is_track_dir(dir) {
        if !ac_root.is_dir() {
            return Err("Set your Assetto Corsa folder first.".into());
        }
        let id = dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("custom_track")
            .to_string();
        copy_dir_recursive(dir, &ac_root.join("content").join("tracks").join(&id))?;
        report.installed_tracks.push(id);
        return Ok(());
    }

    // 5. Check if `dir` contains direct AI spline files (e.g. a traffic spline pack!)
    let mut ai_files = Vec::new();
    let mut subdirs = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                subdirs.push(p);
            } else {
                let lower = e.file_name().to_string_lossy().to_lowercase();
                if lower.ends_with(".ai") || lower.ends_with(".aip") || lower == "traffic.json" {
                    ai_files.push(p);
                }
            }
        }
    }

    if !ai_files.is_empty() && !active_track_id.trim().is_empty() && ac_root.is_dir() {
        let mut target = ac_root.join("content").join("tracks").join(active_track_id.trim());
        if !active_track_layout.trim().is_empty() && target.join(active_track_layout.trim()).is_dir() {
            target = target.join(active_track_layout.trim());
        }
        for af in ai_files {
            let fname = af.file_name().unwrap_or_default().to_string_lossy().to_string();
            let sub = if fname.eq_ignore_ascii_case("traffic.json") {
                target.join("data")
            } else {
                target.join("ai")
            };
            fs::create_dir_all(&sub).map_err(|e| e.to_string())?;
            fs::copy(&af, sub.join(&fname)).map_err(|e| e.to_string())?;
            report.installed_traffic_files.push(fname);
        }
    }

    // 6. Otherwise recurse into wrapper directories (e.g. `cars/`, `tracks/`, `ModPack_v1/`)
    for sub in subdirs {
        inspect_and_install_tree(
            &sub,
            ac_root,
            server_dir,
            active_track_id,
            active_track_layout,
            report,
            depth + 1,
        )?;
    }

    Ok(())
}

#[derive(Debug, Clone)]
pub struct SyncResult {
    pub message: String,
    pub has_ai_spline: bool,
}

/// Sync lightweight server-side track data (`ai/`, `data/`, `ui/`, `surfaces.ini`) and selected car `data.acd`
/// from the Assetto Corsa installation into `<server_dir>/content/` so AssettoServer AI traffic works out of the box!
/// Uses `spline_builder` to auto-discover `.aip`/`.ai`/`.candidate`, convert 2REAL/CSP `traffic.json`,
/// and optionally synthesize a parallel 2nd lane for weaving.
pub fn sync_server_content_for_traffic(profile: &ServerProfile) -> Result<SyncResult, String> {
    let ac_root = Path::new(profile.ac_root_dir.trim());
    let server_dir = Path::new(profile.server_dir.trim());

    if !ac_root.is_dir() {
        return Err("Set a valid Assetto Corsa folder to sync traffic and track files.".into());
    }
    if profile.server_dir.trim().is_empty() {
        return Err("Set your server folder (AssettoServer.exe).".into());
    }
    fs::create_dir_all(server_dir).map_err(|e| e.to_string())?;

    let mut synced_cars = 0u32;
    let mut synced_ai_files = 0u32;
    let mut has_ai_spline = false;
    let mut spline_detail = String::new();

    // 1. Sync selected track lightweight server files (ai/, data/, ui/, models.ini, drs_zones.ini)
    if !profile.track_id.trim().is_empty() {
        let track_id = profile.track_id.trim();
        let layout = profile.track_layout.trim();
        let src_track = ac_root.join("content").join("tracks").join(track_id);
        let dst_track = server_dir.join("content").join("tracks").join(track_id);

        if src_track.is_dir() {
            fs::create_dir_all(&dst_track).map_err(|e| e.to_string())?;
            synced_ai_files += sync_track_server_folder(&src_track, &dst_track)?;

            if !layout.is_empty() {
                let src_lay = src_track.join(layout);
                let dst_lay = dst_track.join(layout);
                if src_lay.is_dir() {
                    synced_ai_files += sync_track_server_folder(&src_lay, &dst_lay)?;
                }
            }
        }

        // Smart 4-stage AI spline discovery + 2REAL traffic.json conversion + Shashki multi-lane!
        let (mut ok_ai, mut detail) = crate::spline_builder::build_server_ai_folder(
            &src_track,
            &dst_track,
            layout,
            profile.traffic.auto_multilane_shashki,
            profile.traffic.lane_width_m,
        )?;

        // Auto-fetch verified online AI spline for Shutoko / Daikoku / Akina if missing locally!
        if !ok_ai && profile.traffic.enabled {
            if let Some(fetch_res) =
                crate::downloader::try_auto_fetch_known_spline_sync(track_id, ac_root, server_dir)
            {
                if let Ok(fetch_msg) = fetch_res {
                    let (ok2, _) = crate::spline_builder::build_server_ai_folder(
                        &src_track,
                        &dst_track,
                        layout,
                        profile.traffic.auto_multilane_shashki,
                        profile.traffic.lane_width_m,
                    )?;
                    ok_ai = ok2;
                    detail = fetch_msg;
                }
            }
        }

        // Optional mirror into `server/content/tracks/csp/<track>/` only when user explicitly
        // opts in to `force_csp_track_prefix` (disabled by default for CSP v0.3+ compatibility).
        if profile.photo_friends.force_csp_track_prefix && dst_track.is_dir() {
            let csp_track_dst = server_dir.join("content").join("tracks").join("csp").join(track_id);
            let _ = copy_dir_recursive(&dst_track, &csp_track_dst);
        }
        has_ai_spline = ok_ai;
        spline_detail = detail;
    }

    // 2. Sync selected cars (data.acd, data/, ui/ui_car.json) + any dedicated police mod if enabled
    let mut required_cars = collect_required_cars(profile);
    if profile.traffic.police_enabled {
        let cars_root = ac_root.join("content").join("cars");
        if let Ok(entries) = fs::read_dir(&cars_root) {
            for e in entries.flatten() {
                if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    let cid = e.file_name().to_string_lossy().to_string();
                    if crate::generator::is_police_car_keyword(&cid)
                        && !required_cars.iter().any(|x| x == &cid)
                    {
                        required_cars.push(cid);
                        break;
                    }
                }
            }
        }
    }
    for car_id in required_cars {
        let src_car = ac_root.join("content").join("cars").join(&car_id);
        if !src_car.is_dir() {
            continue;
        }
        let dst_car = server_dir.join("content").join("cars").join(&car_id);
        fs::create_dir_all(&dst_car).map_err(|e| e.to_string())?;

        let data_acd = src_car.join("data.acd");
        if data_acd.is_file() {
            let _ = fs::copy(&data_acd, dst_car.join("data.acd"));
        }
        let data_dir = src_car.join("data");
        if data_dir.is_dir() {
            let _ = copy_dir_recursive(&data_dir, &dst_car.join("data"));
        }
        let ui_json = src_car.join("ui").join("ui_car.json");
        if ui_json.is_file() {
            let _ = fs::create_dir_all(dst_car.join("ui"));
            let _ = fs::copy(&ui_json, dst_car.join("ui").join("ui_car.json"));
        }
        synced_cars += 1;
    }

    Ok(SyncResult {
        message: format!(
            "Synced with AssettoServer: cars ({}), track files ({}) - {}",
            synced_cars, synced_ai_files, spline_detail
        ),
        has_ai_spline,
    })
}

fn sync_track_server_folder(src: &Path, dst: &Path) -> Result<u32, String> {
    let mut count = 0u32;
    for sub in ["ai", "data", "ui"] {
        let s = src.join(sub);
        if s.is_dir() {
            copy_dir_recursive(&s, &dst.join(sub))?;
            count += 1;
        }
    }
    if let Ok(entries) = fs::read_dir(src) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_file() {
                let name = e.file_name().to_string_lossy().to_lowercase();
                if name.ends_with(".ini") || name.ends_with(".json") || name.ends_with(".ai") || name.ends_with(".aip") {
                    let _ = fs::copy(&p, dst.join(e.file_name()));
                    count += 1;
                }
            }
        }
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_car_and_track_folders_correctly() {
        let base = std::env::temp_dir().join("ac_launcher_unit_test_mod");
        let _ = fs::remove_dir_all(&base);
        let car_dir = base.join("my_supra");
        fs::create_dir_all(car_dir.join("ui")).unwrap();
        fs::write(car_dir.join("ui").join("ui_car.json"), r#"{"name":"Supra"}"#).unwrap();
        assert!(is_car_dir(&car_dir));
        assert!(!is_track_dir(&car_dir));

        let track_dir = base.join("my_map");
        fs::create_dir_all(track_dir.join("ui")).unwrap();
        fs::write(track_dir.join("ui").join("ui_track.json"), r#"{"name":"Map"}"#).unwrap();
        assert!(is_track_dir(&track_dir));

        let _ = fs::remove_dir_all(&base);
    }
}
