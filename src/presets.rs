use crate::models::{ServerProfile, TrafficConfig, WeatherConfig};
use crate::traffic_packs::TrafficPackKind;
use std::fs;
use std::path::PathBuf;

#[derive(Clone)]
pub struct TrafficPreset {
    #[allow(dead_code)]
    pub id: &'static str,
    pub title: &'static str,
    pub badge: &'static str,
    pub description: &'static str,
    pub recommended_send_hz: u32,
    pub config: TrafficConfig,
}

pub fn builtin_traffic_presets() -> Vec<TrafficPreset> {
    vec![
        TrafficPreset {
            id: "shutoko_exclusive",
            title: "Shutoko Traffic + Street Racers (SRP)",
            badge: "SRP Pack Only",
            description: "Requires installed SRP Traffic Pack. Every car spawns with a different skin/color (/ABAH), trucks & buses are rare in right lanes, and weaving street racers (solo or crew of 3-5) stay near you and respawn behind.",
            recommended_send_hz: 16,
            config: TrafficConfig {
                enabled: true,
                preset_name: "Shutoko Traffic + Street Racers (SRP)".into(),
                target_traffic_count: 1500,
                ai_per_player_active: 75,
                max_active_ai_slots: 180,
                min_spawn_distance_m: 95,
                max_spawn_distance_m: 340,
                despawn_distance_m: 440,
                player_radius_m: 280,
                max_speed_kph: 112,
                right_lane_offset_kph: -28,
                lane_width_m: 3.3,
                min_safety_distance_m: 15,
                max_safety_distance_m: 32,
                smoothness: 0.70,
                overtake_chance: 0.25,
                two_way_traffic: false,
                name_prefix: "SRP".into(),
                low_cpu_streaming_mode: true,
                disable_ai_collisions: true,
                hide_ai_from_leaderboard: true,
                ai_update_hz: 16,
                auto_multilane_shashki: true,
                selected_pack: TrafficPackKind::ShutokoTrafficOnly,
                randomize_ai_colors: true,
                max_speed_variation_pct: 0.45,
                rare_heavy_vehicles: true,
                street_racers_enabled: true,
                street_racer_interval: 175,
                street_racer_pack_min: 3,
                street_racer_pack_max: 5,
                police_enabled: false,
                police_count: 2,
                phantoms_enabled: false,
                phantom_count: 2,
                police_car_ids: Vec::new(),
                phantom_car_ids: Vec::new(),
                shutoko_only_strict: true,
                variation_seed: 42,
            },
        },
        TrafficPreset {
            id: "shashki_pro",
            title: "No Hesi PRO (1500 • Low-AI)",
            badge: "No Hesi",
            description: "Signature No Hesi flow: 70 active cars around you, 14-30 m gaps, 108 km/h left / 88 km/h right lane, zero traffic jams, Low-AI high FPS.",
            recommended_send_hz: 16,
            config: TrafficConfig {
                enabled: true,
                preset_name: "No Hesi PRO (1500 • Low-AI)".into(),
                target_traffic_count: 1500,
                ai_per_player_active: 70,
                max_active_ai_slots: 120,
                min_spawn_distance_m: 95,
                max_spawn_distance_m: 340,
                despawn_distance_m: 440,
                player_radius_m: 280,
                max_speed_kph: 108,
                right_lane_offset_kph: -20,
                lane_width_m: 3.3,
                min_safety_distance_m: 14,
                max_safety_distance_m: 30,
                smoothness: 0.70,
                overtake_chance: 0.22,
                two_way_traffic: false,
                name_prefix: "AI".into(),
                low_cpu_streaming_mode: true,
                disable_ai_collisions: true,
                hide_ai_from_leaderboard: true,
                ai_update_hz: 16,
                auto_multilane_shashki: true,
                selected_pack: TrafficPackKind::AutoForMap,
                randomize_ai_colors: true,
                max_speed_variation_pct: 0.25,
                rare_heavy_vehicles: false,
                street_racers_enabled: false,
                street_racer_interval: 175,
                street_racer_pack_min: 3,
                street_racer_pack_max: 5,
                police_enabled: false,
                police_count: 2,
                phantoms_enabled: false,
                phantom_count: 2,
                police_car_ids: Vec::new(),
                phantom_car_ids: Vec::new(),
                shutoko_only_strict: false,
                variation_seed: 1,
            },
        },
        TrafficPreset {
            id: "ultra_3000_zerolag",
            title: "No Hesi Heavy 3000 (Max • Low-AI)",
            badge: "3000 Zero-Lag",
            description: "Ultra-dense No Hesi Heavy traffic: 3000 virtual pool with 85 active cars around you, 12-26 m gaps, 15 Hz, Low-AI with zero lag.",
            recommended_send_hz: 15,
            config: TrafficConfig {
                enabled: true,
                preset_name: "No Hesi Heavy 3000 (Max • Low-AI)".into(),
                target_traffic_count: 3000,
                ai_per_player_active: 85,
                max_active_ai_slots: 140,
                min_spawn_distance_m: 90,
                max_spawn_distance_m: 320,
                despawn_distance_m: 420,
                player_radius_m: 260,
                max_speed_kph: 105,
                right_lane_offset_kph: -22,
                lane_width_m: 3.25,
                min_safety_distance_m: 12,
                max_safety_distance_m: 26,
                smoothness: 0.65,
                overtake_chance: 0.20,
                two_way_traffic: false,
                name_prefix: "AI".into(),
                low_cpu_streaming_mode: true,
                disable_ai_collisions: true,
                hide_ai_from_leaderboard: true,
                ai_update_hz: 15,
                auto_multilane_shashki: true,
                selected_pack: TrafficPackKind::AutoForMap,
                randomize_ai_colors: true,
                max_speed_variation_pct: 0.28,
                rare_heavy_vehicles: false,
                street_racers_enabled: false,
                street_racer_interval: 175,
                street_racer_pack_min: 3,
                street_racer_pack_max: 5,
                police_enabled: false,
                police_count: 2,
                phantoms_enabled: false,
                phantom_count: 2,
                police_car_ids: Vec::new(),
                phantom_car_ids: Vec::new(),
                shutoko_only_strict: false,
                variation_seed: 2,
            },
        },
        TrafficPreset {
            id: "shutoko_highway",
            title: "Highway / Shutoko (400 • Low-AI)",
            badge: "Balanced Flow",
            description: "Classic SRP / Wangan highway flow: 45 active cars nearby, 110 km/h cruise, generous passing gaps.",
            recommended_send_hz: 18,
            config: TrafficConfig {
                enabled: true,
                preset_name: "Highway / Shutoko (400 • Low-AI)".into(),
                target_traffic_count: 400,
                ai_per_player_active: 45,
                max_active_ai_slots: 85,
                min_spawn_distance_m: 120,
                max_spawn_distance_m: 400,
                despawn_distance_m: 500,
                player_radius_m: 300,
                max_speed_kph: 110,
                right_lane_offset_kph: -16,
                lane_width_m: 3.4,
                min_safety_distance_m: 19,
                max_safety_distance_m: 42,
                smoothness: 0.75,
                overtake_chance: 0.15,
                two_way_traffic: false,
                name_prefix: "AI".into(),
                low_cpu_streaming_mode: true,
                disable_ai_collisions: true,
                hide_ai_from_leaderboard: true,
                ai_update_hz: 16,
                auto_multilane_shashki: true,
                selected_pack: TrafficPackKind::AutoForMap,
                randomize_ai_colors: true,
                max_speed_variation_pct: 0.25,
                rare_heavy_vehicles: false,
                street_racers_enabled: false,
                street_racer_interval: 175,
                street_racer_pack_min: 3,
                street_racer_pack_max: 5,
                police_enabled: false,
                police_count: 2,
                phantoms_enabled: false,
                phantom_count: 2,
                police_car_ids: Vec::new(),
                phantom_car_ids: Vec::new(),
                shutoko_only_strict: false,
                variation_seed: 3,
            },
        },
        TrafficPreset {
            id: "calm_city",
            title: "Light City (80 • Low-Spec PC)",
            badge: "High FPS",
            description: "Minimal CPU & RAM load for laptops and low-spec PCs: 24 cars nearby, smooth 85 km/h cruising.",
            recommended_send_hz: 18,
            config: TrafficConfig {
                enabled: true,
                preset_name: "Light City (80 • Low-Spec PC)".into(),
                target_traffic_count: 80,
                ai_per_player_active: 24,
                max_active_ai_slots: 45,
                min_spawn_distance_m: 140,
                max_spawn_distance_m: 420,
                despawn_distance_m: 520,
                player_radius_m: 260,
                max_speed_kph: 85,
                right_lane_offset_kph: -12,
                lane_width_m: 3.4,
                min_safety_distance_m: 22,
                max_safety_distance_m: 50,
                smoothness: 0.85,
                overtake_chance: 0.08,
                two_way_traffic: false,
                name_prefix: "AI".into(),
                low_cpu_streaming_mode: true,
                disable_ai_collisions: true,
                hide_ai_from_leaderboard: true,
                ai_update_hz: 16,
                auto_multilane_shashki: true,
                selected_pack: TrafficPackKind::AutoForMap,
                randomize_ai_colors: true,
                max_speed_variation_pct: 0.20,
                rare_heavy_vehicles: false,
                street_racers_enabled: false,
                street_racer_interval: 175,
                street_racer_pack_min: 3,
                street_racer_pack_max: 5,
                police_enabled: false,
                police_count: 2,
                phantoms_enabled: false,
                phantom_count: 2,
                police_car_ids: Vec::new(),
                phantom_car_ids: Vec::new(),
                shutoko_only_strict: false,
                variation_seed: 4,
            },
        },
        TrafficPreset {
            id: "photo_cruise",
            title: "Photo & Cruise (40 • Calm)",
            badge: "Photo Mode",
            description: "Calm background traffic (60 km/h) with wide gaps for stopping and taking screenshots with friends.",
            recommended_send_hz: 18,
            config: TrafficConfig {
                enabled: true,
                preset_name: "Photo & Cruise (40 • Calm)".into(),
                target_traffic_count: 40,
                ai_per_player_active: 18,
                max_active_ai_slots: 32,
                min_spawn_distance_m: 180,
                max_spawn_distance_m: 500,
                despawn_distance_m: 620,
                player_radius_m: 280,
                max_speed_kph: 60,
                right_lane_offset_kph: -10,
                lane_width_m: 3.6,
                min_safety_distance_m: 30,
                max_safety_distance_m: 70,
                smoothness: 0.90,
                overtake_chance: 0.02,
                two_way_traffic: false,
                name_prefix: "Cruise".into(),
                low_cpu_streaming_mode: true,
                disable_ai_collisions: true,
                hide_ai_from_leaderboard: true,
                ai_update_hz: 16,
                auto_multilane_shashki: false,
                selected_pack: TrafficPackKind::AutoForMap,
                randomize_ai_colors: true,
                max_speed_variation_pct: 0.15,
                rare_heavy_vehicles: false,
                street_racers_enabled: false,
                street_racer_interval: 175,
                street_racer_pack_min: 3,
                street_racer_pack_max: 5,
                police_enabled: false,
                police_count: 2,
                phantoms_enabled: false,
                phantom_count: 2,
                police_car_ids: Vec::new(),
                phantom_car_ids: Vec::new(),
                shutoko_only_strict: false,
                variation_seed: 5,
            },
        },
    ]
}

