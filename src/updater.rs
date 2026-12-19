use serde_json::Value;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GITHUB_REPO: &str = "Sviatoslavdde/svhvost-ac-launcher";
pub const RELEASES_PAGE_URL: &str =
    "https://github.com/Sviatoslavdde/svhvost-ac-launcher/releases";
const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/Sviatoslavdde/svhvost-ac-launcher/releases/latest";

#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub version: String,
    pub tag_name: String,
    pub html_url: String,
    pub notes_summary: String,
    pub exe_download_url: Option<String>,
    pub exe_size_bytes: Option<u64>,
    pub setup_download_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdatePhase {
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    ReadyToRestart,
    Offline,
    Error(String),
}

#[derive(Debug, Clone)]
pub struct UpdateState {
    pub phase: UpdatePhase,
    pub latest: Option<ReleaseInfo>,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub status_text: String,
    pub manual_check: bool,
    pub notified_available: bool,
    pub pending_toast: Option<(String, bool)>,
}

impl Default for UpdateState {
    fn default() -> Self {
        Self {
            phase: UpdatePhase::Idle,
            latest: None,
            downloaded_bytes: 0,
            total_bytes: None,
            status_text: format!("v{} installed", CURRENT_VERSION),
            manual_check: false,
            notified_available: false,
            pending_toast: None,
        }
    }
}

pub type SharedUpdateState = Arc<Mutex<UpdateState>>;

pub fn new_update_state() -> SharedUpdateState {
    Arc::new(Mutex::new(UpdateState::default()))
}

/// Remove leftover `.exe.old` / `.update.exe` artifacts created by an in-place update.
/// Returns `true` if a previous update just finished (so the UI can show a confirmation toast).
pub fn cleanup_old_update_artifacts() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Some(dir) = exe.parent() else {
        return false;
    };
    let file_name = exe
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "ac-server-launcher.exe".to_string());

    let old_exe = dir.join(format!("{}.old", file_name));
    let staged_exe = dir.join(format!("{}.update", file_name));

    let updated = old_exe.exists();
    if updated {
        let _ = fs::remove_file(&old_exe);
    }
    if staged_exe.exists() {
        let _ = fs::remove_file(&staged_exe);
    }
    updated
}

pub fn parse_semver(raw: &str) -> Option<(u32, u32, u32)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed
        .split(['-', '+'])
        .next()
        .unwrap_or(trimmed)
        .trim();
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    match (parse_semver(current), parse_semver(candidate)) {
        (Some(cur), Some(cand)) => cand > cur,
        _ => false,
    }
}

fn parse_release_json(v: &Value) -> Result<ReleaseInfo, String> {
    let tag_name = v
        .get("tag_name")
        .and_then(|x| x.as_str())
        .ok_or_else(|| "GitHub response missing tag_name.".to_string())?
        .to_string();
    let version = tag_name.trim_start_matches(['v', 'V']).to_string();
    let html_url = v
        .get("html_url")
        .and_then(|x| x.as_str())
        .unwrap_or(RELEASES_PAGE_URL)
        .to_string();
    let notes_summary = v
        .get("body")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(3)
        .collect::<Vec<_>>()
        .join(" ");

    let mut exe_download_url = None;
    let mut exe_size_bytes = None;
    let mut setup_download_url = None;

    if let Some(assets) = v.get("assets").and_then(|x| x.as_array()) {
        for asset in assets {
            let name = asset
                .get("name")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_lowercase();
            let url = asset
                .get("browser_download_url")
                .and_then(|x| x.as_str())
                .map(str::to_string);
            let size = asset.get("size").and_then(|x| x.as_u64());

            if name == "ac-server-launcher.exe" {
                exe_download_url = url;
                exe_size_bytes = size;
            } else if name == "ac-server-launcher-setup.exe" {
                setup_download_url = url;
            }
        }
    }

    Ok(ReleaseInfo {
        version,
        tag_name,
        html_url,
        notes_summary,
        exe_download_url,
        exe_size_bytes,
        setup_download_url,
    })
}

