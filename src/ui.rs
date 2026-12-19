use crate::downloader::{
    detect_dotnet_version, find_known_spline_for_track, new_download_state,
    start_download_and_install_url, start_download_assetto_server, start_download_known_spline,
    start_download_srp_car_pack, start_install_dotnet8, DownloadOutcome, SharedDownloadState,
    KNOWN_ONLINE_SPLINES, SRP_OFFICIAL_WEBSITE_URL, SRP_TRACK_ID,
};
use crate::generator::{
    apply_ruleset_to_profile, build_cm_join_link, build_cm_join_link_for_ip, estimate_load,
    export_friend_pack, generate_all_configs_with_cars, script_server_port,
    write_configs_to_server_dir_with_cars,
};
use crate::hardware::{detect_hardware, HardwareSpec};
use crate::mod_installer::{
    install_dropped_path, sync_server_content_for_traffic, InstallReport,
};
use crate::models::{
    CarInfo, CarSlot, ServerEngine, ServerProfile, ServerRuleset, TrackInfo, TrafficRole,
};
use crate::network::{detect_network_async, refresh_all_network, SharedNetworkInfo};
use crate::nohesi_script::ScriptHttpServer;
use crate::presets::{
    builtin_traffic_presets, builtin_weather_presets, delete_profile, list_saved_profiles,
    load_last_profile, load_profile_from_path, save_last_profile, save_named_profile,
    TrafficPreset,
};
use crate::runner::{LogLevel, ServerRunner};
use crate::scanner::{detect_ac_directory, detect_server_directory, scan_cars, scan_tracks};
use crate::traffic_packs::{
    apply_shutoko_exclusive_preset, apply_traffic_pack_to_profile, check_shutoko_traffic_installed,
    summarize_traffic_roles, ShutokoInstallStatus, TrafficPackKind,
};
use crate::updater::{
    check_for_updates_async, cleanup_old_update_artifacts, new_update_state,
    start_download_and_apply_update, SharedUpdateState, UpdatePhase, CURRENT_VERSION,
    RELEASES_PAGE_URL,
};
use eframe::egui;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

// ---------------------------------------------------------------------------
// Google Antigravity Dark Theme Palette (matches reference screenshot)
// ---------------------------------------------------------------------------
const BG_CANVAS: egui::Color32 = egui::Color32::from_rgb(7, 7, 8);       // #070708
const BG_SIDEBAR: egui::Color32 = egui::Color32::from_rgb(10, 10, 12);   // #0A0A0C
const BG_CARD: egui::Color32 = egui::Color32::from_rgb(17, 17, 20);      // #111114
const BG_RECESSED: egui::Color32 = egui::Color32::from_rgb(11, 11, 13);  // #0B0B0D
const BG_CONTROL: egui::Color32 = egui::Color32::from_rgb(26, 26, 30);   // #1A1A1E
const BG_CONTROL_HOVER: egui::Color32 = egui::Color32::from_rgb(38, 38, 44);
const BORDER_SUBTLE: egui::Color32 = egui::Color32::from_rgb(35, 35, 40);// #232328
const TEXT_PRIMARY: egui::Color32 = egui::Color32::from_rgb(255, 255, 255); // #FFFFFF
const TEXT_SECONDARY: egui::Color32 = egui::Color32::from_rgb(154, 154, 164);
const TEXT_MUTED: egui::Color32 = egui::Color32::from_rgb(106, 106, 116);

const ACCENT: egui::Color32 = egui::Color32::from_rgb(47, 113, 227);     // #2F71E3
const ACCENT_SOFT: egui::Color32 = egui::Color32::from_rgb(19, 33, 58);
const GREEN: egui::Color32 = egui::Color32::from_rgb(34, 197, 94);
const GREEN_BTN: egui::Color32 = egui::Color32::from_rgb(31, 157, 85);
const GREEN_SOFT: egui::Color32 = egui::Color32::from_rgb(14, 34, 23);
const RED: egui::Color32 = egui::Color32::from_rgb(239, 68, 68);
const RED_BTN: egui::Color32 = egui::Color32::from_rgb(200, 42, 42);
const RED_SOFT: egui::Color32 = egui::Color32::from_rgb(42, 18, 21);
const AMBER: egui::Color32 = egui::Color32::from_rgb(245, 158, 11);
const AMBER_SOFT: egui::Color32 = egui::Color32::from_rgb(38, 28, 14);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Launch,
    CarsAndMods,
    MapsAndTraffic,
    FriendsAndLogs,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConfigPreviewTab {
    ExtraYml,
    ServerCfg,
    EntryList,
    CspExtra,
    RacersJson,
    FriendsReadme,
}

pub struct AcLauncherApp {
    profile: ServerProfile,
    active_tab: ActiveTab,
    preview_tab: ConfigPreviewTab,

    tracks: Vec<TrackInfo>,
    cars: Vec<CarInfo>,
    saved_profiles: Vec<(String, PathBuf)>,

    track_search: String,
    only_ai_tracks: bool,
    car_search: String,
    manual_car_id: String,

    runner: ServerRunner,
    script_server: ScriptHttpServer,
    status_banner: Option<(String, bool)>,
    last_exported_pack: Option<PathBuf>,

    download_state: SharedDownloadState,
    direct_mod_url: String,
    recent_installs: Vec<InstallReport>,
    dotnet_info: Option<String>,
    auto_sync_before_start: bool,
    network_info: SharedNetworkInfo,
    hardware: HardwareSpec,
    logo_texture: Option<egui::TextureHandle>,
    cached_srp_status: ShutokoInstallStatus,
    pending_scan: Arc<Mutex<Option<(Vec<TrackInfo>, Vec<CarInfo>, String)>>>,
    scanning_ac: Arc<AtomicBool>,
    pending_dotnet: Arc<Mutex<Option<Option<String>>>>,
    auto_ip_synced: bool,
    update_state: SharedUpdateState,
    restart_requested: bool,
}

