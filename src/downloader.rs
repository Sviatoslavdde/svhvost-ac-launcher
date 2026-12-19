use crate::mod_installer::{extract_zip_native, install_dropped_path, InstallReport};
use serde_json::Value;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone)]
pub enum DownloadOutcome {
    AssettoServerInstalled { server_dir: PathBuf, version: String },
    DotnetInstalled(String),
    TrafficSplineInstalled { track_id: String, file_name: String },
    ModInstalled(InstallReport),
    Failed(String),
}

pub const SRP_TRACK_ID: &str = "shuto_revival_project_beta";
pub const SRP_OFFICIAL_WEBSITE_URL: &str = "https://shutokorevivalproject.com/#download";
pub const SRP_CAR_PACK_URL: &str = "https://files.shutokorevivalproject.com/SRP_Car_Pack_3.6.7z";

pub struct KnownSplineEntry {
    pub track_id: &'static str,
    pub display_name: &'static str,
    pub file_name: &'static str,
    pub url: &'static str,
    pub size_hint: &'static str,
}

pub const KNOWN_ONLINE_SPLINES: &[KnownSplineEntry] = &[
    KnownSplineEntry {
        track_id: "shuto_revival_project_beta",
        display_name: "Shutoko Revival Project (SRP) - Multi-lane AI traffic (Gunja & compu v2)",
        file_name: "fast_lane.aip",
        url: "https://raw.githubusercontent.com/ArturDworaczek/AC-Server-NoHesi/main/content/tracks/csp/shuto_revival_project_beta/ai/fast_lane.aip",
        size_hint: "5.5 MB",
    },
    KnownSplineEntry {
        track_id: "soyo_daikoku",
        display_name: "Daikoku PA - AI traffic",
        file_name: "fast_lane.ai",
        url: "https://raw.githubusercontent.com/ArturDworaczek/AC-Server-NoHesi/main/content/tracks/csp/soyo_daikoku/ai/fast_lane.ai",
        size_hint: "1.0 MB",
    },
    KnownSplineEntry {
        track_id: "pk_akina",
        display_name: "Mount Akina - AI traffic",
        file_name: "fast_lane.ai",
        url: "https://raw.githubusercontent.com/ArturDworaczek/AC-Server-NoHesi/main/content/tracks/csp/pk_akina/ai/fast_lane.ai",
        size_hint: "4.4 MB",
    },
    KnownSplineEntry {
        track_id: "la_canyons",
        display_name: "LA Canyons - AI traffic",
        file_name: "fast_lane.ai",
        url: "https://raw.githubusercontent.com/ArturDworaczek/AC-Server-NoHesi/main/content/tracks/csp/la_canyons/ai/fast_lane.ai",
        size_hint: "58 MB",
    },
    KnownSplineEntry {
        track_id: "FDR",
        display_name: "FDR Drive NY - AI traffic",
        file_name: "fast_lane.ai",
        url: "https://raw.githubusercontent.com/ArturDworaczek/AC-Server-NoHesi/main/content/tracks/csp/FDR/ai/fast_lane.ai",
        size_hint: "99 MB",
    },
];

pub fn find_known_spline_for_track(track_id: &str) -> Option<&'static KnownSplineEntry> {
    let lower = track_id.trim().to_lowercase();
    KNOWN_ONLINE_SPLINES.iter().find(|e| {
        let eid = e.track_id.to_lowercase();
        lower == eid || (eid.contains("shuto") && lower.contains("shuto"))
    })
}

#[derive(Debug, Clone)]
pub struct DownloadState {
    pub active: bool,
    pub label: String,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub outcome: Option<DownloadOutcome>,
}

impl Default for DownloadState {
    fn default() -> Self {
        Self {
            active: false,
            label: String::new(),
            downloaded_bytes: 0,
            total_bytes: None,
            outcome: None,
        }
    }
}

pub type SharedDownloadState = Arc<Mutex<DownloadState>>;