fn github_agent(timeout_secs: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .user_agent(format!(
            "AC-Server-Launcher/{} ({})",
            CURRENT_VERSION, GITHUB_REPO
        ))
        .timeout_global(Some(Duration::from_secs(timeout_secs)))
        .build()
        .into()
}

/// Non-blocking check against GitHub Releases API (`releases/latest`).
pub fn check_for_updates_async(
    state: SharedUpdateState,
    ctx: eframe::egui::Context,
    manual: bool,
) {
    {
        let Ok(mut s) = state.lock() else {
            return;
        };
        if matches!(s.phase, UpdatePhase::Checking | UpdatePhase::Downloading) {
            return;
        }
        s.phase = UpdatePhase::Checking;
        s.manual_check = manual;
        s.status_text = "Checking GitHub for updates...".to_string();
    }

    thread::spawn(move || {
        let result = (|| -> Result<ReleaseInfo, String> {
            let agent = github_agent(6);
            let resp = agent
                .get(LATEST_RELEASE_API)
                .header("Accept", "application/vnd.github+json")
                .call()
                .map_err(|e| format!("Could not reach GitHub: {}", e))?;
            let body = resp
                .into_body()
                .read_to_string()
                .map_err(|e| format!("Failed to read GitHub response: {}", e))?;
            let json: Value = serde_json::from_str(&body)
                .map_err(|e| format!("Invalid GitHub JSON: {}", e))?;
            parse_release_json(&json)
        })();

        if let Ok(mut s) = state.lock() {
            match result {
                Ok(info) => {
                    if is_newer_version(CURRENT_VERSION, &info.version) {
                        s.status_text = format!("Update available: v{}", info.version);
                        if !s.notified_available || manual {
                            s.pending_toast = Some((
                                format!(
                                    "New version v{} is available on GitHub (current: v{}).",
                                    info.version, CURRENT_VERSION
                                ),
                                false,
                            ));
                            s.notified_available = true;
                        }
                        s.latest = Some(info);
                        s.phase = UpdatePhase::Available;
                    } else {
                        s.status_text = format!("Up to date (v{})", CURRENT_VERSION);
                        if manual {
                            s.pending_toast = Some((
                                format!("You already have the latest version (v{}).", CURRENT_VERSION),
                                false,
                            ));
                        }
                        s.latest = Some(info);
                        s.phase = UpdatePhase::UpToDate;
                    }
                }
                Err(err) => {
                    if manual {
                        s.status_text = "Update check failed".to_string();
                        s.phase = UpdatePhase::Error(err.clone());
                        s.pending_toast = Some((err, true));
                    } else {
                        // Stay quiet when offline during background startup check
                        s.status_text = format!("v{} (offline)", CURRENT_VERSION);
                        s.phase = UpdatePhase::Offline;
                    }
                }
            }
        }
        ctx.request_repaint();
    });
}

fn validate_pe_exe(path: &Path) -> Result<(), String> {
    let meta = fs::metadata(path).map_err(|e| format!("Failed to inspect update file: {}", e))?;
    if meta.len() < 1_000_000 {
        return Err(format!(
            "Downloaded update is too small ({} bytes). Aborting replacement.",
            meta.len()
        ));
    }
    let mut f = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut header = [0u8; 2];
    f.read_exact(&mut header).map_err(|e| e.to_string())?;
    if &header != b"MZ" {
        return Err("Downloaded update is not a valid Windows executable (missing MZ header).".to_string());
    }
    Ok(())
}