impl AcLauncherApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        configure_fonts_and_style(&cc.egui_ctx);

        let mut profile = load_last_profile().unwrap_or_default();

        if profile.ac_root_dir.trim().is_empty() {
            if let Some(ac) = detect_ac_directory() {
                profile.ac_root_dir = ac.to_string_lossy().to_string();
            }
        }
        if profile.server_dir.trim().is_empty() {
            let ac_path = if profile.ac_root_dir.is_empty() {
                None
            } else {
                Some(PathBuf::from(&profile.ac_root_dir))
            };
            if let Some(srv) = detect_server_directory(ac_path.as_deref()) {
                profile.server_dir = srv.to_string_lossy().to_string();
            }
        }

        let pending_scan = Arc::new(Mutex::new(None));
        let scanning_ac = Arc::new(AtomicBool::new(false));
        let pending_dotnet = Arc::new(Mutex::new(None));

        // Probe .NET 8 runtime on a background thread so Frame 1 never blocks.
        {
            let pd = Arc::clone(&pending_dotnet);
            let ctx = cc.egui_ctx.clone();
            std::thread::spawn(move || {
                let ver = detect_dotnet_version();
                if let Ok(mut g) = pd.lock() {
                    *g = Some(ver);
                }
                ctx.request_repaint();
            });
        }

        let just_updated = cleanup_old_update_artifacts();
        let update_state = new_update_state();
        if profile.auto_check_updates {
            check_for_updates_async(Arc::clone(&update_state), cc.egui_ctx.clone(), false);
        }

        let auto_ip_synced = !profile.photo_friends.public_ip.trim().is_empty()
            && profile.photo_friends.public_ip.trim() != "127.0.0.1";

        let mut app = Self {
            profile,
            active_tab: ActiveTab::Launch,
            preview_tab: ConfigPreviewTab::ExtraYml,
            tracks: Vec::new(),
            cars: Vec::new(),
            saved_profiles: list_saved_profiles(),
            track_search: String::new(),
            only_ai_tracks: false,
            car_search: String::new(),
            manual_car_id: String::new(),
            runner: ServerRunner::new(),
            script_server: ScriptHttpServer::new(),
            status_banner: if just_updated {
                Some((format!("Updated to v{}.", CURRENT_VERSION), false))
            } else {
                None
            },
            last_exported_pack: None,
            download_state: new_download_state(),
            direct_mod_url: String::new(),
            recent_installs: Vec::new(),
            dotnet_info: None,
            auto_sync_before_start: true,
            network_info: detect_network_async(Some(cc.egui_ctx.clone())),
            hardware: detect_hardware(),
            logo_texture: {
                let raw = include_bytes!("../assets/icon_64.rgba");
                let img = egui::ColorImage::from_rgba_unmultiplied([64, 64], raw);
                Some(cc.egui_ctx.load_texture("brand_logo", img, egui::TextureOptions::LINEAR))
            },
            cached_srp_status: ShutokoInstallStatus::default(),
            pending_scan,
            scanning_ac,
            pending_dotnet,
            auto_ip_synced,
            update_state,
            restart_requested: false,
        };

        // Scan AC tracks & cars asynchronously so the window opens immediately.
        app.start_rescan_async(&cc.egui_ctx);
        app
    }

    fn start_rescan_async(&mut self, ctx: &egui::Context) {
        let ac_dir = self.profile.ac_root_dir.trim().to_string();
        if ac_dir.is_empty() {
            self.tracks.clear();
            self.cars.clear();
            self.cached_srp_status = ShutokoInstallStatus::default();
            return;
        }
        let path = PathBuf::from(&ac_dir);
        if !path.is_dir() {
            self.set_status(format!("Assetto Corsa folder not found: {}", ac_dir), true);
            return;
        }
        if self.scanning_ac.swap(true, Ordering::SeqCst) {
            return;
        }
        let ps = Arc::clone(&self.pending_scan);
        let flag = Arc::clone(&self.scanning_ac);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let tracks = scan_tracks(&path);
            let cars = scan_cars(&path);
            if let Ok(mut g) = ps.lock() {
                *g = Some((tracks, cars, ac_dir));
            }
            flag.store(false, Ordering::SeqCst);
            ctx.request_repaint();
        });
    }

    fn apply_scanned_content(&mut self, tracks: Vec<TrackInfo>, cars: Vec<CarInfo>) {
        self.tracks = tracks;
        self.cars = cars;
        self.cached_srp_status = check_shutoko_traffic_installed(&self.cars, &self.tracks);

        if !self.tracks.is_empty() && !self.tracks.iter().any(|t| t.id == self.profile.track_id) {
            let picked = self
                .tracks
                .iter()
                .find(|t| t.has_any_ai_spline())
                .or_else(|| self.tracks.first());
            if let Some(tr) = picked {
                self.profile.track_id = tr.id.clone();
                self.profile.track_layout = tr
                    .layouts
                    .iter()
                    .find(|l| l.has_ai_spline)
                    .or_else(|| tr.layouts.first())
                    .map(|l| l.id.clone())
                    .unwrap_or_default();
            }
        }

        if !self.cars.is_empty() {
            let has_valid_traffic = self
                .profile
                .car_slots
                .iter()
                .filter(|s| s.is_traffic)
                .any(|s| self.cars.iter().any(|c| c.id == s.car_id));
            if !has_valid_traffic {
                let pack = self.profile.traffic.selected_pack;
                let _ = apply_traffic_pack_to_profile(&mut self.profile, pack, &self.cars);
            }
        }

        self.set_status(
            format!(
                "Loaded {} tracks and {} cars.",
                self.tracks.len(),
                self.cars.len()
            ),
            false,
        );
    }

    fn poll_background_startup(&mut self) {
        if let Ok(mut g) = self.pending_dotnet.lock() {
            if let Some(ver) = g.take() {
                self.dotnet_info = ver;
            }
        }
        let scan_done = self.pending_scan.lock().ok().and_then(|mut g| g.take());
        if let Some((tracks, cars, scanned_dir)) = scan_done {
            if scanned_dir == self.profile.ac_root_dir.trim() {
                self.apply_scanned_content(tracks, cars);
            }
        }
        if !self.auto_ip_synced {
            if let Ok(net) = self.network_info.lock() {
                let best = net.best_friend_ip();
                if best != "127.0.0.1" {
                    self.profile.photo_friends.public_ip = best;
                    self.auto_ip_synced = true;
                } else if net.local_ready && !net.fetching_public {
                    self.auto_ip_synced = true;
                }
            }
        }
    }

    fn rescan_ac_content(&mut self) {
        let ac_dir = self.profile.ac_root_dir.trim().to_string();
        if ac_dir.is_empty() {
            self.tracks.clear();
            self.cars.clear();
            self.cached_srp_status = ShutokoInstallStatus::default();
            return;
        }
        let path = Path::new(&ac_dir);
        if path.is_dir() {
            let tracks = scan_tracks(path);
            let cars = scan_cars(path);
            self.apply_scanned_content(tracks, cars);
        } else {
            self.set_status(format!("Assetto Corsa folder not found: {}", ac_dir), true);
        }
    }

    fn set_status(&mut self, msg: impl Into<String>, is_error: bool) {
        self.status_banner = Some((msg.into(), is_error));
    }

    fn current_track_display_name(&self) -> String {
        if let Some(t) = self.tracks.iter().find(|t| t.id == self.profile.track_id) {
            if self.profile.track_layout.is_empty() {
                t.name.clone()
            } else if let Some(l) = t.layouts.iter().find(|l| l.id == self.profile.track_layout) {
                if l.name != t.name {
                    format!("{} - {}", t.name, l.name)
                } else {
                    t.name.clone()
                }
            } else {
                t.name.clone()
            }
        } else if self.profile.track_id.is_empty() {
            "Not selected".to_string()
        } else {
            self.profile.track_id.clone()
        }
    }

    fn current_track_has_ai(&self) -> bool {
        if let Some(t) = self.tracks.iter().find(|t| t.id == self.profile.track_id) {
            if t.has_any_ai_spline() {
                return true;
            }
        }
        let srv_dir = self.effective_server_dir();
        let ai_dir = srv_dir
            .join("content")
            .join("tracks")
            .join(self.profile.track_id.trim())
            .join("ai");
        ai_dir.join("fast_lane.aip").is_file() || ai_dir.join("fast_lane.ai").is_file()
    }

    fn effective_server_dir(&self) -> PathBuf {
        if self.profile.server_dir.trim().is_empty() {
            crate::presets::data_dir().join("AssettoServer")
        } else {
            PathBuf::from(self.profile.server_dir.trim())
        }
    }

    fn generate_configs_now(&mut self) -> Option<PathBuf> {
        let _ = save_last_profile(&self.profile);
        match write_configs_to_server_dir_with_cars(&self.profile, &self.cars) {
            Ok((cfg_dir, generated)) => {
                let racer_info = format!(
                    "racers: {}, police: {}, phantoms: {}",
                    generated.street_racer_session_ids.len(),
                    generated.police_session_ids.len(),
                    generated.phantom_session_ids.len()
                );
                self.runner.push_log(
                    LogLevel::System,
                    format!(
                        "Configs written (players: {}, AI/racer slots: {}, pool: {}, {}).",
                        generated.active_player_slots,
                        generated.active_ai_slots,
                        if self.profile.traffic.enabled {
                            self.profile.traffic.target_traffic_count
                        } else {
                            0
                        },
                        racer_info,
                    ),
                );
                self.set_status("Configs saved.", false);
                Some(cfg_dir)
            }
            Err(err) => {
                self.set_status(err, true);
                None
            }
        }
    }

    fn start_server(&mut self) {
        if self.profile.traffic.enabled
            && (self.profile.traffic.shutoko_only_strict
                || self.profile.traffic.selected_pack == TrafficPackKind::ShutokoTrafficOnly)
        {
            match apply_shutoko_exclusive_preset(&mut self.profile, &self.cars, &self.tracks, true)
            {
                Ok(msg) => self.runner.push_log(LogLevel::System, msg),
                Err(err) => {
                    self.runner.push_log(LogLevel::Error, &err);
                    self.set_status(err, true);
                    return;
                }
            }
        }

        // Warn immediately if any selected player car ships an ACI_ENTITLEMENTS online throttle lock.
        let locked_player_cars: Vec<String> = self
            .profile
            .car_slots
            .iter()
            .filter(|s| !s.is_traffic && s.count > 0)
            .filter(|s| {
                self.cars
                    .iter()
                    .any(|c| c.id == s.car_id && c.online_locked)
            })
            .map(|s| s.car_id.clone())
            .collect();
        if !locked_player_cars.is_empty() {
            self.runner.push_log(
                LogLevel::Warn,
                format!(
                    "Online throttle lock detected (ACI_ENTITLEMENTS / Luraph DRM): {}. These mods drive offline or on official servers only and block throttle on private/Radmin/LAN servers. Pick Kunos or unlocked mod cars instead.",
                    locked_player_cars.join(", ")
                ),
            );
        }

        let mut fallback_no_ai_warning: Option<String> = None;

        if self.auto_sync_before_start
            && self.profile.engine == ServerEngine::AssettoServer
            && !self.profile.ac_root_dir.trim().is_empty()
            && !self.profile.server_dir.trim().is_empty()
        {
            match sync_server_content_for_traffic(&self.profile) {
                Ok(res) => {
                    self.runner.push_log(LogLevel::System, &res.message);
                    if self.profile.traffic.enabled && !res.has_ai_spline {
                        fallback_no_ai_warning = Some(format!(
                            "No AI spline found for '{}' - started without traffic.",
                            self.profile.track_id
                        ));
                    }
                }
                Err(err) => self.runner.push_log(LogLevel::Warn, err),
            }
        }

        if let Some(warn) = &fallback_no_ai_warning {
            let mut safe_profile = self.profile.clone();
            safe_profile.traffic.enabled = false;
            if let Err(err) = write_configs_to_server_dir_with_cars(&safe_profile, &self.cars) {
                self.set_status(err, true);
                return;
            }
            self.runner.push_log(LogLevel::Warn, warn);
        } else if self.generate_configs_now().is_none() {
            return;
        }

        let srv_dir = if self.profile.server_dir.trim().is_empty() {
            crate::presets::data_dir().join("generated_server")
        } else {
            PathBuf::from(self.profile.server_dir.trim())
        };

        let need_script_srv = self.profile.photo_friends.show_overtake_hud
            || (self.profile.traffic.enabled
                && (self.profile.traffic.police_enabled || self.profile.traffic.phantoms_enabled));
        if need_script_srv && self.profile.engine == ServerEngine::AssettoServer {
            let sp = script_server_port(&self.profile);
            match self.script_server.start(sp, srv_dir.clone()) {
                Ok(p) => self.runner.push_log(
                    LogLevel::System,
                    format!("CSP script server active (port {}: HUD / police lightbars).", p),
                ),
                Err(e) => self.runner.push_log(LogLevel::Warn, e),
            }
        } else {
            self.script_server.stop();
        }

        let affinity_mask = if self.profile.pin_to_efficiency_cores {
            Some(self.hardware.target_affinity_mask)
        } else {
            None
        };
        let lower_prio = self.profile.lower_server_priority;

        match self
            .runner
            .start(&srv_dir, self.profile.engine, affinity_mask, lower_prio)
        {
            Ok(()) => {
                if let Some(warn) = fallback_no_ai_warning {
                    self.set_status(warn, true);
                } else {
                    self.set_status("Server is online. Ready to join.", false);
                }
            }
            Err(err) => {
                self.script_server.stop();
                self.runner.push_log(LogLevel::Error, &err);
                self.set_status(err, true);
            }
        }
    }

    fn stop_server(&mut self) {
        self.runner.stop();
        self.script_server.stop();
        self.set_status("Server stopped.", false);
    }

    fn install_paths_like_cm(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let ac_root = PathBuf::from(self.profile.ac_root_dir.trim());
        let srv_dir = self.effective_server_dir();
        let mut last_msg = String::new();
        let mut any_error = false;
        let mut need_rescan = false;

        for path in paths {
            match install_dropped_path(
                &path,
                &ac_root,
                &srv_dir,
                &self.profile.track_id,
                &self.profile.track_layout,
            ) {
                Ok(report) => {
                    if report.installed_server && self.profile.server_dir.trim().is_empty() {
                        self.profile.server_dir = srv_dir.to_string_lossy().to_string();
                    }
                    if !report.installed_cars.is_empty()
                        || !report.installed_tracks.is_empty()
                        || !report.installed_traffic_files.is_empty()
                    {
                        need_rescan = true;
                    }
                    last_msg = report.summary();
                    self.runner.push_log(LogLevel::System, &last_msg);
                    self.recent_installs.insert(0, report);
                    if self.recent_installs.len() > 15 {
                        self.recent_installs.truncate(15);
                    }
                }
                Err(err) => {
                    any_error = true;
                    last_msg = err;
                    self.runner.push_log(LogLevel::Error, &last_msg);
                }
            }
        }

        if need_rescan {
            self.rescan_ac_content();
        }
        if !last_msg.is_empty() {
            self.set_status(last_msg, any_error);
        }
    }

    fn poll_updates(&mut self, ctx: &egui::Context) {
        let (toast, should_restart) = if let Ok(mut u) = self.update_state.lock() {
            (
                u.pending_toast.take(),
                u.phase == UpdatePhase::ReadyToRestart,
            )
        } else {
            (None, false)
        };
        if let Some((msg, is_err)) = toast {
            self.set_status(msg, is_err);
        }
        if should_restart && !self.restart_requested {
            self.restart_requested = true;
            let _ = save_last_profile(&self.profile);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn draw_update_banner(&mut self, ui: &mut egui::Ui) {
        let snap = self.update_state.lock().map(|g| g.clone()).ok();
        let Some(upd) = snap else {
            return;
        };
        match upd.phase {
            UpdatePhase::Available => {
                let Some(info) = upd.latest else {
                    return;
                };
                tinted_banner(ui, ACCENT_SOFT, ACCENT, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        status_pill(ui, &format!("v{}", info.version), TEXT_PRIMARY, ACCENT);
                        ui.label(
                            egui::RichText::new(format!(
                                "Update available on GitHub (installed: v{})",
                                CURRENT_VERSION
                            ))
                            .size(12.5)
                            .strong()
                            .color(TEXT_PRIMARY),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(secondary_button("Release Notes", 26.0)).clicked() {
                                Self::open_uri(&info.html_url);
                            }
                            if ui
                                .add(primary_button(
                                    "Update & Restart",
                                    ACCENT,
                                    egui::vec2(128.0, 26.0),
                                ))
                                .clicked()
                            {
                                let _ = save_last_profile(&self.profile);
                                start_download_and_apply_update(
                                    info.clone(),
                                    Arc::clone(&self.update_state),
                                    ui.ctx().clone(),
                                );
                            }
                        });
                    });
                });
                ui.add_space(10.0);
            }
            UpdatePhase::Downloading => {
                tinted_banner(ui, ACCENT_SOFT, ACCENT, |ui| {
                    let mb_done = upd.downloaded_bytes as f64 / (1024.0 * 1024.0);
                    let label = if let Some(total) = upd.total_bytes {
                        let mb_total = total as f64 / (1024.0 * 1024.0);
                        format!("{}  ({:.1} / {:.1} MB)", upd.status_text, mb_done, mb_total)
                    } else {
                        format!("{}  ({:.1} MB)", upd.status_text, mb_done)
                    };
                    ui.label(egui::RichText::new(label).size(12.5).color(TEXT_PRIMARY));
                    ui.add_space(4.0);
                    if let Some(total) = upd.total_bytes {
                        if total > 0 {
                            let frac = (upd.downloaded_bytes as f32 / total as f32).clamp(0.0, 1.0);
                            ui.add(egui::ProgressBar::new(frac).fill(ACCENT).show_percentage());
                            return;
                        }
                    }
                    ui.add(egui::ProgressBar::new(0.4).fill(ACCENT).animate(true));
                });
                ui.add_space(10.0);
            }
            _ => {}
        }
    }

    fn draw_updates_card(&mut self, ui: &mut egui::Ui) {
        let upd = self
            .update_state
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();

        card_frame(ui, Some("Updates (GitHub)"), |ui| {
            settings_row(ui, "Current Version", |ui| {
                let (pill_text, pill_fg, pill_bg) = match &upd.phase {
                    UpdatePhase::Checking => ("Checking...", ACCENT, ACCENT_SOFT),
                    UpdatePhase::UpToDate => ("Up to date", GREEN, GREEN_SOFT),
                    UpdatePhase::Available => (
                        "Update available",
                        ACCENT,
                        ACCENT_SOFT,
                    ),
                    UpdatePhase::Downloading => ("Downloading...", ACCENT, ACCENT_SOFT),
                    UpdatePhase::ReadyToRestart => ("Restarting...", GREEN, GREEN_SOFT),
                    UpdatePhase::Offline => ("Offline", TEXT_MUTED, BG_CONTROL),
                    UpdatePhase::Error(_) => ("Check failed", RED, RED_SOFT),
                    UpdatePhase::Idle => ("Installed", TEXT_SECONDARY, BG_CONTROL),
                };
                status_pill(ui, pill_text, pill_fg, pill_bg);
                ui.label(
                    egui::RichText::new(format!("v{}  |  {}", CURRENT_VERSION, upd.status_text))
                        .size(12.5)
                        .color(TEXT_PRIMARY),
                );
            });
            row_divider(ui);
            settings_row(ui, "GitHub Releases", |ui| {
                let busy = matches!(upd.phase, UpdatePhase::Checking | UpdatePhase::Downloading);
                if ui
                    .add_enabled(
                        !busy,
                        secondary_button("Check for Updates", 26.0),
                    )
                    .clicked()
                {
                    check_for_updates_async(
                        Arc::clone(&self.update_state),
                        ui.ctx().clone(),
                        true,
                    );
                }
                if upd.phase == UpdatePhase::Available {
                    if let Some(info) = upd.latest.clone() {
                        if ui
                            .add(primary_button(
                                &format!("Update to v{}", info.version),
                                ACCENT,
                                egui::vec2(138.0, 26.0),
                            ))
                            .clicked()
                        {
                            let _ = save_last_profile(&self.profile);
                            start_download_and_apply_update(
                                info,
                                Arc::clone(&self.update_state),
                                ui.ctx().clone(),
                            );
                        }
                    }
                }
                if ui.add(secondary_button("Releases Page", 26.0)).clicked() {
                    let url = upd
                        .latest
                        .as_ref()
                        .map(|i| i.html_url.as_str())
                        .unwrap_or(RELEASES_PAGE_URL);
                    Self::open_uri(url);
                }
            });
            if upd.phase == UpdatePhase::Downloading {
                ui.add_space(6.0);
                if let Some(total) = upd.total_bytes {
                    if total > 0 {
                        let frac = (upd.downloaded_bytes as f32 / total as f32).clamp(0.0, 1.0);
                        ui.add(egui::ProgressBar::new(frac).fill(ACCENT).show_percentage());
                    } else {
                        ui.add(egui::ProgressBar::new(0.4).fill(ACCENT).animate(true));
                    }
                } else {
                    ui.add(egui::ProgressBar::new(0.4).fill(ACCENT).animate(true));
                }
            }
            row_divider(ui);
            settings_row(ui, "Auto-Check", |ui| {
                ui.checkbox(
                    &mut self.profile.auto_check_updates,
                    "Check GitHub for updates on startup",
                );
            });
        });
    }

    fn poll_downloads(&mut self) {
        let outcome = if let Ok(mut guard) = self.download_state.lock() {
            guard.outcome.take()
        } else {
            None
        };

        if let Some(outcome) = outcome {
            match outcome {
                DownloadOutcome::AssettoServerInstalled { server_dir, version } => {
                    self.profile.server_dir = server_dir.to_string_lossy().to_string();
                    self.profile.engine = ServerEngine::AssettoServer;
                    let _ = save_last_profile(&self.profile);
                    let msg = format!("AssettoServer {} installed.", version);
                    self.runner.push_log(LogLevel::System, &msg);
                    self.set_status(msg, false);
                }
                DownloadOutcome::DotnetInstalled(ver) => {
                    self.dotnet_info = Some(ver.clone());
                    let msg = format!("Installed .NET 8 ({}).", ver);
                    self.runner.push_log(LogLevel::System, &msg);
                    self.set_status(msg, false);
                }
                DownloadOutcome::TrafficSplineInstalled {
                    track_id,
                    file_name,
                } => {
                    self.rescan_ac_content();
                    let msg = format!("Traffic spline {} installed for '{}'.", file_name, track_id);
                    self.runner.push_log(LogLevel::System, &msg);
                    self.set_status(msg, false);
                }
                DownloadOutcome::ModInstalled(report) => {
                    let msg = report.summary();
                    self.runner.push_log(LogLevel::System, &msg);
                    self.recent_installs.insert(0, report);
                    self.rescan_ac_content();
                    self.set_status(msg, false);
                }
                DownloadOutcome::Failed(err) => {
                    self.runner.push_log(LogLevel::Error, &err);
                    self.set_status(err, true);
                }
            }
        }
    }

    fn open_in_explorer(path: &Path) {
        #[cfg(windows)]
        {
            let _ = Command::new("explorer").arg(path).spawn();
        }
        #[cfg(not(windows))]
        {
            let _ = Command::new("xdg-open").arg(path).spawn();
        }
    }

    fn open_uri(uri: &str) {
        #[cfg(windows)]
        {
            let escaped = uri.replace('\'', "''");
            let mut cmd = Command::new("powershell");
            cmd.args([
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                &format!("Start-Process '{}'", escaped),
            ]);
            cmd.creation_flags(CREATE_NO_WINDOW);
            let _ = cmd.spawn();
        }
        #[cfg(not(windows))]
        {
            let _ = Command::new("xdg-open").arg(uri).spawn();
        }
    }

    fn find_content_manager_exe(&self) -> Option<PathBuf> {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Ok(profile_dir) = std::env::var("USERPROFILE") {
            let p = PathBuf::from(&profile_dir);
            candidates.push(p.join("Desktop").join("Content Manager.exe"));
            candidates.push(p.join("Downloads").join("Content Manager.exe"));
            candidates.push(p.join("Documents").join("Content Manager.exe"));
            candidates.push(p.join("Desktop").join("ContentManager.exe"));
        }
        if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
            candidates.push(
                PathBuf::from(local_app)
                    .join("AcTools Content Manager")
                    .join("Content Manager.exe"),
            );
        }
        if !self.profile.ac_root_dir.trim().is_empty() {
            let ac = PathBuf::from(self.profile.ac_root_dir.trim());
            candidates.push(ac.join("Content Manager.exe"));
            candidates.push(ac.join("ContentManager.exe"));
        }
        candidates.into_iter().find(|c| c.is_file())
    }

    fn launch_content_manager_join(&mut self, ip: &str) {
        let acm_uri = build_cm_join_link_for_ip(&self.profile, ip);
        if let Some(cm_exe) = self.find_content_manager_exe() {
            let _ = Command::new(&cm_exe).arg(&acm_uri).spawn();
            self.set_status(
                format!("Opening Content Manager ({}:{}).", ip, self.profile.http_port),
                false,
            );
        } else {
            let web_link = self.build_web_join_link(ip);
            Self::open_uri(&web_link);
            self.set_status(
                format!("Opening join link ({}:{}).", ip, self.profile.http_port),
                false,
            );
        }
    }

    fn build_web_join_link(&self, ip: &str) -> String {
        if self.profile.password.trim().is_empty() {
            format!(
                "https://acstuff.ru/s/q:race/online/join?ip={}&httpPort={}",
                ip, self.profile.http_port
            )
        } else {
            format!(
                "https://acstuff.ru/s/q:race/online/join?ip={}&httpPort={}&password={}",
                ip,
                self.profile.http_port,
                self.profile.password.trim()
            )
        }
    }

    fn resolved_friend_ip(&mut self) -> (String, crate::network::NetworkInfo) {
        let net = self
            .network_info
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();

        if (self.profile.photo_friends.public_ip.trim().is_empty()
            || self.profile.photo_friends.public_ip.trim() == "127.0.0.1")
            && net.best_friend_ip() != "127.0.0.1"
        {
            self.profile.photo_friends.public_ip = net.best_friend_ip();
        }

        let ip = if self.profile.photo_friends.public_ip.trim().is_empty() {
            net.best_friend_ip()
        } else {
            self.profile.photo_friends.public_ip.trim().to_string()
        };
        (ip, net)
    }

    fn add_or_increment_car(&mut self, car_id: &str, name: &str, skin: &str, is_traffic: bool) {
        if let Some(existing) = self
            .profile
            .car_slots
            .iter_mut()
            .find(|s| s.car_id == car_id && s.is_traffic == is_traffic)
        {
            existing.count = (existing.count + 1).min(100);
        } else {
            self.profile.car_slots.push(CarSlot {
                car_id: car_id.to_string(),
                display_name: name.to_string(),
                skin: skin.to_string(),
                count: if is_traffic { 15 } else { 2 },
                is_traffic,
                ballast_kg: 0,
                restrictor_pct: 0,
                role: TrafficRole::Passenger,
            });
        }
    }

    fn try_apply_traffic_pack(&mut self, pk: TrafficPackKind) {
        if pk == TrafficPackKind::ShutokoTrafficOnly {
            match apply_shutoko_exclusive_preset(&mut self.profile, &self.cars, &self.tracks, true)
            {
                Ok(note) => self.set_status(note, false),
                Err(err) => self.set_status(err, true),
            }
            return;
        }
        self.profile.traffic.selected_pack = pk;
        let note = apply_traffic_pack_to_profile(&mut self.profile, pk, &self.cars);
        self.set_status(note, false);
    }

    fn try_apply_traffic_preset(&mut self, preset: &TrafficPreset) {
        if preset.id == "shutoko_exclusive" || preset.config.shutoko_only_strict {
            if !self.cached_srp_status.is_traffic_ready() {
                self.set_status(self.cached_srp_status.missing_reason(), true);
                return;
            }
            let keep_multi = self.profile.traffic.auto_multilane_shashki;
            let keep_seed = self.profile.traffic.variation_seed;
            let keep_racers = self.profile.traffic.street_racers_enabled;
            let keep_police = self.profile.traffic.police_enabled;
            let keep_police_cnt = self.profile.traffic.police_count;
            let keep_police_cars = self.profile.traffic.police_car_ids.clone();
            let keep_phantoms = self.profile.traffic.phantoms_enabled;
            let keep_phantom_cnt = self.profile.traffic.phantom_count;
            let keep_phantom_cars = self.profile.traffic.phantom_car_ids.clone();
            self.profile.traffic = preset.config.clone();
            self.profile.traffic.auto_multilane_shashki = keep_multi;
            self.profile.traffic.variation_seed = keep_seed;
            self.profile.traffic.street_racers_enabled = keep_racers;
            self.profile.traffic.police_enabled = keep_police;
            self.profile.traffic.police_count = keep_police_cnt;
            self.profile.traffic.police_car_ids = keep_police_cars;
            self.profile.traffic.phantoms_enabled = keep_phantoms;
            self.profile.traffic.phantom_count = keep_phantom_cnt;
            self.profile.traffic.phantom_car_ids = keep_phantom_cars;
            self.profile.client_send_interval_hz = preset.recommended_send_hz;
            self.profile.engine = ServerEngine::AssettoServer;
            match apply_shutoko_exclusive_preset(&mut self.profile, &self.cars, &self.tracks, true)
            {
                Ok(note) => self.set_status(note, false),
                Err(err) => self.set_status(err, true),
            }
            return;
        }

        let keep_pack = if self.profile.traffic.selected_pack == TrafficPackKind::ShutokoTrafficOnly
        {
            TrafficPackKind::AutoForMap
        } else {
            self.profile.traffic.selected_pack
        };
        let keep_multi = self.profile.traffic.auto_multilane_shashki;
        let keep_colors = self.profile.traffic.randomize_ai_colors;
        let keep_police = self.profile.traffic.police_enabled;
        let keep_police_cnt = self.profile.traffic.police_count;
        let keep_police_cars = self.profile.traffic.police_car_ids.clone();
        let keep_phantoms = self.profile.traffic.phantoms_enabled;
        let keep_phantom_cnt = self.profile.traffic.phantom_count;
        let keep_phantom_cars = self.profile.traffic.phantom_car_ids.clone();
        self.profile.traffic = preset.config.clone();
        self.profile.traffic.selected_pack = keep_pack;
        self.profile.traffic.auto_multilane_shashki = keep_multi;
        self.profile.traffic.randomize_ai_colors = keep_colors;
        self.profile.traffic.police_enabled = keep_police;
        self.profile.traffic.police_count = keep_police_cnt;
        self.profile.traffic.police_car_ids = keep_police_cars;
        self.profile.traffic.phantoms_enabled = keep_phantoms;
        self.profile.traffic.phantom_count = keep_phantom_cnt;
        self.profile.traffic.phantom_car_ids = keep_phantom_cars;
        self.profile.client_send_interval_hz = preset.recommended_send_hz;
        self.profile.engine = ServerEngine::AssettoServer;
        self.set_status(format!("Preset: {}", preset.title), false);
    }

    fn reroll_shutoko_mix(&mut self) {
        match apply_shutoko_exclusive_preset(&mut self.profile, &self.cars, &self.tracks, true) {
            Ok(note) => self.set_status(format!("Shuffled! {}", note), false),
            Err(err) => self.set_status(err, true),
        }
    }

    fn select_shutoko_one_click(&mut self) {
        let srp_track = self
            .tracks
            .iter()
            .find(|t| t.id.to_lowercase().contains("shuto"))
            .cloned();
        let srp_track_id = srp_track
            .as_ref()
            .map(|t| t.id.clone())
            .unwrap_or_else(|| SRP_TRACK_ID.to_string());

        self.profile.track_id = srp_track_id.clone();
        if let Some(tr) = &srp_track {
            let best_lay = tr
                .layouts
                .iter()
                .find(|l| {
                    let id = l.id.to_lowercase();
                    id.contains("tatsumi")
                        || id.contains("shibaura")
                        || id.contains("main")
                        || id.contains("c1")
                })
                .or_else(|| tr.layouts.first());
            self.profile.track_layout = best_lay.map(|l| l.id.clone()).unwrap_or_default();
        }
        apply_ruleset_to_profile(&mut self.profile, ServerRuleset::NoHesiFull);
        let note = if let Some(srp_preset) = builtin_traffic_presets()
            .into_iter()
            .find(|p| p.id == "shutoko_exclusive")
        {
            if self.cached_srp_status.is_traffic_ready() {
                self.profile.traffic = srp_preset.config;
                self.profile.client_send_interval_hz = srp_preset.recommended_send_hz;
                apply_shutoko_exclusive_preset(&mut self.profile, &self.cars, &self.tracks, true)
                    .unwrap_or_else(|e| e)
            } else {
                self.profile.traffic.selected_pack = TrafficPackKind::JapaneseShutoko;
                format!(
                    "{} (Drop SRP Traffic Pack to unlock SRP Mix + weaving street racers.)",
                    apply_traffic_pack_to_profile(
                        &mut self.profile,
                        TrafficPackKind::JapaneseShutoko,
                        &self.cars,
                    )
                )
            }
        } else {
            String::new()
        };

        let srv_dir = self.effective_server_dir();
        let ac_root = PathBuf::from(self.profile.ac_root_dir.trim());
        let has_ai = srp_track
            .as_ref()
            .map(|t| t.has_any_ai_spline())
            .unwrap_or(false)
            || srv_dir
                .join("content")
                .join("tracks")
                .join(&srp_track_id)
                .join("ai")
                .join("fast_lane.aip")
                .is_file();

        if !has_ai {
            if let Some(entry) = find_known_spline_for_track(&srp_track_id) {
                start_download_known_spline(
                    entry,
                    srp_track_id,
                    ac_root,
                    srv_dir,
                    self.download_state.clone(),
                );
            }
        }
        self.set_status(format!("Shutoko + No Hesi configured. {}", note), false);
    }

    // -----------------------------------------------------------------------
    // Sidebar (compact 60px Antigravity icon rail with vector icons & tooltips)
    // -----------------------------------------------------------------------
    fn draw_sidebar(&mut self, ctx: &egui::Context) {
        let running = self.runner.is_running();
        let load = estimate_load(&self.profile);
        let avail_ver = self.update_state.lock().ok().and_then(|u| {
            if u.phase == UpdatePhase::Available {
                u.latest.as_ref().map(|i| i.version.clone())
            } else {
                None
            }
        });
        let has_update = avail_ver.is_some();

        egui::SidePanel::left("sidebar")
            .exact_width(60.0)
            .resizable(false)
            .frame(
                egui::Frame::NONE
                    .fill(BG_SIDEBAR)
                    .inner_margin(egui::Margin::symmetric(10, 14))
                    .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE)),
            )
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    if let Some(tex) = &self.logo_texture {
                        let logo_resp = ui.add(
                            egui::Image::new(tex)
                                .fit_to_exact_size(egui::vec2(28.0, 28.0))
                                .sense(egui::Sense::hover()),
                        );
                        logo_resp.on_hover_text(format!("AC Server Launcher v{}", CURRENT_VERSION));
                    }
                    ui.add_space(5.0);
                    let status_col = if running { GREEN } else { TEXT_MUTED };
                    let dot_resp = {
                        let (r, resp) = ui.allocate_exact_size(egui::vec2(12.0, 10.0), egui::Sense::hover());
                        ui.painter().circle_filled(r.center(), 3.5, status_col);
                        resp
                    };
                    let status_tip = if running {
                        format!("Online  {}", self.runner.uptime_str())
                    } else {
                        "Offline".to_string()
                    };
                    dot_resp.on_hover_text(status_tip);

                    ui.add_space(14.0);
                    subtle_divider(ui);
                    ui.add_space(14.0);

                    let nav = [
                        (ActiveTab::Launch, "Launch"),
                        (ActiveTab::CarsAndMods, "Cars & Mods"),
                        (ActiveTab::MapsAndTraffic, "Maps & Traffic"),
                        (ActiveTab::FriendsAndLogs, "Friends & Logs"),
                        (ActiveTab::Settings, "Settings"),
                    ];

                    for (tab, label) in nav {
                        let badge = tab == ActiveTab::Settings && has_update;
                        if sidebar_icon_item(ui, tab, label, self.active_tab == tab, badge)
                            .clicked()
                        {
                            self.active_tab = tab;
                        }
                        ui.add_space(6.0);
                    }
                });

                ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                    let ver_resp = ui.label(
                        egui::RichText::new(format!("v{}", CURRENT_VERSION))
                            .size(9.5)
                            .color(if load.is_safe { TEXT_MUTED } else { AMBER }),
                    );
                    ver_resp.on_hover_text(format!(
                        "Estimated load: ~{:.0}% CPU | ~{} MB RAM",
                        load.cpu_pct, load.ram_mb
                    ));
                    ui.add_space(8.0);

                    if let Some(ver) = avail_ver {
                        if sidebar_action_icon(
                            ui,
                            SidebarActionIcon::Update,
                            ACCENT,
                            &format!("Update v{} available", ver),
                            egui::vec2(38.0, 28.0),
                        )
                        .clicked()
                        {
                            self.active_tab = ActiveTab::Settings;
                        }
                        ui.add_space(6.0);
                    }

                    if running {
                        if sidebar_action_icon(
                            ui,
                            SidebarActionIcon::Stop,
                            RED_BTN,
                            "Stop Server",
                            egui::vec2(38.0, 34.0),
                        )
                        .clicked()
                        {
                            self.stop_server();
                        }
                        ui.add_space(6.0);
                        if sidebar_action_icon(
                            ui,
                            SidebarActionIcon::Join,
                            ACCENT,
                            "Join Game",
                            egui::vec2(38.0, 34.0),
                        )
                        .clicked()
                        {
                            self.launch_content_manager_join("127.0.0.1");
                        }
                    } else if sidebar_action_icon(
                        ui,
                        SidebarActionIcon::Play,
                        ACCENT,
                        "Start Server",
                        egui::vec2(38.0, 36.0),
                    )
                    .clicked()
                    {
                        self.start_server();
                    }

                    ui.add_space(10.0);
                    subtle_divider(ui);
                });
            });
    }

    fn draw_active_download_strip(&self, ui: &mut egui::Ui) {
        let dl = self
            .download_state
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        if !dl.active {
            return;
        }
        tinted_banner(ui, ACCENT_SOFT, ACCENT, |ui| {
            ui.label(
                egui::RichText::new(&dl.label)
                    .size(12.5)
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(4.0);
            if let Some(total) = dl.total_bytes {
                if total > 0 {
                    let frac = (dl.downloaded_bytes as f32 / total as f32).clamp(0.0, 1.0);
                    ui.add(egui::ProgressBar::new(frac).fill(ACCENT).show_percentage());
                    return;
                }
            }
            ui.add(egui::ProgressBar::new(0.35).fill(ACCENT).animate(true));
        });
        ui.add_space(10.0);
    }

    fn apply_hardware_recommendation(&mut self) {
        let rec = self.hardware.recommend();
        if let Some(preset) = builtin_traffic_presets()
            .into_iter()
            .find(|p| p.id == rec.preset_id)
        {
            self.try_apply_traffic_preset(&preset);
        }
        self.profile.traffic.enabled = true;
        self.profile.traffic.low_cpu_streaming_mode = true;
        self.profile.traffic.ai_per_player_active = rec.recommended_ai_per_player;
        self.profile.traffic.max_active_ai_slots = rec.recommended_max_ai_slots;
        self.profile.num_threads = rec.recommended_num_threads;
        self.profile.client_send_interval_hz = rec.recommended_send_hz;
        self.profile.pin_to_efficiency_cores = true;
        self.profile.lower_server_priority = true;
        self.set_status(
            format!(
                "Applied recommended profile: {} ({} thread(s) pinned, Below Normal priority).",
                rec.preset_label, self.hardware.target_thread_count
            ),
            false,
        );
    }

    fn draw_recommended_for_pc_card(&mut self, ui: &mut egui::Ui) {
        let rec = self.hardware.recommend();
        let ram_text = format!(
            "{:.1} GB total ({:.1} GB free)",
            self.hardware.total_ram_gb, self.hardware.available_ram_gb
        );
        let core_badge = if self.hardware.is_hybrid {
            "E-Core Pinning"
        } else {
            "Trailing Core Pinning"
        };

        card_frame(ui, Some("Recommended for Your PC"), |ui| {
            settings_row(ui, "Processor", |ui| {
                status_pill(ui, core_badge, ACCENT, ACCENT_SOFT);
                ui.label(
                    egui::RichText::new(format!(
                        "{}  ({})",
                        self.hardware.cpu_name,
                        self.hardware.core_layout_label()
                    ))
                    .size(12.5)
                    .color(TEXT_PRIMARY),
                );
            });
            row_divider(ui);
            settings_row(ui, "Memory (RAM)", |ui| {
                ui.label(
                    egui::RichText::new(ram_text)
                        .size(12.5)
                        .color(TEXT_PRIMARY),
                );
            });
            row_divider(ui);
            settings_row(ui, "Recommended Preset", |ui| {
                if ui
                    .add(primary_button(
                        "Apply Recommended",
                        ACCENT,
                        egui::vec2(146.0, 28.0),
                    ))
                    .clicked()
                {
                    self.apply_hardware_recommendation();
                }
                status_pill(ui, rec.preset_label, GREEN, GREEN_SOFT);
            });
            row_divider(ui);
            settings_row(ui, "CPU Optimization", |ui| {
                ui.checkbox(
                    &mut self.profile.lower_server_priority,
                    "Below Normal priority",
                );
                ui.checkbox(
                    &mut self.profile.pin_to_efficiency_cores,
                    if self.hardware.is_hybrid {
                        "Pin server to E-cores"
                    } else {
                        "Pin server to unused cores"
                    },
                );
            });
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(format!("{}  {}", self.hardware.strategy_summary, rec.reason))
                    .size(11.5)
                    .color(TEXT_MUTED),
            );
        });
    }

    // -----------------------------------------------------------------------
    // Tab 1: Launch (Antigravity row-list style matching screenshot)
    // -----------------------------------------------------------------------
    fn draw_launch_tab(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            page_header(
                ui,
                "Launch",
                "Configure track, rules, traffic, and street racers in one place.",
            );

            self.draw_update_banner(ui);
            self.draw_active_download_strip(ui);

            // First-run setup prompts (only shown when missing)
            let srv_exe_ok = self
                .effective_server_dir()
                .join(self.profile.engine.exe_name())
                .is_file();
            let needs_dotnet =
                self.profile.engine == ServerEngine::AssettoServer && self.dotnet_info.is_none();

            if !srv_exe_ok || needs_dotnet {
                tinted_banner(ui, AMBER_SOFT, AMBER, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new("Quick setup:")
                                .size(13.0)
                                .strong()
                                .color(AMBER),
                        );
                        if !srv_exe_ok {
                            if ui
                                .add(primary_button("Download AssettoServer", ACCENT, egui::vec2(170.0, 28.0)))
                                .clicked()
                            {
                                let dst = self.effective_server_dir();
                                start_download_assetto_server(dst, self.download_state.clone());
                            }
                        }
                        if needs_dotnet {
                            if ui
                                .add(secondary_button("Install .NET 8 Runtime", 28.0))
                                .clicked()
                            {
                                start_install_dotnet8(self.download_state.clone());
                            }
                        }
                    });
                });
                ui.add_space(12.0);
            }

            // Live connect card when online
            if self.runner.is_running() {
                let (best_ip, net) = self.resolved_friend_ip();
                let web_link = self.build_web_join_link(&best_ip);
                tinted_banner(ui, GREEN_SOFT, GREEN, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        paint_dot(ui, 4.5, GREEN);
                        ui.label(
                            egui::RichText::new(format!("Server Online ({})", self.runner.uptime_str()))
                                .size(14.0)
                                .strong()
                                .color(TEXT_PRIMARY),
                        );
                        ui.label(
                            egui::RichText::new(format!("  {}:{}", best_ip, self.profile.http_port))
                                .size(12.5)
                                .monospace()
                                .color(TEXT_SECONDARY),
                        );
                        if net.radmin_or_vpn_ip.is_some() {
                            status_pill(ui, "VPN", ACCENT, ACCENT_SOFT);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(secondary_button("Copy Invite Link", 28.0)).clicked() {
                                ui.ctx().copy_text(web_link);
                                self.set_status("Invite link copied.", false);
                            }
                            if ui
                                .add(primary_button("Join (CM)", ACCENT, egui::vec2(96.0, 28.0)))
                                .clicked()
                            {
                                self.launch_content_manager_join("127.0.0.1");
                            }
                        });
                    });
                });
                ui.add_space(12.0);
            }

            // Main Antigravity Row-List Card
            card_frame(ui, None, |ui| {
                // Row: Track
                let mut picked_new_track = false;
                settings_row(ui, "Track", |ui| {
                    if ui.add(secondary_button("Shutoko Setup", 28.0)).clicked() {
                        self.select_shutoko_one_click();
                    }
                    let current_name = self.current_track_display_name();
                    egui::ComboBox::from_id_salt("home_track_combo")
                        .selected_text(truncate_str(&current_name, 34))
                        .width(280.0)
                        .show_ui(ui, |ui| {
                            for tr in &self.tracks {
                                let label = if tr.has_any_ai_spline() {
                                    format!("{} [AI]", tr.name)
                                } else {
                                    tr.name.clone()
                                };
                                if ui
                                    .selectable_label(self.profile.track_id == tr.id, label)
                                    .clicked()
                                {
                                    self.profile.track_id = tr.id.clone();
                                    self.profile.track_layout = tr
                                        .layouts
                                        .iter()
                                        .find(|l| l.has_ai_spline)
                                        .or_else(|| tr.layouts.first())
                                        .map(|l| l.id.clone())
                                        .unwrap_or_default();
                                    picked_new_track = true;
                                }
                            }
                        });
                });
                if picked_new_track
                    && self.profile.traffic.selected_pack == TrafficPackKind::AutoForMap
                {
                    let note = apply_traffic_pack_to_profile(
                        &mut self.profile,
                        TrafficPackKind::AutoForMap,
                        &self.cars,
                    );
                    self.set_status(note, false);
                }

                // Optional layout row
                if let Some(tr) = self.tracks.iter().find(|t| t.id == self.profile.track_id) {
                    if tr.layouts.len() > 1 {
                        row_divider(ui);
                        let cur_lay_name = tr
                            .layouts
                            .iter()
                            .find(|l| l.id == self.profile.track_layout)
                            .map(|l| l.name.clone())
                            .unwrap_or_else(|| self.profile.track_layout.clone());
                        settings_row(ui, "Layout", |ui| {
                            egui::ComboBox::from_id_salt("home_layout_combo")
                                .selected_text(truncate_str(&cur_lay_name, 32))
                                .width(280.0)
                                .show_ui(ui, |ui| {
                                    for lay in &tr.layouts {
                                        let label = if lay.has_ai_spline {
                                            format!("{} [AI]", lay.name)
                                        } else {
                                            lay.name.clone()
                                        };
                                        if ui
                                            .selectable_label(
                                                self.profile.track_layout == lay.id,
                                                label,
                                            )
                                            .clicked()
                                        {
                                            self.profile.track_layout = lay.id.clone();
                                        }
                                    }
                                });
                        });
                    }
                }

                row_divider(ui);

                // Row: Weather
                settings_row(ui, "Weather", |ui| {
                    let presets = builtin_weather_presets();
                    egui::ComboBox::from_id_salt("home_weather_combo")
                        .selected_text(&self.profile.weather.preset_name)
                        .width(280.0)
                        .show_ui(ui, |ui| {
                            for wp in &presets {
                                if ui
                                    .selectable_label(
                                        self.profile.weather.preset_name == wp.preset_name,
                                        &wp.preset_name,
                                    )
                                    .clicked()
                                {
                                    self.profile.weather = wp.clone();
                                }
                            }
                        });
                });

                row_divider(ui);

                // Row: Ruleset
                settings_row(ui, "Ruleset", |ui| {
                    let opts = [
                        (ServerRuleset::RealisticRace, "Realistic"),
                        (ServerRuleset::PhotoCruise, "Photo Mode"),
                        (ServerRuleset::NoHesiFull, "No Hesi"),
                    ];
                    for (rs, lbl) in opts {
                        let sel = self.profile.photo_friends.ruleset == rs;
                        if ui
                            .add(pill_toggle(lbl, sel, 28.0))
                            .on_hover_text(rs.summary())
                            .clicked()
                        {
                            apply_ruleset_to_profile(&mut self.profile, rs);
                            self.set_status(format!("Ruleset: {}", rs.title()), false);
                        }
                    }
                });

                row_divider(ui);

                // Row: AI Traffic pack
                let srp_status = self.cached_srp_status.clone();
                settings_row(ui, "AI Traffic", |ui| {
                    if self.profile.traffic.enabled {
                        let mut picked_pack: Option<TrafficPackKind> = None;
                        egui::ComboBox::from_id_salt("home_pack_combo")
                            .selected_text(self.profile.traffic.selected_pack.title())
                            .width(240.0)
                            .show_ui(ui, |ui| {
                                for &pk in TrafficPackKind::all() {
                                    let locked = pk == TrafficPackKind::ShutokoTrafficOnly
                                        && !srp_status.is_traffic_ready();
                                    let lbl = if locked {
                                        format!("[Locked] {}", pk.title())
                                    } else {
                                        pk.title().to_string()
                                    };
                                    let tip = if locked {
                                        srp_status.missing_reason()
                                    } else {
                                        pk.subtitle().to_string()
                                    };
                                    if ui
                                        .selectable_label(
                                            self.profile.traffic.selected_pack == pk,
                                            lbl,
                                        )
                                        .on_hover_text(tip)
                                        .clicked()
                                    {
                                        picked_pack = Some(pk);
                                    }
                                }
                            });
                        if let Some(pk) = picked_pack {
                            self.try_apply_traffic_pack(pk);
                        }
                    }
                    ui.checkbox(&mut self.profile.traffic.enabled, "Enabled");
                });

                if self.profile.traffic.enabled {
                    row_divider(ui);
                    // Row: Traffic Preset pills
                    settings_row(ui, "Traffic Preset", |ui| {
                        let presets = builtin_traffic_presets();
                        let labels = [
                            ("photo_cruise", "Cruise 40"),
                            ("calm_city", "Light 80"),
                            ("shutoko_highway", "Highway 400"),
                            ("shashki_pro", "No Hesi 1500"),
                            ("ultra_3000_zerolag", "Max 3000"),
                            ("shutoko_exclusive", "SRP Mix"),
                        ];
                        let mut picked: Option<TrafficPreset> = None;
                        for (id, short_lbl) in labels {
                            if let Some(p) = presets.iter().find(|x| x.id == id) {
                                let locked = id == "shutoko_exclusive"
                                    && !srp_status.is_traffic_ready();
                                let display = if locked {
                                    format!("{} (Locked)", short_lbl)
                                } else {
                                    short_lbl.to_string()
                                };
                                let sel = self.profile.traffic.preset_name == p.config.preset_name;
                                let tip = if locked {
                                    srp_status.missing_reason()
                                } else {
                                    p.description.to_string()
                                };
                                if ui
                                    .add(pill_toggle(&display, sel, 28.0))
                                    .on_hover_text(tip)
                                    .clicked()
                                {
                                    picked = Some(p.clone());
                                }
                            }
                        }
                        if let Some(p) = picked {
                            self.try_apply_traffic_preset(&p);
                        }
                    });

                    // Street Racers & Police row (Police toggle works on all maps with traffic!)
                    row_divider(ui);
                    settings_row(ui, "Pursuit & Racers", |ui| {
                        ui.checkbox(
                            &mut self.profile.traffic.police_enabled,
                            "Police Chase (>100 km/h)",
                        )
                        .on_hover_text(
                            "Marked patrol units cruise calmly in traffic and activate red/blue strobes & pursuit if you speed past over 100 km/h.",
                        );
                        if self.profile.traffic.police_enabled {
                            ui.add(
                                egui::DragValue::new(&mut self.profile.traffic.police_count)
                                    .range(1..=100)
                                    .suffix(" units"),
                            );
                        }
                        ui.checkbox(
                            &mut self.profile.traffic.phantoms_enabled,
                            "Phantoms (Undercover)",
                        )
                        .on_hover_text(
                            "Unmarked civilian traffic cars (hidden nametag) that light up red/blue strobes and chase you if you fly past over 100 km/h.",
                        );
                        if self.profile.traffic.phantoms_enabled {
                            ui.add(
                                egui::DragValue::new(&mut self.profile.traffic.phantom_count)
                                    .range(1..=100)
                                    .suffix(" units"),
                            );
                        }
                        if ui.add(secondary_button("Pick Cars...", 24.0)).clicked() {
                            self.active_tab = ActiveTab::MapsAndTraffic;
                        }
                        if self.profile.traffic.shutoko_only_strict
                            || self.profile.traffic.selected_pack
                                == TrafficPackKind::ShutokoTrafficOnly
                        {
                            ui.checkbox(
                                &mut self.profile.traffic.street_racers_enabled,
                                "Weaving Racers",
                            )
                            .on_hover_text(
                                "Solo or 3-5 car crew of tuned JDM/SRP cars that weave around traffic and respawn behind you.",
                            );
                            if ui.add(secondary_button("Shuffle Crew", 26.0)).clicked() {
                                self.reroll_shutoko_mix();
                            }
                            ui.label(
                                egui::RichText::new(summarize_traffic_roles(&self.profile.car_slots))
                                    .size(11.5)
                                    .color(TEXT_SECONDARY),
                            );
                        }
                    });
                }

                row_divider(ui);

                // Row: Player cars
                let mut remove_idx: Option<usize> = None;
                let mut locked_names: Vec<String> = Vec::new();
                settings_row(ui, "Player Cars", |ui| {
                    if ui.add(secondary_button("Edit Cars", 28.0)).clicked() {
                        self.active_tab = ActiveTab::CarsAndMods;
                    }
                    let mut count = 0usize;
                    for (idx, slot) in self.profile.car_slots.iter().enumerate() {
                        if slot.is_traffic {
                            continue;
                        }
                        count += 1;
                        let is_locked = self
                            .cars
                            .iter()
                            .any(|c| c.id == slot.car_id && c.online_locked);
                        if is_locked {
                            locked_names.push(slot.display_name.clone());
                        }
                        egui::Frame::NONE
                            .fill(if is_locked { AMBER_SOFT } else { BG_CONTROL })
                            .stroke(egui::Stroke::new(
                                1.0_f32,
                                if is_locked { AMBER } else { BORDER_SUBTLE },
                            ))
                            .corner_radius(14.0)
                            .inner_margin(egui::Margin::symmetric(10, 4))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    if is_locked {
                                        paint_dot(ui, 3.0, AMBER);
                                    }
                                    ui.label(
                                        egui::RichText::new(&slot.display_name)
                                            .size(12.0)
                                            .color(if is_locked { AMBER } else { TEXT_PRIMARY }),
                                    )
                                    .on_hover_text(if is_locked {
                                        "ACI_ENTITLEMENTS / Luraph DRM lock: works offline or on official servers only; blocks throttle on private/Radmin/LAN servers."
                                    } else {
                                        ""
                                    });
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new("x")
                                                    .size(11.5)
                                                    .color(TEXT_SECONDARY),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    {
                                        remove_idx = Some(idx);
                                    }
                                });
                            });
                    }
                    if count == 0 {
                        ui.label(egui::RichText::new("None selected").size(12.0).color(AMBER));
                    }
                });
                if !locked_names.is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(format!(
                            "Warning: {} has an ACI_ENTITLEMENTS / Luraph DRM lock (blocked on private/Radmin servers). Switch to Kunos or unlocked mods.",
                            locked_names.join(", ")
                        ))
                        .size(11.5)
                        .color(AMBER),
                    );
                }
                if let Some(i) = remove_idx {
                    self.profile.car_slots.remove(i);
                }

                row_divider(ui);

                // Footer action row: Load estimate + Start/Stop
                let load = estimate_load(&self.profile);
                ui.horizontal(|ui| {
                    let dot_col = if load.is_safe { GREEN } else { AMBER };
                    paint_dot(ui, 4.0, dot_col);
                    ui.label(
                        egui::RichText::new(format!(
                            "Estimated load: ~{:.0}% CPU, ~{} MB RAM, {} cars rendered near player",
                            load.cpu_pct, load.ram_mb, load.active_rendered_cars
                        ))
                        .size(12.0)
                        .color(TEXT_SECONDARY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.runner.is_running() {
                            if ui
                                .add(primary_button("Stop Server", RED_BTN, egui::vec2(140.0, 36.0)))
                                .clicked()
                            {
                                self.stop_server();
                            }
                        } else if ui
                            .add(primary_button("Start Server", ACCENT, egui::vec2(150.0, 36.0)))
                            .clicked()
                        {
                            self.start_server();
                        }
                    });
                });
            });

            ui.add_space(14.0);
            self.draw_recommended_for_pc_card(ui);

            ui.add_space(12.0);
            if !self.current_track_has_ai() && self.profile.traffic.enabled {
                ui.label(
                    egui::RichText::new(
                        "Tip: selected track has no local AI spline yet. Click 'Shutoko Setup' or download a spline in Maps & Traffic.",
                    )
                    .size(12.0)
                    .color(AMBER),
                );
            } else {
                ui.label(
                    egui::RichText::new(
                        "Tip: drag and drop any .zip, .7z, .rar, .ai, .aip, or traffic.json directly onto this window to install.",
                    )
                    .size(12.0)
                    .color(TEXT_MUTED),
                );
            }
        });
    }

    // -----------------------------------------------------------------------
    // Tab 2: Cars & Mods
    // -----------------------------------------------------------------------
    fn draw_cars_and_mods_tab(&mut self, ui: &mut egui::Ui) {
        page_header(
            ui,
            "Cars & Mods",
            "Choose player cars, review traffic roles, and drop mod archives directly onto the window.",
        );

        self.draw_active_download_strip(ui);

        card_frame(ui, None, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.add(primary_button("Add Mod Archive...", ACCENT, egui::vec2(148.0, 30.0))).clicked() {
                    if let Some(files) = rfd::FileDialog::new()
                        .add_filter("AC Mods", &["zip", "7z", "rar", "ai", "aip", "json"])
                        .pick_files()
                    {
                        self.install_paths_like_cm(files);
                    }
                }
                if ui.add(secondary_button("Add Mod Folder...", 30.0)).clicked() {
                    if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                        self.install_paths_like_cm(vec![folder]);
                    }
                }
                if ui.add(secondary_button("Rescan AC", 30.0)).clicked() {
                    self.rescan_ac_content();
                }
                ui.label(
                    egui::RichText::new("Drop .zip / .7z / .rar / .ai / .aip anywhere on this window")
                        .size(12.0)
                        .color(TEXT_MUTED),
                );
            });
        });

        ui.add_space(12.0);

        ui.columns(2, |cols| {
            // Left: Installed library
            card_frame(&mut cols[0], Some("Installed Cars"), |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.car_search)
                            .hint_text("Search name or folder...")
                            .desired_width(ui.available_width() - 4.0),
                    );
                });
                ui.add_space(8.0);
                let q = self.car_search.to_lowercase();
                let filtered: Vec<CarInfo> = self
                    .cars
                    .iter()
                    .filter(|c| {
                        q.is_empty()
                            || c.name.to_lowercase().contains(&q)
                            || c.id.to_lowercase().contains(&q)
                            || c.brand.to_lowercase().contains(&q)
                    })
                    .cloned()
                    .collect();

                egui::ScrollArea::vertical()
                    .id_salt("cars_lib_scroll")
                    .max_height(410.0)
                    .show(ui, |ui| {
                        if filtered.is_empty() {
                            ui.label(
                                egui::RichText::new("No matching cars found.").color(TEXT_MUTED),
                            );
                        }
                        for c in filtered.iter().take(200) {
                            ui.horizontal(|ui| {
                                if c.online_locked {
                                    status_pill(ui, "LOCKED", AMBER, AMBER_SOFT);
                                }
                                ui.label(
                                    egui::RichText::new(truncate_str(&c.name, 26))
                                        .size(12.5)
                                        .color(TEXT_PRIMARY),
                                )
                                .on_hover_text(if c.online_locked {
                                    format!(
                                        "{}\nOnline-locked (ACI_ENTITLEMENTS / Luraph DRM): blocks throttle on private/Radmin/LAN servers. Works offline or on official servers only.",
                                        c.id
                                    )
                                } else {
                                    c.id.clone()
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button("+ Traffic").clicked() {
                                            self.add_or_increment_car(
                                                &c.id,
                                                &format!("{} (Traffic)", c.name),
                                                "",
                                                true,
                                            );
                                        }
                                        if ui.small_button("+ Player").clicked() {
                                            self.add_or_increment_car(&c.id, &c.name, "", false);
                                        }
                                    },
                                );
                            });
                            row_divider_tight(ui);
                        }
                    });
            });

            // Right: Selected slots on server
            card_frame(&mut cols[1], Some("Server Car Slots"), |ui| {
                let srp_status = self.cached_srp_status.clone();
                let mut picked_pack: Option<TrafficPackKind> = None;
                ui.horizontal_wrapped(|ui| {
                    egui::ComboBox::from_id_salt("mods_pack_combo")
                        .selected_text(self.profile.traffic.selected_pack.title())
                        .width(220.0)
                        .show_ui(ui, |ui| {
                            for &pk in TrafficPackKind::all() {
                                let locked = pk == TrafficPackKind::ShutokoTrafficOnly
                                    && !srp_status.is_traffic_ready();
                                let lbl = if locked {
                                    format!("[Locked] {}", pk.title())
                                } else {
                                    pk.title().to_string()
                                };
                                if ui
                                    .selectable_label(
                                        self.profile.traffic.selected_pack == pk,
                                        lbl,
                                    )
                                    .on_hover_text(if locked {
                                        srp_status.missing_reason()
                                    } else {
                                        pk.subtitle().to_string()
                                    })
                                    .clicked()
                                {
                                    picked_pack = Some(pk);
                                }
                            }
                        });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Clear All").clicked() {
                            self.profile.car_slots.clear();
                        }
                    });
                });
                if let Some(pk) = picked_pack {
                    self.try_apply_traffic_pack(pk);
                }

                ui.add_space(8.0);
                let mut remove_idx: Option<usize> = None;
                let cars_ref = &self.cars;

                egui::ScrollArea::vertical()
                    .id_salt("selected_cars_scroll")
                    .max_height(410.0)
                    .show(ui, |ui| {
                        if self.profile.car_slots.is_empty() {
                            ui.label(
                                egui::RichText::new("No cars selected. Add from the left.")
                                    .color(TEXT_MUTED),
                            );
                        }
                        for (idx, slot) in self.profile.car_slots.iter_mut().enumerate() {
                            egui::Frame::NONE
                                .fill(BG_RECESSED)
                                .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .corner_radius(8.0)
                                .inner_margin(egui::Margin::symmetric(10, 7))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        if slot.is_traffic {
                                            let (fg, bg) = match slot.role {
                                                TrafficRole::StreetRacer => (RED, RED_SOFT),
                                                TrafficRole::Truck | TrafficRole::Bus => {
                                                    (GREEN, GREEN_SOFT)
                                                }
                                                TrafficRole::Taxi | TrafficRole::Passenger => {
                                                    (AMBER, AMBER_SOFT)
                                                }
                                            };
                                            status_pill(ui, slot.role.label(), fg, bg);
                                        } else {
                                            status_pill(ui, "Player", ACCENT, ACCENT_SOFT);
                                            if cars_ref
                                                .iter()
                                                .any(|c| c.id == slot.car_id && c.online_locked)
                                            {
                                                status_pill(ui, "LOCKED", AMBER, AMBER_SOFT);
                                            }
                                        }
                                        ui.label(
                                            egui::RichText::new(truncate_str(&slot.display_name, 30))
                                                .size(12.5)
                                                .strong()
                                                .color(TEXT_PRIMARY),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            egui::RichText::new("x")
                                                                .color(TEXT_SECONDARY),
                                                        )
                                                        .frame(false),
                                                    )
                                                    .clicked()
                                                {
                                                    remove_idx = Some(idx);
                                                }
                                            },
                                        );
                                    });
                                    ui.add_space(4.0);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.checkbox(&mut slot.is_traffic, "AI");
                                        ui.label(
                                            egui::RichText::new(if slot.is_traffic {
                                                "Weight:"
                                            } else {
                                                "Slots:"
                                            })
                                            .size(11.5)
                                            .color(TEXT_SECONDARY),
                                        );
                                        ui.add(egui::DragValue::new(&mut slot.count).range(1..=100));

                                        let skins: Vec<String> = cars_ref
                                            .iter()
                                            .find(|c| c.id == slot.car_id)
                                            .map(|c| c.skins.clone())
                                            .unwrap_or_default();
                                        if !skins.is_empty() {
                                            egui::ComboBox::from_id_salt(format!("skin_{}", idx))
                                                .selected_text(if slot.skin.is_empty() {
                                                    "Auto rotate"
                                                } else {
                                                    &slot.skin
                                                })
                                                .width(120.0)
                                                .show_ui(ui, |ui| {
                                                    ui.selectable_value(
                                                        &mut slot.skin,
                                                        String::new(),
                                                        "Auto rotate",
                                                    );
                                                    for sk in &skins {
                                                        ui.selectable_value(
                                                            &mut slot.skin,
                                                            sk.clone(),
                                                            sk,
                                                        );
                                                    }
                                                });
                                        }
                                    });
                                });
                            ui.add_space(4.0);
                        }
                    });
                if let Some(i) = remove_idx {
                    self.profile.car_slots.remove(i);
                }
            });
        });

        ui.add_space(10.0);
        egui::CollapsingHeader::new(
            egui::RichText::new("Install by direct URL or manual car ID")
                .size(12.5)
                .color(TEXT_SECONDARY),
        )
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Direct mod URL:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.direct_mod_url)
                        .hint_text("https://.../mod.zip or .7z or fast_lane.aip")
                        .desired_width(360.0),
                );
                if ui.button("Download & Install").clicked() {
                    start_download_and_install_url(
                        self.direct_mod_url.clone(),
                        PathBuf::from(self.profile.ac_root_dir.trim()),
                        self.effective_server_dir(),
                        self.profile.track_id.clone(),
                        self.profile.track_layout.clone(),
                        self.download_state.clone(),
                    );
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Manual car ID:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.manual_car_id)
                        .hint_text("e.g. srp_bcnr33_wangan")
                        .desired_width(220.0),
                );
                if ui.button("Add Player").clicked() && !self.manual_car_id.trim().is_empty() {
                    let id = self.manual_car_id.trim().to_string();
                    self.add_or_increment_car(&id, &id, "", false);
                    self.manual_car_id.clear();
                }
                if ui.button("Add Traffic").clicked() && !self.manual_car_id.trim().is_empty() {
                    let id = self.manual_car_id.trim().to_string();
                    self.add_or_increment_car(&id, &id, "", true);
                    self.manual_car_id.clear();
                }
            });
        });

        if !self.recent_installs.is_empty() {
            ui.add_space(8.0);
            egui::CollapsingHeader::new(
                egui::RichText::new(format!("Recent installs ({})", self.recent_installs.len()))
                    .size(12.5)
                    .color(TEXT_SECONDARY),
            )
            .show(ui, |ui| {
                for r in &self.recent_installs {
                    ui.label(egui::RichText::new(r.summary()).size(12.0).color(TEXT_SECONDARY));
                }
            });
        }
    }

    // -----------------------------------------------------------------------
    // Tab 3: Maps & Traffic
    // -----------------------------------------------------------------------
    fn draw_maps_and_traffic_tab(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            page_header(
                ui,
                "Maps & Traffic",
                "Select tracks, manage AI splines, and configure Shutoko traffic & weaving street racers.",
            );

            self.draw_update_banner(ui);
            self.draw_active_download_strip(ui);

            // Shutoko Hub Card
            let srp_status = self.cached_srp_status.clone();
            card_frame(ui, Some("Shutoko Revival Project (SRP) Hub"), |ui| {
                ui.horizontal_wrapped(|ui| {
                    status_pill(
                        ui,
                        if srp_status.is_traffic_ready() {
                            "SRP Traffic Ready"
                        } else {
                            "SRP Traffic Missing"
                        },
                        if srp_status.is_traffic_ready() { GREEN } else { AMBER },
                        if srp_status.is_traffic_ready() { GREEN_SOFT } else { AMBER_SOFT },
                    );
                    ui.label(
                        egui::RichText::new(srp_status.badge_text())
                            .size(12.0)
                            .color(TEXT_SECONDARY),
                    );
                });
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(primary_button("Configure Shutoko + No Hesi", ACCENT, egui::vec2(205.0, 30.0)))
                        .clicked()
                    {
                        self.select_shutoko_one_click();
                    }
                    if ui.add(secondary_button("Download SRP Traffic Spline (5.5 MB)", 30.0)).clicked() {
                        if let Some(entry) = find_known_spline_for_track(SRP_TRACK_ID) {
                            start_download_known_spline(
                                entry,
                                SRP_TRACK_ID.to_string(),
                                PathBuf::from(self.profile.ac_root_dir.trim()),
                                self.effective_server_dir(),
                                self.download_state.clone(),
                            );
                        }
                    }
                    if ui.add(secondary_button("Download SRP Car Pack 3.6", 30.0)).clicked() {
                        start_download_srp_car_pack(
                            PathBuf::from(self.profile.ac_root_dir.trim()),
                            self.effective_server_dir(),
                            self.download_state.clone(),
                        );
                    }
                    if ui.add(secondary_button("Official SRP Site", 30.0)).clicked() {
                        Self::open_uri(SRP_OFFICIAL_WEBSITE_URL);
                    }
                });
            });

            ui.add_space(12.0);

            // Track browser
            card_frame(ui, Some("Installed Tracks"), |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.track_search)
                            .hint_text("Search tracks...")
                            .desired_width(260.0),
                    );
                    ui.checkbox(&mut self.only_ai_tracks, "With AI spline only");
                });
                ui.add_space(8.0);
                let q = self.track_search.to_lowercase();
                let tracks: Vec<TrackInfo> = self
                    .tracks
                    .iter()
                    .filter(|t| !self.only_ai_tracks || t.has_any_ai_spline())
                    .filter(|t| {
                        q.is_empty()
                            || t.name.to_lowercase().contains(&q)
                            || t.id.to_lowercase().contains(&q)
                    })
                    .cloned()
                    .collect();

                egui::ScrollArea::vertical()
                    .id_salt("tracks_browser_scroll")
                    .max_height(210.0)
                    .show(ui, |ui| {
                        for tr in &tracks {
                            let selected = self.profile.track_id == tr.id;
                            ui.horizontal(|ui| {
                                if ui.selectable_label(selected, &tr.name).clicked() {
                                    self.profile.track_id = tr.id.clone();
                                    self.profile.track_layout = tr
                                        .layouts
                                        .iter()
                                        .find(|l| l.has_ai_spline)
                                        .or_else(|| tr.layouts.first())
                                        .map(|l| l.id.clone())
                                        .unwrap_or_default();
                                }
                                if tr.has_any_ai_spline() {
                                    status_pill(ui, "AI Ready", GREEN, GREEN_SOFT);
                                } else {
                                    status_pill(ui, "No AI", TEXT_MUTED, BG_CONTROL);
                                    if let Some(entry) = find_known_spline_for_track(&tr.id) {
                                        if ui.small_button(format!("Get AI ({})", entry.size_hint)).clicked() {
                                            start_download_known_spline(
                                                entry,
                                                tr.id.clone(),
                                                PathBuf::from(self.profile.ac_root_dir.trim()),
                                                self.effective_server_dir(),
                                                self.download_state.clone(),
                                            );
                                        }
                                    }
                                }
                            });
                            row_divider_tight(ui);
                        }
                    });
            });

            ui.add_space(12.0);

            // Traffic Presets
            card_frame(ui, Some("Traffic Presets"), |ui| {
                let presets = builtin_traffic_presets();
                let mut picked_preset: Option<TrafficPreset> = None;
                let card_w = ((ui.available_width() - 12.0) * 0.5).max(260.0);

                egui::Grid::new("presets_grid")
                    .num_columns(2)
                    .spacing([12.0, 10.0])
                    .show(ui, |ui| {
                        for (idx, preset) in presets.iter().enumerate() {
                            let active =
                                self.profile.traffic.preset_name == preset.config.preset_name;
                            let is_srp = preset.id == "shutoko_exclusive";
                            let locked = is_srp && !srp_status.is_traffic_ready();
                            let bg = if active { ACCENT_SOFT } else { BG_RECESSED };
                            let border = if active {
                                ACCENT
                            } else if locked {
                                AMBER
                            } else {
                                BORDER_SUBTLE
                            };

                            egui::Frame::NONE
                                .fill(bg)
                                .stroke(egui::Stroke::new(1.0_f32, border))
                                .corner_radius(10.0)
                                .inner_margin(egui::Margin::same(12))
                                .show(ui, |ui| {
                                    ui.set_width(card_w - 26.0);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new(preset.title)
                                                .size(13.0)
                                                .strong()
                                                .color(TEXT_PRIMARY),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let lbl = if active {
                                                    "Active"
                                                } else if locked {
                                                    "Locked"
                                                } else {
                                                    "Select"
                                                };
                                                if ui.add(pill_toggle(lbl, active, 25.0)).clicked() {
                                                    picked_preset = Some(preset.clone());
                                                }
                                            },
                                        );
                                    });
                                    if is_srp {
                                        ui.add_space(3.0);
                                        ui.label(
                                            egui::RichText::new(srp_status.badge_text())
                                                .size(11.0)
                                                .color(if locked { AMBER } else { GREEN }),
                                        );
                                    }
                                    ui.add_space(4.0);
                                    ui.label(
                                        egui::RichText::new(preset.description)
                                            .size(11.5)
                                            .color(TEXT_SECONDARY),
                                    );
                                });
                            if idx % 2 == 1 {
                                ui.end_row();
                            }
                        }
                    });

                if let Some(p) = picked_preset {
                    self.try_apply_traffic_preset(&p);
                }

                ui.add_space(12.0);
                egui::CollapsingHeader::new(
                    egui::RichText::new("Advanced AI & Street Racers settings")
                        .size(12.5)
                        .color(TEXT_SECONDARY),
                )
                .show(ui, |ui| {
                    ui.add_space(6.0);
                    ui.columns(2, |cols| {
                        egui::Grid::new("adv_tr_l")
                            .num_columns(2)
                            .spacing([10.0, 8.0])
                            .show(&mut cols[0], |ui| {
                                ui.label("Virtual pool:");
                                ui.add(
                                    egui::Slider::new(
                                        &mut self.profile.traffic.target_traffic_count,
                                        0..=5000,
                                    )
                                    .suffix(" cars"),
                                );
                                ui.end_row();
                                ui.label("Active per player:");
                                ui.add(
                                    egui::Slider::new(
                                        &mut self.profile.traffic.ai_per_player_active,
                                        5..=150,
                                    )
                                    .suffix(" cars"),
                                );
                                ui.end_row();
                                ui.label("Max AI slots:");
                                ui.add(egui::Slider::new(
                                    &mut self.profile.traffic.max_active_ai_slots,
                                    10..=250,
                                ));
                                ui.end_row();
                                ui.label("Spawn min/max (m):");
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::DragValue::new(
                                            &mut self.profile.traffic.min_spawn_distance_m,
                                        )
                                        .range(60..=400),
                                    );
                                    ui.label("-");
                                    ui.add(
                                        egui::DragValue::new(
                                            &mut self.profile.traffic.max_spawn_distance_m,
                                        )
                                        .range(180..=1200),
                                    );
                                });
                                ui.end_row();
                                ui.label("Despawn (m):");
                                ui.add(egui::Slider::new(
                                    &mut self.profile.traffic.despawn_distance_m,
                                    300..=1500,
                                ));
                                ui.end_row();
                                ui.label("AI update Hz:");
                                ui.add(
                                    egui::Slider::new(&mut self.profile.traffic.ai_update_hz, 10..=30)
                                        .suffix(" Hz"),
                                );
                                ui.end_row();
                            });

                        egui::Grid::new("adv_tr_r")
                            .num_columns(2)
                            .spacing([10.0, 8.0])
                            .show(&mut cols[1], |ui| {
                                ui.label("Max speed:");
                                ui.add(
                                    egui::Slider::new(
                                        &mut self.profile.traffic.max_speed_kph,
                                        30..=220,
                                    )
                                    .suffix(" km/h"),
                                );
                                ui.end_row();
                                ui.label("Right lane offset:");
                                ui.add(
                                    egui::Slider::new(
                                        &mut self.profile.traffic.right_lane_offset_kph,
                                        -40..=20,
                                    )
                                    .suffix(" km/h"),
                                );
                                ui.end_row();
                                ui.label("Speed variation:");
                                ui.add(
                                    egui::Slider::new(
                                        &mut self.profile.traffic.max_speed_variation_pct,
                                        0.0..=1.0,
                                    )
                                    .fixed_decimals(2),
                                );
                                ui.end_row();
                                ui.label("Lane width:");
                                ui.add(
                                    egui::Slider::new(&mut self.profile.traffic.lane_width_m, 2.5..=5.0)
                                        .suffix(" m"),
                                );
                                ui.end_row();
                                ui.label("Safety gap (m):");
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::DragValue::new(
                                            &mut self.profile.traffic.min_safety_distance_m,
                                        )
                                        .range(5..=60),
                                    );
                                    ui.label("-");
                                    ui.add(
                                        egui::DragValue::new(
                                            &mut self.profile.traffic.max_safety_distance_m,
                                        )
                                        .range(15..=120),
                                    );
                                });
                                ui.end_row();
                                ui.label("Name prefix:");
                                ui.text_edit_singleline(&mut self.profile.traffic.name_prefix);
                                ui.end_row();
                            });
                    });

                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(
                            &mut self.profile.traffic.low_cpu_streaming_mode,
                            "Smart Streaming (Low-AI)",
                        );
                        ui.checkbox(&mut self.profile.traffic.two_way_traffic, "Two-way traffic");
                        ui.checkbox(
                            &mut self.profile.traffic.auto_multilane_shashki,
                            "Auto 2-lane weaving",
                        );
                        ui.checkbox(
                            &mut self.profile.traffic.disable_ai_collisions,
                            "Low-AI physics",
                        );
                        ui.checkbox(
                            &mut self.profile.traffic.hide_ai_from_leaderboard,
                            "Hide AI nametags",
                        );
                        ui.checkbox(
                            &mut self.profile.traffic.randomize_ai_colors,
                            "Random colors per spawn (/ABAH)",
                        );
                        ui.checkbox(
                            &mut self.profile.traffic.rare_heavy_vehicles,
                            "Rare trucks & buses",
                        );
                        ui.checkbox(
                            &mut self.profile.traffic.street_racers_enabled,
                            "Weaving street racers (plugin)",
                        );
                        ui.checkbox(
                            &mut self.profile.traffic.police_enabled,
                            "Police chase (>100 km/h)",
                        );
                        if self.profile.traffic.police_enabled {
                            ui.add(
                                egui::DragValue::new(&mut self.profile.traffic.police_count)
                                    .range(1..=100)
                                    .suffix(" cops"),
                            );
                        }
                        ui.checkbox(
                            &mut self.profile.traffic.phantoms_enabled,
                            "Phantom undercover cars",
                        );
                        if self.profile.traffic.phantoms_enabled {
                            ui.add(
                                egui::DragValue::new(&mut self.profile.traffic.phantom_count)
                                    .range(1..=100)
                                    .suffix(" phantoms"),
                            );
                        }
                    });

                    if self.profile.traffic.street_racers_enabled {
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label("1 crew per:");
                            ui.add(
                                egui::DragValue::new(
                                    &mut self.profile.traffic.street_racer_interval,
                                )
                                .range(150..=200)
                                .suffix(" cars"),
                            );
                            ui.label("Crew size:");
                            ui.add(
                                egui::DragValue::new(
                                    &mut self.profile.traffic.street_racer_pack_min,
                                )
                                .range(1..=5),
                            );
                            ui.label("to");
                            ui.add(
                                egui::DragValue::new(
                                    &mut self.profile.traffic.street_racer_pack_max,
                                )
                                .range(1..=5),
                            );
                            if ui.add(secondary_button("Shuffle Crew & Colors", 26.0)).clicked() {
                                self.reroll_shutoko_mix();
                            }
                        });
                    }
                });
            });

            ui.add_space(12.0);
            card_frame(ui, Some("Police & Phantom Cars (NFS Pursuit)"), |ui| {
                // Marked Police Units selector
                let mut police_remove: Option<usize> = None;
                settings_row(ui, "Police Cars", |ui| {
                    ui.add(
                        egui::DragValue::new(&mut self.profile.traffic.police_count)
                            .range(1..=100)
                            .suffix(" units"),
                    );
                    let mut picked_cop: Option<String> = None;
                    egui::ComboBox::from_id_salt("add_police_car_combo")
                        .selected_text("+ Add Police Car")
                        .width(190.0)
                        .show_ui(ui, |ui| {
                            for c in &self.cars {
                                let label = if crate::generator::is_police_car_keyword(&c.id)
                                    || crate::generator::is_police_car_keyword(&c.name)
                                {
                                    format!("[Police] {}", c.name)
                                } else {
                                    c.name.clone()
                                };
                                if ui.selectable_label(false, label).clicked() {
                                    picked_cop = Some(c.id.clone());
                                }
                            }
                        });
                    if let Some(cid) = picked_cop {
                        if !self.profile.traffic.police_car_ids.contains(&cid) {
                            self.profile.traffic.police_car_ids.push(cid);
                            self.profile.traffic.police_enabled = true;
                        }
                    }
                    if !self.profile.traffic.police_car_ids.is_empty()
                        && ui.small_button("Reset Auto").clicked()
                    {
                        self.profile.traffic.police_car_ids.clear();
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if self.profile.traffic.police_car_ids.is_empty() {
                        ui.label(
                            egui::RichText::new("Auto-selects installed police mod or fast player car.")
                                .size(11.5)
                                .color(TEXT_MUTED),
                        );
                    } else {
                        for (idx, cid) in self.profile.traffic.police_car_ids.iter().enumerate() {
                            let cname = self
                                .cars
                                .iter()
                                .find(|c| &c.id == cid)
                                .map(|c| c.name.as_str())
                                .unwrap_or(cid.as_str());
                            egui::Frame::NONE
                                .fill(ACCENT_SOFT)
                                .stroke(egui::Stroke::new(1.0_f32, ACCENT))
                                .corner_radius(14.0)
                                .inner_margin(egui::Margin::symmetric(10, 3))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(egui::RichText::new(cname).size(11.5).color(TEXT_PRIMARY));
                                        if ui.add(egui::Button::new(egui::RichText::new("x").size(11.0).color(TEXT_SECONDARY)).frame(false)).clicked() {
                                            police_remove = Some(idx);
                                        }
                                    });
                                });
                        }
                    }
                });
                if let Some(idx) = police_remove {
                    self.profile.traffic.police_car_ids.remove(idx);
                }

                row_divider(ui);

                // Undercover Phantom Units selector
                let mut phantom_remove: Option<usize> = None;
                settings_row(ui, "Phantom Cars", |ui| {
                    ui.add(
                        egui::DragValue::new(&mut self.profile.traffic.phantom_count)
                            .range(1..=100)
                            .suffix(" units"),
                    );
                    let mut picked_ph: Option<String> = None;
                    egui::ComboBox::from_id_salt("add_phantom_car_combo")
                        .selected_text("+ Add Phantom Car")
                        .width(190.0)
                        .show_ui(ui, |ui| {
                            for c in &self.cars {
                                if ui.selectable_label(false, &c.name).clicked() {
                                    picked_ph = Some(c.id.clone());
                                }
                            }
                        });
                    if let Some(cid) = picked_ph {
                        if !self.profile.traffic.phantom_car_ids.contains(&cid) {
                            self.profile.traffic.phantom_car_ids.push(cid);
                            self.profile.traffic.phantoms_enabled = true;
                        }
                    }
                    if !self.profile.traffic.phantom_car_ids.is_empty()
                        && ui.small_button("Reset Auto").clicked()
                    {
                        self.profile.traffic.phantom_car_ids.clear();
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if self.profile.traffic.phantom_car_ids.is_empty() {
                        ui.label(
                            egui::RichText::new("Auto-selects ordinary civilian traffic cars (disguised until >100 km/h).")
                                .size(11.5)
                                .color(TEXT_MUTED),
                        );
                    } else {
                        for (idx, cid) in self.profile.traffic.phantom_car_ids.iter().enumerate() {
                            let cname = self
                                .cars
                                .iter()
                                .find(|c| &c.id == cid)
                                .map(|c| c.name.as_str())
                                .unwrap_or(cid.as_str());
                            egui::Frame::NONE
                                .fill(BG_CONTROL)
                                .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .corner_radius(14.0)
                                .inner_margin(egui::Margin::symmetric(10, 3))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(egui::RichText::new(cname).size(11.5).color(TEXT_PRIMARY));
                                        if ui.add(egui::Button::new(egui::RichText::new("x").size(11.0).color(TEXT_SECONDARY)).frame(false)).clicked() {
                                            phantom_remove = Some(idx);
                                        }
                                    });
                                });
                        }
                    }
                });
                if let Some(idx) = phantom_remove {
                    self.profile.traffic.phantom_car_ids.remove(idx);
                }
            });

            ui.add_space(12.0);
            egui::CollapsingHeader::new(
                egui::RichText::new("Verified online AI traffic splines")
                    .size(12.5)
                    .color(TEXT_SECONDARY),
            )
            .show(ui, |ui| {
                for entry in KNOWN_ONLINE_SPLINES {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!("{} ({})", entry.display_name, entry.size_hint))
                                .size(12.0)
                                .color(TEXT_SECONDARY),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Download").clicked() {
                                start_download_known_spline(
                                    entry,
                                    entry.track_id.to_string(),
                                    PathBuf::from(self.profile.ac_root_dir.trim()),
                                    self.effective_server_dir(),
                                    self.download_state.clone(),
                                );
                            }
                        });
                    });
                }
            });
        });
    }

    // -----------------------------------------------------------------------
    // Tab 4: Friends & Logs
    // -----------------------------------------------------------------------
    fn draw_friends_and_logs_tab(&mut self, ui: &mut egui::Ui) {
        page_header(
            ui,
            "Friends & Logs",
            "Share join links, export portable friend packs, and inspect live server logs.",
        );

        let (best_ip, net) = self.resolved_friend_ip();
        let web_link = self.build_web_join_link(&best_ip);
        let acm_link = build_cm_join_link(&self.profile);

        card_frame(ui, Some("Invite Friends"), |ui| {
            settings_row(ui, "Public / VPN IP", |ui| {
                if ui.add(secondary_button("Refresh IPs", 26.0)).clicked() {
                    refresh_all_network(&self.network_info);
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.profile.photo_friends.public_ip)
                        .desired_width(180.0),
                );
            });
            row_divider(ui);
            settings_row(ui, "Detected IPs", |ui| {
                if let Some(vpn) = &net.radmin_or_vpn_ip {
                    if ui.small_button(format!("VPN {}", vpn)).clicked() {
                        self.profile.photo_friends.public_ip = vpn.clone();
                    }
                }
                if let Some(lan) = &net.lan_ip {
                    if ui.small_button(format!("LAN {}", lan)).clicked() {
                        self.profile.photo_friends.public_ip = lan.clone();
                    }
                }
                if let Some(pub_ip) = &net.public_ip {
                    if ui.small_button(format!("Public {}", pub_ip)).clicked() {
                        self.profile.photo_friends.public_ip = pub_ip.clone();
                    }
                }
            });
            row_divider(ui);
            settings_row(ui, "Actions", |ui| {
                if ui.add(primary_button("Join (CM)", ACCENT, egui::vec2(100.0, 28.0))).clicked() {
                    self.launch_content_manager_join("127.0.0.1");
                }
                if ui.add(secondary_button("Copy Web Invite", 28.0)).clicked() {
                    ui.ctx().copy_text(web_link);
                    self.set_status("Web invite link copied.", false);
                }
                if ui.add(secondary_button("Copy acmanager://", 28.0)).clicked() {
                    ui.ctx().copy_text(acm_link);
                    self.set_status("Content Manager link copied.", false);
                }
                if ui.add(secondary_button("Export Friend Pack", 28.0)).clicked() {
                    if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                        match export_friend_pack(&self.profile, &dir) {
                            Ok(pack_dir) => {
                                self.last_exported_pack = Some(pack_dir.clone());
                                self.set_status(
                                    format!("Exported to {}", pack_dir.display()),
                                    false,
                                );
                            }
                            Err(err) => self.set_status(err, true),
                        }
                    }
                }
            });
            if let Some(pack) = &self.last_exported_pack {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("Last pack: {}", pack.display()))
                            .size(11.5)
                            .color(GREEN),
                    );
                    if ui.small_button("Open Folder").clicked() {
                        Self::open_in_explorer(pack);
                    }
                });
            }
        });

        ui.add_space(12.0);

        card_frame(ui, Some("Live Server Logs"), |ui| {
            ui.horizontal(|ui| {
                if ui.small_button("Clear Logs").clicked() {
                    self.runner.clear_logs();
                }
                if ui.small_button("Save Configs").clicked() {
                    self.generate_configs_now();
                }
                if ui.small_button("Open Server Folder").clicked() {
                    Self::open_in_explorer(&self.effective_server_dir());
                }
            });
            ui.add_space(6.0);
            egui::Frame::NONE
                .fill(BG_RECESSED)
                .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                .corner_radius(8.0)
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("live_logs_scroll")
                        .max_height(260.0)
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            if let Ok(logs) = self.runner.logs.lock() {
                                if logs.is_empty() {
                                    ui.label(
                                        egui::RichText::new("No logs yet. Click 'Start Server'.")
                                            .monospace()
                                            .size(11.5)
                                            .color(TEXT_MUTED),
                                    );
                                }
                                for entry in logs.iter() {
                                    let col = match entry.level {
                                        LogLevel::Error => RED,
                                        LogLevel::Warn => AMBER,
                                        LogLevel::System => ACCENT,
                                        LogLevel::Info => TEXT_SECONDARY,
                                    };
                                    ui.label(
                                        egui::RichText::new(&entry.text)
                                            .monospace()
                                            .size(11.5)
                                            .color(col),
                                    );
                                }
                            }
                        });
                });

            ui.add_space(10.0);
            egui::CollapsingHeader::new(
                egui::RichText::new("Preview generated config files")
                    .size(12.5)
                    .color(TEXT_SECONDARY),
            )
            .show(ui, |ui| {
                let generated = generate_all_configs_with_cars(&self.profile, &self.cars);
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(
                        &mut self.preview_tab,
                        ConfigPreviewTab::ExtraYml,
                        "extra_cfg.yml",
                    );
                    ui.selectable_value(
                        &mut self.preview_tab,
                        ConfigPreviewTab::ServerCfg,
                        "server_cfg.ini",
                    );
                    ui.selectable_value(
                        &mut self.preview_tab,
                        ConfigPreviewTab::EntryList,
                        format!(
                            "entry_list.ini ({}/{})",
                            generated.active_player_slots, generated.active_ai_slots
                        ),
                    );
                    ui.selectable_value(
                        &mut self.preview_tab,
                        ConfigPreviewTab::CspExtra,
                        "csp_extra_options.ini",
                    );
                    ui.selectable_value(
                        &mut self.preview_tab,
                        ConfigPreviewTab::RacersJson,
                        "StreetRacers settings.json",
                    );
                    ui.selectable_value(
                        &mut self.preview_tab,
                        ConfigPreviewTab::FriendsReadme,
                        "README",
                    );
                });
                let mut preview_text = match self.preview_tab {
                    ConfigPreviewTab::ServerCfg => generated.server_cfg_ini,
                    ConfigPreviewTab::EntryList => generated.entry_list_ini,
                    ConfigPreviewTab::ExtraYml => generated.extra_cfg_yml,
                    ConfigPreviewTab::CspExtra => generated.csp_extra_options_ini,
                    ConfigPreviewTab::RacersJson => generated.street_racers_settings_json,
                    ConfigPreviewTab::FriendsReadme => generated.friends_readme_txt,
                };
                egui::ScrollArea::vertical()
                    .id_salt("cfg_preview_scroll")
                    .max_height(220.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut preview_text)
                                .font(egui::TextStyle::Monospace)
                                .desired_width(f32::INFINITY)
                                .interactive(false),
                        );
                    });
            });
        });
    }

    // -----------------------------------------------------------------------
    // Tab 5: Settings (Google Antigravity clean row-list card)
    // -----------------------------------------------------------------------
    fn draw_settings_tab(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            page_header(
                ui,
                "Settings",
                "Paths, server ports, profiles, and advanced CSP options.",
            );

            self.draw_update_banner(ui);
            self.draw_active_download_strip(ui);

            card_frame(ui, Some("Paths & Runtime"), |ui| {
                settings_row(ui, "Assetto Corsa Folder", |ui| {
                    if ui.add(secondary_button("Browse...", 26.0)).clicked() {
                        if let Some(d) = rfd::FileDialog::new().pick_folder() {
                            self.profile.ac_root_dir = d.to_string_lossy().to_string();
                            self.rescan_ac_content();
                        }
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut self.profile.ac_root_dir)
                            .desired_width(360.0),
                    );
                });
                row_divider(ui);
                settings_row(ui, "Server Folder", |ui| {
                    if ui.add(secondary_button("Download AssettoServer", 26.0)).clicked() {
                        let dst = self.effective_server_dir();
                        start_download_assetto_server(dst, self.download_state.clone());
                    }
                    if ui.add(secondary_button("Browse...", 26.0)).clicked() {
                        if let Some(d) = rfd::FileDialog::new().pick_folder() {
                            self.profile.server_dir = d.to_string_lossy().to_string();
                        }
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut self.profile.server_dir)
                            .desired_width(240.0),
                    );
                });
                row_divider(ui);
                settings_row(ui, ".NET 8 Runtime", |ui| {
                    if let Some(ver) = &self.dotnet_info {
                        status_pill(ui, ver, GREEN, GREEN_SOFT);
                    } else {
                        if ui.add(primary_button("Install .NET 8", ACCENT, egui::vec2(120.0, 26.0))).clicked() {
                            start_install_dotnet8(self.download_state.clone());
                        }
                        status_pill(ui, "Missing", AMBER, AMBER_SOFT);
                    }
                });
                row_divider(ui);
                settings_row(ui, "Sync Before Start", |ui| {
                    ui.checkbox(
                        &mut self.auto_sync_before_start,
                        "Copy track AI & car data.acd automatically",
                    );
                });
            });

            ui.add_space(12.0);
            self.draw_updates_card(ui);

            ui.add_space(12.0);
            self.draw_recommended_for_pc_card(ui);

            ui.add_space(12.0);

            card_frame(ui, Some("Server Identity & Ports"), |ui| {
                settings_row(ui, "Server Name", |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.profile.server_name)
                            .desired_width(280.0),
                    );
                });
                row_divider(ui);
                settings_row(ui, "Join Password", |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.profile.password)
                            .hint_text("Optional")
                            .desired_width(200.0),
                    );
                });
                row_divider(ui);
                settings_row(ui, "Admin Password", |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.profile.admin_password)
                            .desired_width(200.0),
                    );
                });
                row_divider(ui);
                settings_row(ui, "Max Players", |ui| {
                    ui.add(egui::DragValue::new(&mut self.profile.max_clients).range(1..=64));
                });
                row_divider(ui);
                settings_row(ui, "UDP / TCP / HTTP", |ui| {
                    ui.add(egui::DragValue::new(&mut self.profile.http_port).range(1024..=65535));
                    ui.label("/");
                    ui.add(egui::DragValue::new(&mut self.profile.tcp_port).range(1024..=65535));
                    ui.label("/");
                    ui.add(egui::DragValue::new(&mut self.profile.udp_port).range(1024..=65535));
                });
                row_divider(ui);
                settings_row(ui, "Engine", |ui| {
                    if ui
                        .add(pill_toggle(
                            "AssettoServer",
                            self.profile.engine == ServerEngine::AssettoServer,
                            26.0,
                        ))
                        .clicked()
                    {
                        self.profile.engine = ServerEngine::AssettoServer;
                    }
                    if ui
                        .add(pill_toggle(
                            "Kunos acServer",
                            self.profile.engine == ServerEngine::KunosAcServer,
                            26.0,
                        ))
                        .clicked()
                    {
                        self.profile.engine = ServerEngine::KunosAcServer;
                    }
                });
            });

            ui.add_space(12.0);

            card_frame(ui, Some("Saved Profiles"), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.profile.profile_name)
                            .desired_width(220.0),
                    );
                    if ui.add(secondary_button("Save Profile", 28.0)).clicked() {
                        match save_named_profile(&self.profile) {
                            Ok(_) => {
                                self.saved_profiles = list_saved_profiles();
                                self.set_status("Profile saved.", false);
                            }
                            Err(e) => self.set_status(e, true),
                        }
                    }
                });
                if !self.saved_profiles.is_empty() {
                    ui.add_space(8.0);
                    let list = self.saved_profiles.clone();
                    for (name, path) in list {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(&name).color(TEXT_PRIMARY));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("Delete").clicked() {
                                    let _ = delete_profile(&path);
                                    self.saved_profiles = list_saved_profiles();
                                }
                                if ui.small_button("Load").clicked() {
                                    if let Ok(loaded) = load_profile_from_path(&path) {
                                        self.profile = loaded;
                                        self.rescan_ac_content();
                                    }
                                }
                            });
                        });
                        row_divider_tight(ui);
                    }
                }
            });

            ui.add_space(12.0);

            card_frame(ui, None, |ui| {
                egui::CollapsingHeader::new(
                    egui::RichText::new("Advanced CSP Rules & Weather")
                        .size(13.0)
                        .color(TEXT_SECONDARY),
                )
                .show(ui, |ui| {
                    ui.add_space(6.0);
                    ui.columns(2, |cols| {
                        cols[0].checkbox(
                            &mut self.profile.photo_friends.enable_photo_mode,
                            "Enable Photo Mode",
                        );
                        cols[0].checkbox(
                            &mut self.profile.photo_friends.allow_free_camera,
                            "Allow F7 Free Camera",
                        );
                        cols[0].checkbox(
                            &mut self.profile.photo_friends.allow_wrong_way,
                            "Allow Wrong Way",
                        );
                        cols[0].checkbox(
                            &mut self.profile.photo_friends.disable_damage_for_photos,
                            "Force 0% Damage",
                        );
                        cols[0].checkbox(
                            &mut self.profile.photo_friends.nohesi_soft_collisions,
                            "Soft Collisions (No Hesi)",
                        );
                        cols[0].checkbox(
                            &mut self.profile.photo_friends.show_overtake_hud,
                            "Show Overtake HUD Banner",
                        );

                        cols[1].checkbox(
                            &mut self.profile.photo_friends.enable_teleport_to_players,
                            "Allow Player Teleport",
                        );
                        cols[1].checkbox(
                            &mut self.profile.photo_friends.force_headlights,
                            "Force Headlights",
                        );
                        cols[1].checkbox(
                            &mut self.profile.photo_friends.allow_car_collisions,
                            "Pit Collisions",
                        );
                        cols[1].checkbox(
                            &mut self.profile.photo_friends.disable_rain_physics,
                            "Dry Grip in Rain",
                        );
                        cols[1].checkbox(
                            &mut self.profile.photo_friends.allow_color_change_everywhere,
                            "Color Change Everywhere",
                        );
                        cols[1]
                            .checkbox(
                                &mut self.profile.photo_friends.force_csp_track_prefix,
                                "Force Legacy CSP Track Prefix",
                            )
                            .on_hover_text(
                                "Disabled by default for CSP v0.3+ compatibility. Enabling injects csp/.../../E/../ which can trigger surfaces.ini/models.ini checksum errors.",
                            );
                    });

                    ui.add_space(10.0);
                    ui.columns(2, |cols| {
                        egui::Grid::new("adv_weather_grid")
                            .num_columns(2)
                            .spacing([10.0, 6.0])
                            .show(&mut cols[0], |ui| {
                                ui.label("Sun angle:");
                                ui.add(egui::Slider::new(
                                    &mut self.profile.weather.sun_angle,
                                    -80..=80,
                                ));
                                ui.end_row();
                                ui.label("Time multiplier:");
                                ui.add(
                                    egui::Slider::new(
                                        &mut self.profile.weather.time_of_day_mult,
                                        0.0..=10.0,
                                    )
                                    .suffix("x"),
                                );
                                ui.end_row();
                                ui.label("Rain (RainFX):");
                                ui.add(egui::Slider::new(
                                    &mut self.profile.weather.csp_rain_intensity,
                                    0.0..=1.0,
                                ));
                                ui.end_row();
                                ui.label("Wetness:");
                                ui.add(egui::Slider::new(
                                    &mut self.profile.weather.csp_wetness,
                                    0.0..=1.0,
                                ));
                                ui.end_row();
                            });

                        egui::Grid::new("adv_rules_grid")
                            .num_columns(2)
                            .spacing([10.0, 6.0])
                            .show(&mut cols[1], |ui| {
                                ui.label("Damage %:");
                                ui.add(
                                    egui::DragValue::new(&mut self.profile.damage_multiplier)
                                        .range(0..=100),
                                );
                                ui.end_row();
                                ui.label("Fuel / Tyre wear %:");
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::DragValue::new(&mut self.profile.fuel_rate)
                                            .range(0..=200),
                                    );
                                    ui.add(
                                        egui::DragValue::new(&mut self.profile.tyre_wear_rate)
                                            .range(0..=200),
                                    );
                                });
                                ui.end_row();
                                ui.label("Min CSP version:");
                                ui.add(
                                    egui::DragValue::new(
                                        &mut self.profile.photo_friends.csp_min_version,
                                    )
                                    .range(0..=9999),
                                );
                                ui.end_row();
                                ui.label("Ambient / Road temp:");
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::DragValue::new(
                                            &mut self.profile.weather.base_temp_ambient,
                                        )
                                        .suffix(" C"),
                                    );
                                    ui.add(
                                        egui::DragValue::new(
                                            &mut self.profile.weather.base_temp_road,
                                        )
                                        .suffix(" C"),
                                    );
                                });
                                ui.end_row();
                            });
                    });

                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label("Server description:");
                        ui.add(
                            egui::TextEdit::singleline(
                                &mut self.profile.photo_friends.welcome_message,
                            )
                            .desired_width(420.0),
                        );
                    });

                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new("Links:").color(TEXT_MUTED).size(12.0));
                        if ui.small_button("AssettoServer").clicked() {
                            Self::open_uri("https://github.com/compujuckel/AssettoServer/releases");
                        }
                        if ui.small_button("Shutoko").clicked() {
                            Self::open_uri("https://shutokorevivalproject.com/");
                        }
                        if ui.small_button("OverTake Mods").clicked() {
                            Self::open_uri(
                                "https://www.overtake.gg/downloads/categories/assetto-corsa.1/",
                            );
                        }
                        if ui.small_button("Docs").clicked() {
                            Self::open_uri("https://assettoserver.org/docs/the-basics/");
                        }
                    });
                });
            });
        });
    }

    fn draw_drag_drop_overlay(&self, ctx: &egui::Context) {
        let hovered_count = ctx.input(|i| i.raw.hovered_files.len());
        if hovered_count == 0 {
            return;
        }
        let screen = ctx.screen_rect();
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("drag_drop_overlay"),
        ));
        painter.rect_filled(
            screen,
            0.0,
            egui::Color32::from_rgba_unmultiplied(7, 7, 8, 228),
        );
        painter.rect_stroke(
            screen.shrink(28.0),
            16.0,
            egui::Stroke::new(2.0_f32, ACCENT),
            egui::StrokeKind::Inside,
        );
        painter.text(
            screen.center() - egui::vec2(0.0, 14.0),
            egui::Align2::CENTER_CENTER,
            format!("Drop to install ({})", hovered_count),
            egui::FontId::proportional(24.0),
            TEXT_PRIMARY,
        );
        painter.text(
            screen.center() + egui::vec2(0.0, 20.0),
            egui::Align2::CENTER_CENTER,
            "Cars  |  Tracks  |  AI Traffic Splines  |  AssettoServer",
            egui::FontId::proportional(13.5),
            TEXT_SECONDARY,
        );
    }
}