pub fn new_download_state() -> SharedDownloadState {
    Arc::new(Mutex::new(DownloadState::default()))
}

fn http_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .user_agent("AC-Server-Launcher-Rust/0.4")
        .build()
        .into()
}

fn download_file_with_progress(
    url: &str,
    dest_path: &Path,
    state: &SharedDownloadState,
    label: &str,
) -> Result<(), String> {
    if let Ok(mut s) = state.lock() {
        s.label = label.to_string();
        s.downloaded_bytes = 0;
        s.total_bytes = None;
    }

    let agent = http_agent();
    let response = agent
        .get(url)
        .call()
        .map_err(|e| format!("Download failed for {}: {}", url, e))?;

    let total_bytes = response
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok());

    if let Ok(mut s) = state.lock() {
        s.total_bytes = total_bytes;
    }

    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut out_file = fs::File::create(dest_path)
        .map_err(|e| format!("Failed to create file {}: {}", dest_path.display(), e))?;

    let mut reader = response.into_body().into_reader();
    let mut buf = [0u8; 32 * 1024];
    let mut downloaded = 0u64;

    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("Stream read error: {}", e))?;
        if n == 0 {
            break;
        }
        out_file
            .write_all(&buf[..n])
            .map_err(|e| format!("File write error: {}", e))?;
        downloaded += n as u64;
        if let Ok(mut s) = state.lock() {
            s.downloaded_bytes = downloaded;
        }
    }

    Ok(())
}

/// Automatically fetch latest `AssettoServer` release from GitHub, download `win-x64.zip`, and extract it!
pub fn start_download_assetto_server(target_dir: PathBuf, state: SharedDownloadState) {
    if let Ok(mut s) = state.lock() {
        if s.active {
            return;
        }
        s.active = true;
        s.label = "Checking latest AssettoServer release on GitHub...".to_string();
        s.downloaded_bytes = 0;
        s.total_bytes = None;
        s.outcome = None;
    }

    thread::spawn(move || {
        let result = (|| -> Result<(PathBuf, String), String> {
            let agent = http_agent();
            let api_url = "https://api.github.com/repos/compujuckel/AssettoServer/releases/latest";
            let release: Value = agent
                .get(api_url)
                .header("Accept", "application/vnd.github+json")
                .call()
                .map_err(|e| format!("Failed to connect to GitHub API: {}", e))?
                .into_body()
                .read_json()
                .map_err(|e| format!("Failed to parse GitHub API response: {}", e))?;

            let version = release
                .get("tag_name")
                .and_then(|v| v.as_str())
                .unwrap_or("latest")
                .to_string();

            let assets = release
                .get("assets")
                .and_then(|a| a.as_array())
                .ok_or_else(|| "No downloadable assets found in the AssettoServer release.".to_string())?;

            let mut download_url: Option<String> = None;
            let mut asset_name = String::new();

            for asset in assets {
                let name = asset
                    .get("name")
                    .and_then(|n| n.as_str())
                    .unwrap_or("")
                    .to_lowercase();
                if name.contains("win") && name.ends_with(".zip") {
                    if let Some(u) = asset.get("browser_download_url").and_then(|x| x.as_str()) {
                        download_url = Some(u.to_string());
                        asset_name = name;
                        break;
                    }
                }
            }

            let url = download_url.ok_or_else(|| {
                "Could not find Windows ZIP archive (win-x64.zip) in latest AssettoServer release."
                    .to_string()
            })?;

            let tmp_zip = crate::presets::data_dir()
                .join("downloads")
                .join(&asset_name);

            download_file_with_progress(
                &url,
                &tmp_zip,
                &state,
                &format!("Downloading AssettoServer {} ({})...", version, asset_name),
            )?;

            if let Ok(mut s) = state.lock() {
                s.label = format!("Extracting AssettoServer {} into {}...", version, target_dir.display());
            }

            fs::create_dir_all(&target_dir).map_err(|e| e.to_string())?;
            extract_zip_native(&tmp_zip, &target_dir)?;
            let _ = fs::remove_file(&tmp_zip);

            Ok((target_dir, version))
        })();

        if let Ok(mut s) = state.lock() {
            s.active = false;
            match result {
                Ok((server_dir, version)) => {
                    s.label = format!("Done! AssettoServer {} installed.", version);
                    s.outcome = Some(DownloadOutcome::AssettoServerInstalled { server_dir, version });
                }
                Err(err) => {
                    s.label = "Download error.".to_string();
                    s.outcome = Some(DownloadOutcome::Failed(err));
                }
            }
        }
    });
}