/// Download the latest release binary from GitHub, validate it, atomically replace the running exe,
/// launch the new executable, and signal the UI to close cleanly.
pub fn start_download_and_apply_update(
    info: ReleaseInfo,
    state: SharedUpdateState,
    ctx: eframe::egui::Context,
) {
    let Some(exe_url) = info.exe_download_url.clone() else {
        if let Ok(mut s) = state.lock() {
            let msg = "Latest GitHub release does not contain ac-server-launcher.exe.".to_string();
            s.phase = UpdatePhase::Error(msg.clone());
            s.pending_toast = Some((msg, true));
        }
        ctx.request_repaint();
        return;
    };

    {
        let Ok(mut s) = state.lock() else {
            return;
        };
        if matches!(s.phase, UpdatePhase::Downloading) {
            return;
        }
        s.phase = UpdatePhase::Downloading;
        s.downloaded_bytes = 0;
        s.total_bytes = info.exe_size_bytes;
        s.status_text = format!("Downloading v{} from GitHub...", info.version);
    }

    thread::spawn(move || {
        let result = download_and_swap_exe(
            &exe_url,
            info.setup_download_url.as_deref(),
            &info.version,
            &state,
            &ctx,
        );

        if let Ok(mut s) = state.lock() {
            match result {
                Ok(launched_setup) => {
                    if launched_setup {
                        s.status_text = format!("Launched v{} installer. Closing...", info.version);
                        s.pending_toast = Some((
                            format!("Started v{} Setup Wizard to complete the update.", info.version),
                            false,
                        ));
                    } else {
                        s.status_text = format!("Restarting into v{}...", info.version);
                    }
                    s.phase = UpdatePhase::ReadyToRestart;
                }
                Err(err) => {
                    s.status_text = "Update failed".to_string();
                    s.phase = UpdatePhase::Error(err.clone());
                    s.pending_toast = Some((err, true));
                }
            }
        }
        ctx.request_repaint();
    });
}

fn download_stream_to_file(
    url: &str,
    dest: &Path,
    state: &SharedUpdateState,
    ctx: &eframe::egui::Context,
) -> Result<(), String> {
    let agent = github_agent(120);
    let resp = agent
        .get(url)
        .call()
        .map_err(|e| format!("Failed to download update: {}", e))?;

    let content_len = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok());

    if let Some(total) = content_len {
        if let Ok(mut s) = state.lock() {
            s.total_bytes = Some(total);
        }
    }

    let mut file = fs::File::create(dest)
        .map_err(|e| format!("Cannot write update file {}: {}", dest.display(), e))?;
    let mut reader = resp.into_body().into_reader();
    let mut buf = [0u8; 64 * 1024];
    let mut downloaded = 0u64;
    let mut last_report = 0u64;

    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("Download interrupted: {}", e))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| format!("Disk write error: {}", e))?;
        downloaded += n as u64;
        if downloaded.saturating_sub(last_report) >= 128 * 1024 {
            last_report = downloaded;
            if let Ok(mut s) = state.lock() {
                s.downloaded_bytes = downloaded;
            }
            ctx.request_repaint();
        }
    }
    file.flush().map_err(|e| e.to_string())?;
    if let Ok(mut s) = state.lock() {
        s.downloaded_bytes = downloaded;
    }
    ctx.request_repaint();
    Ok(())
}