impl eframe::App for AcLauncherApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_background_startup();
        self.poll_updates(ctx);
        self.poll_downloads();

        let dropped_paths: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if !dropped_paths.is_empty() {
            self.install_paths_like_cm(dropped_paths);
            self.active_tab = ActiveTab::CarsAndMods;
        }

        let dl_active = self
            .download_state
            .lock()
            .map(|g| g.active)
            .unwrap_or(false);
        if self.runner.is_running() || dl_active {
            ctx.request_repaint_after(std::time::Duration::from_millis(150));
        }

        self.draw_sidebar(ctx);

        if let Some((msg, is_err)) = self.status_banner.clone() {
            egui::TopBottomPanel::bottom("toast_bar")
                .exact_height(34.0)
                .frame(
                    egui::Frame::NONE
                        .fill(if is_err { RED_SOFT } else { BG_SIDEBAR })
                        .stroke(egui::Stroke::new(
                            1.0_f32,
                            if is_err { RED_BTN } else { BORDER_SUBTLE },
                        ))
                        .inner_margin(egui::Margin::symmetric(18, 6)),
                )
                .show(ctx, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.label(
                            egui::RichText::new(msg)
                                .size(12.0)
                                .color(if is_err { TEXT_PRIMARY } else { TEXT_SECONDARY }),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("x").size(13.0).color(TEXT_SECONDARY),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                self.status_banner = None;
                            }
                        });
                    });
                });
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(BG_CANVAS)
                    .inner_margin(egui::Margin::symmetric(28, 22)),
            )
            .show(ctx, |ui| match self.active_tab {
                ActiveTab::Launch => self.draw_launch_tab(ui),
                ActiveTab::CarsAndMods => self.draw_cars_and_mods_tab(ui),
                ActiveTab::MapsAndTraffic => self.draw_maps_and_traffic_tab(ui),
                ActiveTab::FriendsAndLogs => self.draw_friends_and_logs_tab(ui),
                ActiveTab::Settings => self.draw_settings_tab(ui),
            });

        self.draw_drag_drop_overlay(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let _ = save_last_profile(&self.profile);
        self.script_server.stop();
        self.runner.stop();
    }
}