pub fn builtin_weather_presets() -> Vec<WeatherConfig> {
    vec![
        WeatherConfig {
            preset_name: "Golden Hour".into(),
            graphics: "3_clear".into(),
            base_temp_ambient: 22,
            base_temp_road: 28,
            sun_angle: 66,
            time_of_day_mult: 0.5,
            wind_speed_min: 2,
            wind_speed_max: 5,
            csp_rain_intensity: 0.0,
            csp_wetness: 0.0,
        },
        WeatherConfig {
            preset_name: "Night + Wet Asphalt (Neon Photo)".into(),
            graphics: "5_light_clouds".into(),
            base_temp_ambient: 16,
            base_temp_road: 18,
            sun_angle: 80,
            time_of_day_mult: 0.0,
            wind_speed_min: 3,
            wind_speed_max: 8,
            csp_rain_intensity: 0.15,
            csp_wetness: 0.65,
        },
        WeatherConfig {
            preset_name: "Foggy Sunrise".into(),
            graphics: "2_light_fog".into(),
            base_temp_ambient: 14,
            base_temp_road: 16,
            sun_angle: -64,
            time_of_day_mult: 0.5,
            wind_speed_min: 1,
            wind_speed_max: 4,
            csp_rain_intensity: 0.0,
            csp_wetness: 0.15,
        },
        WeatherConfig {
            preset_name: "Clear Noon".into(),
            graphics: "3_clear".into(),
            base_temp_ambient: 26,
            base_temp_road: 34,
            sun_angle: 0,
            time_of_day_mult: 1.0,
            wind_speed_min: 3,
            wind_speed_max: 10,
            csp_rain_intensity: 0.0,
            csp_wetness: 0.0,
        },
        WeatherConfig {
            preset_name: "Heavy Rain / Storm (CSP RainFX)".into(),
            graphics: "7_heavy_clouds".into(),
            base_temp_ambient: 15,
            base_temp_road: 17,
            sun_angle: 45,
            time_of_day_mult: 1.0,
            wind_speed_min: 10,
            wind_speed_max: 22,
            csp_rain_intensity: 0.75,
            csp_wetness: 0.90,
        },
    ]
}