/// Returns `Ok(false)` when exe was replaced in-place, or `Ok(true)` if read-only dir fell back to Setup.exe.
fn download_and_swap_exe(
    exe_url: &str,
    setup_url: Option<&str>,
    version: &str,
    state: &SharedUpdateState,
    ctx: &eframe::egui::Context,
) -> Result<bool, String> {
    let current_exe: PathBuf =
        std::env::current_exe().map_err(|e| format!("Cannot locate running executable: {}", e))?;
    let parent_dir = current_exe
        .parent()
        .ok_or_else(|| "Cannot determine launcher directory.".to_string())?;
    let file_name = current_exe
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "ac-server-launcher.exe".to_string());

    let staged_exe = parent_dir.join(format!("{}.update", file_name));
    let old_exe = parent_dir.join(format!("{}.old", file_name));

    // Check directory write access before downloading; fall back to Setup.exe in %TEMP% if read-only.
    let dir_writable = fs::File::create(&staged_exe).is_ok();
    if !dir_writable {
        let _ = fs::remove_file(&staged_exe);
        if let Some(setup) = setup_url {
            let tmp_setup =
                std::env::temp_dir().join(format!("AC-Server-Launcher-Setup-{}.exe", version));
            if let Ok(mut s) = state.lock() {
                s.status_text = format!("Downloading v{} installer...", version);
                s.downloaded_bytes = 0;
                s.total_bytes = None;
            }
            download_stream_to_file(setup, &tmp_setup, state, ctx)?;
            validate_pe_exe(&tmp_setup)?;
            Command::new(&tmp_setup)
                .spawn()
                .map_err(|e| format!("Failed to launch installer: {}", e))?;
            return Ok(true);
        }
        return Err(format!(
            "Directory '{}' is read-only. Please download the latest installer from GitHub.",
            parent_dir.display()
        ));
    }

    if let Err(err) = download_stream_to_file(exe_url, &staged_exe, state, ctx) {
        let _ = fs::remove_file(&staged_exe);
        return Err(err);
    }

    if let Err(err) = validate_pe_exe(&staged_exe) {
        let _ = fs::remove_file(&staged_exe);
        return Err(err);
    }

    // Windows NTFS allows renaming a running executable within the same directory.
    let _ = fs::remove_file(&old_exe);
    if let Err(e) = fs::rename(&current_exe, &old_exe) {
        let _ = fs::remove_file(&staged_exe);
        return Err(format!("Could not swap executable ({}).", e));
    }

    if let Err(e) = fs::rename(&staged_exe, &current_exe) {
        // Attempt rollback so the user is never left without a launcher binary.
        let _ = fs::rename(&old_exe, &current_exe);
        let _ = fs::remove_file(&staged_exe);
        return Err(format!("Could not install updated executable ({}).", e));
    }

    if let Err(e) = Command::new(&current_exe).spawn() {
        return Err(format!(
            "Update installed to {}, please reopen manually ({}).",
            current_exe.display(),
            e
        ));
    }

    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_versions_accurately() {
        assert!(is_newer_version("0.3.0", "v0.4.0"));
        assert!(is_newer_version("0.3.0", "0.3.1"));
        assert!(is_newer_version("0.9.9", "v0.10.0"));
        assert!(is_newer_version("0.3.0", "1.0.0"));
        assert!(!is_newer_version("0.4.0", "v0.4.0"));
        assert!(!is_newer_version("0.4.0", "v0.3.9"));
        assert!(!is_newer_version("0.4.0", "invalid"));
    }

    #[test]
    fn parses_github_release_assets() {
        let sample = serde_json::json!({
            "tag_name": "v0.4.0",
            "html_url": "https://github.com/Sviatoslavdde/svhvost-ac-launcher/releases/tag/v0.4.0",
            "body": "Line one\n\nLine two\nLine three\nLine four",
            "assets": [
                {
                    "name": "AC-Server-Launcher-Setup.exe",
                    "browser_download_url": "https://example.com/setup.exe",
                    "size": 4500000
                },
                {
                    "name": "ac-server-launcher.exe",
                    "browser_download_url": "https://example.com/launcher.exe",
                    "size": 9000000
                }
            ]
        });
        let info = parse_release_json(&sample).expect("release json should parse");
        assert_eq!(info.version, "0.4.0");
        assert_eq!(info.exe_download_url.as_deref(), Some("https://example.com/launcher.exe"));
        assert_eq!(info.setup_download_url.as_deref(), Some("https://example.com/setup.exe"));
        assert_eq!(info.exe_size_bytes, Some(9_000_000));
        assert_eq!(info.notes_summary, "Line one Line two Line three");
    }
}