// ---------------------------------------------------------------------------
// Crisp Antigravity Design Primitives (no missing emojis / broken glyphs)
// ---------------------------------------------------------------------------
fn paint_dot(ui: &mut egui::Ui, radius: f32, color: egui::Color32) {
    let size = egui::vec2(radius * 2.5, radius * 2.5);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), radius, color);
}

fn page_header(ui: &mut egui::Ui, title: &str, subtitle: &str) {
    ui.label(
        egui::RichText::new(title)
            .size(22.0)
            .strong()
            .color(TEXT_PRIMARY),
    );
    ui.add_space(2.0);
    ui.label(
        egui::RichText::new(subtitle)
            .size(12.5)
            .color(TEXT_SECONDARY),
    );
    ui.add_space(10.0);
    subtle_divider(ui);
    ui.add_space(14.0);
}

fn card_frame(ui: &mut egui::Ui, title: Option<&str>, add_contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::NONE
        .fill(BG_CARD)
        .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(12.0)
        .inner_margin(egui::Margin::symmetric(18, 16))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            if let Some(t) = title {
                ui.label(
                    egui::RichText::new(t)
                        .size(13.5)
                        .strong()
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(10.0);
            }
            add_contents(ui);
        });
}

fn settings_row(ui: &mut egui::Ui, label: &str, add_right: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(32.0);
        ui.label(
            egui::RichText::new(label)
                .size(13.5)
                .strong()
                .color(TEXT_PRIMARY),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            add_right(ui);
        });
    });
}