/// Download any mod / traffic spline / car / track archive by direct URL and auto-install it like Content Manager!
pub fn start_download_and_install_url(
    url: String,
    ac_root: PathBuf,
    server_dir: PathBuf,
    active_track_id: String,
    active_track_layout: String,
    state: SharedDownloadState,
) {
    if let Ok(mut s) = state.lock() {
        if s.active {
            return;
        }
        s.active = true;
        s.label = format!("Connecting to {}...", url);
        s.downloaded_bytes = 0;
        s.total_bytes = None;
        s.outcome = None;
    }

    thread::spawn(move || {
        let result = (|| -> Result<InstallReport, String> {
            let trimmed = url.trim();
            if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
                return Err("Enter a valid URL starting with https:// or http://".into());
            }

            // Infer filename from URL path
            let raw_name = trimmed
                .split('?')
                .next()
                .unwrap_or(trimmed)
                .rsplit('/')
                .next()
                .unwrap_or("downloaded_mod.zip");
            let filename = if raw_name.contains('.') && raw_name.len() <= 120 {
                raw_name.to_string()
            } else {
                "downloaded_mod.zip".to_string()
            };

            let tmp_file = crate::presets::data_dir().join("downloads").join(&filename);
            download_file_with_progress(
                trimmed,
                &tmp_file,
                &state,
                &format!("Downloading {}...", filename),
            )?;

            if let Ok(mut s) = state.lock() {
                s.label = format!("Auto-installing {} into Assetto Corsa...", filename);
            }

            let report = install_dropped_path(
                &tmp_file,
                &ac_root,
                &server_dir,
                &active_track_id,
                &active_track_layout,
            )?;
            let _ = fs::remove_file(&tmp_file);
            Ok(report)
        })();

        if let Ok(mut s) = state.lock() {
            s.active = false;
            match result {
                Ok(report) => {
                    s.label = report.summary();
                    s.outcome = Some(DownloadOutcome::ModInstalled(report));
                }
                Err(err) => {
                    s.label = "Mod download error.".to_string();
                    s.outcome = Some(DownloadOutcome::Failed(err));
                }
            }
        }
    });
}

/// Check if .NET 8+ runtime is available on Windows (needed for AssettoServer.exe).
/// Checks the standard filesystem install paths first (<1 ms, zero subprocess spawn),
/// falling back to `dotnet --list-runtimes` only for custom install locations.
pub fn detect_dotnet_version() -> Option<String> {
    let default_dirs = [
        r"C:\Program Files\dotnet\shared\Microsoft.AspNetCore.App",
        r"C:\Program Files (x86)\dotnet\shared\Microsoft.AspNetCore.App",
    ];
    for dir in default_dirs {
        let aspnet_dir = Path::new(dir);
        if let Ok(entries) = fs::read_dir(aspnet_dir) {
            let mut best: Option<String> = None;
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with("8.") {
                    if best.as_deref().map_or(true, |b| name.as_str() > b) {
                        best = Some(name);
                    }
                }
            }
            if let Some(ver) = best {
                return Some(format!("Microsoft.AspNetCore.App {}", ver));
            }
        }
    }

    let mut cmd = Command::new("dotnet");
    cmd.arg("--list-runtimes");
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    if let Ok(output) = cmd.output() {
        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout);
            for line in text.lines() {
                if line.contains("Microsoft.AspNetCore.App 8.") {
                    let parts: Vec<&str> = line.split_whitespace().collect();
                    if parts.len() >= 2 {
                        return Some(format!("{} {}", parts[0], parts[1]));
                    }
                }
            }
        }
    }
    None
}