/// Portable data directory next to the executable so friends receive all presets automatically.
pub fn data_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let candidate = parent.join("ac_launcher_data");
            if fs::create_dir_all(&candidate).is_ok() {
                return candidate;
            }
        }
    }
    let fallback = PathBuf::from("ac_launcher_data");
    let _ = fs::create_dir_all(&fallback);
    fallback
}

pub fn profiles_dir() -> PathBuf {
    let dir = data_dir().join("profiles");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn last_state_path() -> PathBuf {
    data_dir().join("last_profile.json")
}

pub fn save_last_profile(profile: &ServerProfile) -> Result<(), String> {
    let json = serde_json::to_string_pretty(profile).map_err(|e| e.to_string())?;
    fs::write(last_state_path(), json).map_err(|e| e.to_string())
}

pub fn load_last_profile() -> Option<ServerProfile> {
    let raw = fs::read_to_string(last_state_path()).ok()?;
    let mut prof: ServerProfile = serde_json::from_str(&raw).ok()?;
    // Normalize any legacy Ukrainian labels inside previously saved profiles
    for s in &mut prof.car_slots {
        s.display_name = s
            .display_name
            .replace("(Трафік)", "(Traffic)")
            .replace("(Таксі)", "(Taxi)")
            .replace("(Вантажівка)", "(Truck)")
            .replace("(Автобус)", "(Bus)")
            .replace("(Рейсер)", "(Racer)");
    }
    if prof.profile_name == "Мій сервер трафіку" {
        prof.profile_name = "My Traffic Server".into();
    }
    if prof.photo_friends.welcome_message.contains("штрафів")
        || prof.photo_friends.welcome_message.contains("пошкоджень")
    {
        prof.photo_friends.welcome_message =
            "NO HESI RULES: no penalties or control locks, 0% damage, 100% grip. F7 for free camera.".into();
    }
    if prof.weather.preset_name.contains("полудень") {
        prof.weather.preset_name = "Clear Noon".into();
    } else if prof.weather.preset_name.contains("Захід") {
        prof.weather.preset_name = "Golden Hour".into();
    } else if prof.weather.preset_name.contains("Ніч") {
        prof.weather.preset_name = "Night + Wet Asphalt (Neon Photo)".into();
    } else if prof.weather.preset_name.contains("світанок") {
        prof.weather.preset_name = "Foggy Sunrise".into();
    } else if prof.weather.preset_name.contains("Гроза") {
        prof.weather.preset_name = "Heavy Rain / Storm (CSP RainFX)".into();
    }
    // Normalize any old 1-car street racer min so crews always feature diverse cars (3-5)
    if prof.traffic.street_racer_pack_min < 2 {
        prof.traffic.street_racer_pack_min = 3;
    }
    if prof.traffic.street_racer_pack_max < prof.traffic.street_racer_pack_min {
        prof.traffic.street_racer_pack_max = 5;
    }
    Some(prof)
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "profile".to_string()
    } else {
        trimmed.replace(' ', "_")
    }
}

pub fn save_named_profile(profile: &ServerProfile) -> Result<PathBuf, String> {
    let file = profiles_dir().join(format!("{}.json", sanitize_filename(&profile.profile_name)));
    let json = serde_json::to_string_pretty(profile).map_err(|e| e.to_string())?;
    fs::write(&file, json).map_err(|e| e.to_string())?;
    Ok(file)
}

pub fn list_saved_profiles() -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(profiles_dir()) {
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) == Some("json") {
                if let Ok(raw) = fs::read_to_string(&p) {
                    if let Ok(prof) = serde_json::from_str::<ServerProfile>(&raw) {
                        out.push((prof.profile_name, p));
                        continue;
                    }
                }
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    out.push((stem.to_string(), p));
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    out
}

pub fn load_profile_from_path(path: &PathBuf) -> Result<ServerProfile, String> {
    let raw = fs::read_to_string(path).map_err(|e| e.to_string())?;
    serde_json::from_str(&raw).map_err(|e| e.to_string())
}

pub fn delete_profile(path: &PathBuf) -> Result<(), String> {
    fs::remove_file(path).map_err(|e| e.to_string())
}