fn row_divider(ui: &mut egui::Ui) {
    ui.add_space(8.0);
    let rect = ui.allocate_space(egui::vec2(ui.available_width(), 1.0)).1;
    ui.painter().rect_filled(rect, 0.0, BORDER_SUBTLE);
    ui.add_space(8.0);
}

fn row_divider_tight(ui: &mut egui::Ui) {
    let rect = ui.allocate_space(egui::vec2(ui.available_width(), 1.0)).1;
    ui.painter()
        .rect_filled(rect, 0.0, egui::Color32::from_rgb(26, 26, 30));
}

fn subtle_divider(ui: &mut egui::Ui) {
    let rect = ui.allocate_space(egui::vec2(ui.available_width(), 1.0)).1;
    ui.painter().rect_filled(rect, 0.0, BORDER_SUBTLE);
}

fn tinted_banner(
    ui: &mut egui::Ui,
    fill: egui::Color32,
    border: egui::Color32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    egui::Frame::NONE
        .fill(fill)
        .stroke(egui::Stroke::new(1.0_f32, border))
        .corner_radius(10.0)
        .inner_margin(egui::Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add_contents(ui);
        });
}

fn status_pill(ui: &mut egui::Ui, text: &str, fg: egui::Color32, bg: egui::Color32) {
    egui::Frame::NONE
        .fill(bg)
        .stroke(egui::Stroke::new(1.0_f32, fg))
        .corner_radius(10.0)
        .inner_margin(egui::Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(11.0).strong().color(fg));
        });
}