/// Automatically install Microsoft ASP.NET Core 8.0 Runtime via winget in the background.
pub fn start_install_dotnet8(state: SharedDownloadState) {
    if let Ok(mut s) = state.lock() {
        if s.active {
            return;
        }
        s.active = true;
        s.label = "Downloading and installing .NET 8.0 Runtime (Microsoft)...".to_string();
        s.downloaded_bytes = 0;
        s.total_bytes = None;
        s.outcome = None;
    }

    thread::spawn(move || {
        // Install both base .NET 8 Runtime (host) and ASP.NET Core 8 Runtime required by AssettoServer
        let packages = [
            "Microsoft.DotNet.Runtime.8",
            "Microsoft.DotNet.AspNetCore.8",
        ];
        let mut last_err: Option<String> = None;

        for pkg in packages {
            if let Ok(mut s) = state.lock() {
                s.label = format!("Installing {} (Microsoft)...", pkg);
            }
            let mut cmd = Command::new("winget");
            cmd.args([
                "install",
                "--id",
                pkg,
                "--exact",
                "--accept-package-agreements",
                "--accept-source-agreements",
                "--silent",
            ]);
            #[cfg(windows)]
            cmd.creation_flags(CREATE_NO_WINDOW);

            match cmd.status() {
                Ok(status) if status.success() => {}
                Ok(status) => {
                    last_err = Some(format!("winget ({}) exited with code {}", pkg, status));
                }
                Err(e) => {
                    last_err = Some(format!("Failed to launch winget: {}", e));
                    break;
                }
            }
        }

        let res = match detect_dotnet_version() {
            Some(ver) => Ok(ver),
            None => match last_err {
                Some(e) => Err(e),
                None => Ok("Microsoft.AspNetCore.App 8.0".to_string()),
            },
        };

        if let Ok(mut s) = state.lock() {
            s.active = false;
            match res {
                Ok(ver) => {
                    s.label = format!("Done! Installed {}.", ver);
                    s.outcome = Some(DownloadOutcome::DotnetInstalled(ver));
                }
                Err(err) => {
                    s.label = ".NET 8.0 installation failed.".to_string();
                    s.outcome = Some(DownloadOutcome::Failed(err));
                }
            }
        }
    });
}

/// Download a verified online AI traffic spline (`fast_lane.aip` / `fast_lane.ai`) for a known track
/// (e.g. Shutoko Revival Project, Daikoku, Akina, LA Canyons, FDR) and install into both AC and server!
pub fn start_download_known_spline(
    entry: &'static KnownSplineEntry,
    target_track_id: String,
    ac_root: PathBuf,
    server_dir: PathBuf,
    state: SharedDownloadState,
) {
    if let Ok(mut s) = state.lock() {
        if s.active {
            return;
        }
        s.active = true;
        s.label = format!("Downloading {} ({})...", entry.display_name, entry.size_hint);
        s.downloaded_bytes = 0;
        s.total_bytes = None;
        s.outcome = None;
    }

    thread::spawn(move || {
        let track_folder = if target_track_id.trim().is_empty() {
            entry.track_id.to_string()
        } else {
            target_track_id.trim().to_string()
        };

        let result = (|| -> Result<(String, String), String> {
            let tmp = crate::presets::data_dir()
                .join("downloads")
                .join(format!("{}_{}", track_folder, entry.file_name));

            download_file_with_progress(
                entry.url,
                &tmp,
                &state,
                &format!("Downloading AI traffic spline for {} ({})...", track_folder, entry.size_hint),
            )?;

            // Install into AC track folder (so scanner sees it permanently!)
            if ac_root.is_dir() {
                let ac_ai_dir = ac_root
                    .join("content")
                    .join("tracks")
                    .join(&track_folder)
                    .join("ai");
                fs::create_dir_all(&ac_ai_dir).map_err(|e| e.to_string())?;
                fs::copy(&tmp, ac_ai_dir.join(entry.file_name)).map_err(|e| e.to_string())?;
            }

            // Install into server track folder as well!
            let srv_ai_dir = server_dir
                .join("content")
                .join("tracks")
                .join(&track_folder)
                .join("ai");
            fs::create_dir_all(&srv_ai_dir).map_err(|e| e.to_string())?;
            fs::copy(&tmp, srv_ai_dir.join(entry.file_name)).map_err(|e| e.to_string())?;

            let _ = fs::remove_file(&tmp);
            Ok((track_folder, entry.file_name.to_string()))
        })();

        if let Ok(mut s) = state.lock() {
            s.active = false;
            match result {
                Ok((track_id, file_name)) => {
                    s.label = format!("Done! AI traffic {} installed for '{}'.", file_name, track_id);
                    s.outcome = Some(DownloadOutcome::TrafficSplineInstalled { track_id, file_name });
                }
                Err(err) => {
                    s.label = "AI traffic download failed.".to_string();
                    s.outcome = Some(DownloadOutcome::Failed(err));
                }
            }
        }
    });
}