#[derive(Debug, Clone, Copy)]
enum SidebarActionIcon {
    Play,
    Stop,
    Join,
    Update,
}

fn sidebar_icon_item(
    ui: &mut egui::Ui,
    tab: ActiveTab,
    tooltip: &str,
    selected: bool,
    show_badge: bool,
) -> egui::Response {
    let desired = egui::vec2(40.0, 36.0);
    let (rect, response) = ui.allocate_exact_size(desired, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let fill = if selected {
            ACCENT_SOFT
        } else if response.hovered() {
            BG_CONTROL
        } else {
            egui::Color32::TRANSPARENT
        };
        p.rect_filled(rect, 9.0, fill);
        if selected {
            let bar = egui::Rect::from_min_size(
                egui::pos2(rect.left() - 6.0, rect.top() + 8.0),
                egui::vec2(3.0, rect.height() - 16.0),
            );
            p.rect_filled(bar, 2.0, ACCENT);
        }
        let col = if selected || response.hovered() {
            TEXT_PRIMARY
        } else {
            TEXT_SECONDARY
        };
        draw_tab_vector_icon(p, tab, rect.center(), col);
        if show_badge {
            p.circle_filled(egui::pos2(rect.right() - 5.0, rect.top() + 6.0), 3.5, ACCENT);
        }
    }
    response.on_hover_text(tooltip)
}