/// Fast synchronous auto-fetch for lightweight known AI splines (< 10 MB, e.g. Shutoko 5.5 MB, Daikoku 1 MB)
/// right when starting the server if the user forgot to download the spline first!
pub fn try_auto_fetch_known_spline_sync(
    track_id: &str,
    ac_root: &Path,
    server_dir: &Path,
) -> Option<Result<String, String>> {
    let entry = find_known_spline_for_track(track_id)?;
    // Only auto-fetch fast (<10 MB) splines synchronously on server start; big ones use background button
    if entry.track_id == "la_canyons" || entry.track_id == "FDR" {
        return None;
    }

    let res = (|| -> Result<String, String> {
        let agent = http_agent();
        let resp = agent
            .get(entry.url)
            .call()
            .map_err(|e| format!("Failed to auto-download traffic spline {}: {}", entry.file_name, e))?;

        let tmp = crate::presets::data_dir()
            .join("downloads")
            .join(format!("auto_{}_{}", track_id, entry.file_name));
        if let Some(p) = tmp.parent() {
            fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        let mut out = fs::File::create(&tmp).map_err(|e| e.to_string())?;
        let mut reader = resp.into_body().into_reader();
        std::io::copy(&mut reader, &mut out).map_err(|e| e.to_string())?;
        drop(out);

        if ac_root.is_dir() {
            let ac_ai = ac_root.join("content").join("tracks").join(track_id).join("ai");
            fs::create_dir_all(&ac_ai).map_err(|e| e.to_string())?;
            fs::copy(&tmp, ac_ai.join(entry.file_name)).map_err(|e| e.to_string())?;
        }
        let srv_ai = server_dir.join("content").join("tracks").join(track_id).join("ai");
        fs::create_dir_all(&srv_ai).map_err(|e| e.to_string())?;
        fs::copy(&tmp, srv_ai.join(entry.file_name)).map_err(|e| e.to_string())?;
        let _ = fs::remove_file(&tmp);

        Ok(format!(
            "Auto-downloaded AI traffic spline {} for '{}' ({}).",
            entry.file_name, track_id, entry.size_hint
        ))
    })();

    Some(res)
}

/// Download & install the official Shutoko Revival Project Car Pack 3.6 (.7z, official CDN) automatically!
pub fn start_download_srp_car_pack(
    ac_root: PathBuf,
    server_dir: PathBuf,
    state: SharedDownloadState,
) {
    start_download_and_install_url(
        SRP_CAR_PACK_URL.to_string(),
        ac_root,
        server_dir,
        SRP_TRACK_ID.to_string(),
        String::new(),
        state,
    );
}