fn draw_tab_vector_icon(p: &egui::Painter, tab: ActiveTab, c: egui::Pos2, col: egui::Color32) {
    let stroke = egui::Stroke::new(1.65_f32, col);
    match tab {
        ActiveTab::Launch => {
            // Crisp play / launch chevron triangle
            let pts = vec![
                egui::pos2(c.x - 5.0, c.y - 6.5),
                egui::pos2(c.x + 6.5, c.y),
                egui::pos2(c.x - 5.0, c.y + 6.5),
            ];
            p.add(egui::Shape::convex_polygon(pts, col, egui::Stroke::NONE));
        }
        ActiveTab::CarsAndMods => {
            // Minimal side-profile car silhouette
            let roof = vec![
                egui::pos2(c.x - 5.5, c.y - 0.5),
                egui::pos2(c.x - 3.0, c.y - 4.8),
                egui::pos2(c.x + 3.2, c.y - 4.8),
                egui::pos2(c.x + 6.0, c.y - 0.5),
            ];
            p.add(egui::Shape::line(roof, stroke));
            let body = egui::Rect::from_center_size(
                egui::pos2(c.x, c.y + 1.5),
                egui::vec2(16.0, 4.8),
            );
            p.rect_stroke(body, 1.5, stroke, egui::StrokeKind::Middle);
            p.circle_filled(egui::pos2(c.x - 4.5, c.y + 5.2), 2.0, col);
            p.circle_filled(egui::pos2(c.x + 4.5, c.y + 5.2), 2.0, col);
        }
        ActiveTab::MapsAndTraffic => {
            // Highway lanes icon (two outer road lines + dashed centerline)
            p.line_segment(
                [egui::pos2(c.x - 7.5, c.y + 6.5), egui::pos2(c.x - 3.0, c.y - 6.5)],
                stroke,
            );
            p.line_segment(
                [egui::pos2(c.x + 7.5, c.y + 6.5), egui::pos2(c.x + 3.0, c.y - 6.5)],
                stroke,
            );
            p.line_segment(
                [egui::pos2(c.x, c.y + 6.2), egui::pos2(c.x, c.y + 2.2)],
                stroke,
            );
            p.line_segment(
                [egui::pos2(c.x, c.y - 1.5), egui::pos2(c.x, c.y - 5.8)],
                stroke,
            );
        }
        ActiveTab::FriendsAndLogs => {
            // Two minimalist user silhouettes
            p.circle_stroke(egui::pos2(c.x - 2.6, c.y - 3.4), 3.0, stroke);
            let arc1 = egui::Rect::from_center_size(
                egui::pos2(c.x - 2.6, c.y + 5.6),
                egui::vec2(9.0, 6.2),
            );
            p.line_segment(
                [egui::pos2(arc1.left(), arc1.center().y), egui::pos2(arc1.left() + 1.5, arc1.top())],
                stroke,
            );
            p.line_segment(
                [egui::pos2(arc1.left() + 1.5, arc1.top()), egui::pos2(arc1.right() - 1.5, arc1.top())],
                stroke,
            );
            p.line_segment(
                [egui::pos2(arc1.right() - 1.5, arc1.top()), egui::pos2(arc1.right(), arc1.center().y)],
                stroke,
            );
            p.circle_stroke(egui::pos2(c.x + 4.8, c.y - 2.6), 2.1, egui::Stroke::new(1.4_f32, col));
            p.line_segment(
                [egui::pos2(c.x + 3.4, c.y + 2.2), egui::pos2(c.x + 7.5, c.y + 4.8)],
                egui::Stroke::new(1.4_f32, col),
            );
        }
        ActiveTab::Settings => {
            // Minimalist gear icon (8 teeth + ring)
            for i in 0..8 {
                let a = (i as f32) * std::f32::consts::FRAC_PI_4;
                let dir = egui::vec2(a.cos(), a.sin());
                p.line_segment([c + dir * 5.0, c + dir * 7.8], egui::Stroke::new(2.2_f32, col));
            }
            p.circle_stroke(c, 5.2, egui::Stroke::new(1.8_f32, col));
            p.circle_filled(c, 1.9, col);
        }
    }
}

fn sidebar_action_icon(
    ui: &mut egui::Ui,
    icon: SidebarActionIcon,
    bg: egui::Color32,
    tooltip: &str,
    size: egui::Vec2,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let fill = if response.hovered() {
            egui::Color32::from_rgb(
                bg.r().saturating_add(18),
                bg.g().saturating_add(18),
                bg.b().saturating_add(18),
            )
        } else {
            bg
        };
        p.rect_filled(rect, 9.0, fill);
        let c = rect.center();
        let fg = egui::Color32::WHITE;
        match icon {
            SidebarActionIcon::Play => {
                let pts = vec![
                    egui::pos2(c.x - 4.0, c.y - 5.5),
                    egui::pos2(c.x + 5.5, c.y),
                    egui::pos2(c.x - 4.0, c.y + 5.5),
                ];
                p.add(egui::Shape::convex_polygon(pts, fg, egui::Stroke::NONE));
            }
            SidebarActionIcon::Stop => {
                let sq = egui::Rect::from_center_size(c, egui::vec2(10.5, 10.5));
                p.rect_filled(sq, 2.0, fg);
            }
            SidebarActionIcon::Join => {
                let st = egui::Stroke::new(1.7_f32, fg);
                p.line_segment([egui::pos2(c.x - 6.0, c.y), egui::pos2(c.x + 3.0, c.y)], st);
                p.line_segment([egui::pos2(c.x - 0.5, c.y - 4.0), egui::pos2(c.x + 3.5, c.y)], st);
                p.line_segment([egui::pos2(c.x - 0.5, c.y + 4.0), egui::pos2(c.x + 3.5, c.y)], st);
                p.line_segment([egui::pos2(c.x + 6.5, c.y - 5.0), egui::pos2(c.x + 6.5, c.y + 5.0)], st);
            }
            SidebarActionIcon::Update => {
                let st = egui::Stroke::new(1.8_f32, fg);
                p.line_segment([egui::pos2(c.x, c.y + 5.0), egui::pos2(c.x, c.y - 4.5)], st);
                p.line_segment([egui::pos2(c.x - 4.2, c.y - 0.5), egui::pos2(c.x, c.y - 4.8)], st);
                p.line_segment([egui::pos2(c.x + 4.2, c.y - 0.5), egui::pos2(c.x, c.y - 4.8)], st);
            }
        }
    }
    response.on_hover_text(tooltip)
}

fn primary_button(text: &str, fill: egui::Color32, min_size: egui::Vec2) -> egui::Button<'_> {
    egui::Button::new(
        egui::RichText::new(text)
            .size(13.0)
            .strong()
            .color(egui::Color32::WHITE),
    )
    .fill(fill)
    .stroke(egui::Stroke::NONE)
    .corner_radius(8.0)
    .min_size(min_size)
}

fn secondary_button(text: &str, height: f32) -> egui::Button<'_> {
    egui::Button::new(egui::RichText::new(text).size(12.5).color(TEXT_PRIMARY))
        .fill(BG_CONTROL)
        .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(8.0)
        .min_size(egui::vec2(0.0, height))
}

fn pill_toggle(text: &str, selected: bool, height: f32) -> egui::Button<'_> {
    let fill = if selected { ACCENT_SOFT } else { BG_CONTROL };
    let border = if selected { ACCENT } else { BORDER_SUBTLE };
    let fg = if selected { TEXT_PRIMARY } else { TEXT_SECONDARY };
    egui::Button::new(egui::RichText::new(text).size(12.0).color(fg))
        .fill(fill)
        .stroke(egui::Stroke::new(1.0_f32, border))
        .corner_radius(14.0)
        .min_size(egui::vec2(0.0, height))
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(3)).collect();
        out.push_str("...");
        out
    }
}

fn configure_fonts_and_style(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    // Load clean system Segoe UI + Consolas with zero missing emoji glyphs
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts.font_data.insert(
            "segoe_ui".to_owned(),
            egui::FontData::from_owned(bytes).into(),
        );
        if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
            fam.insert(0, "segoe_ui".to_owned());
        }
    }
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\consola.ttf") {
        fonts.font_data.insert(
            "consolas".to_owned(),
            egui::FontData::from_owned(bytes).into(),
        );
        if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
            fam.insert(0, "consolas".to_owned());
        }
    }
    ctx.set_fonts(fonts);

    let mut style = (*ctx.style()).clone();
    style.text_styles.insert(
        egui::TextStyle::Heading,
        egui::FontId::new(20.0, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Body,
        egui::FontId::new(13.0, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        egui::FontId::new(12.5, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Small,
        egui::FontId::new(11.0, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Monospace,
        egui::FontId::new(11.5, egui::FontFamily::Monospace),
    );

    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(12.0, 5.0);
    style.spacing.interact_size.y = 26.0;
    style.spacing.combo_height = 300.0;

    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = BG_CARD;
    visuals.panel_fill = BG_CANVAS;
    visuals.extreme_bg_color = BG_RECESSED;
    visuals.faint_bg_color = BG_CONTROL;
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.selection.bg_fill = ACCENT;
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, TEXT_PRIMARY);

    visuals.widgets.noninteractive.bg_fill = BG_CARD;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0_f32, TEXT_PRIMARY);

    visuals.widgets.inactive.bg_fill = BG_CONTROL;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = 8.0.into();

    visuals.widgets.hovered.bg_fill = BG_CONTROL_HOVER;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.hovered.corner_radius = 8.0.into();

    visuals.widgets.active.bg_fill = ACCENT;
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::WHITE);
    visuals.widgets.active.corner_radius = 8.0.into();

    visuals.widgets.open.bg_fill = BG_CONTROL_HOVER;
    visuals.widgets.open.bg_stroke = egui::Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.open.fg_stroke = egui::Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.open.corner_radius = 8.0.into();

    style.visuals = visuals;
    ctx.set_style(style);
}
