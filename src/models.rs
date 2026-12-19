use crate::traffic_packs::TrafficPackKind;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServerEngine {
    AssettoServer,
    KunosAcServer,
}

impl ServerEngine {
    pub fn label(&self) -> &'static str {
        match self {
            ServerEngine::AssettoServer => "AssettoServer (recommended for traffic & CSP)",
            ServerEngine::KunosAcServer => "Standard acServer.exe (Kunos)",
        }
    }

    pub fn exe_name(&self) -> &'static str {
        match self {
            ServerEngine::AssettoServer => "AssettoServer.exe",
            ServerEngine::KunosAcServer => "acServer.exe",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackLayout {
    pub id: String,
    pub name: String,
    pub pitboxes: u32,
    pub length: String,
    pub has_ai_spline: bool,
    #[serde(default)]
    pub spline_badge: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackInfo {
    pub id: String,
    pub name: String,
    pub country: String,
    pub layouts: Vec<TrackLayout>,
}

impl TrackInfo {
    pub fn has_any_ai_spline(&self) -> bool {
        self.layouts.iter().any(|l| l.has_ai_spline)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CarInfo {
    pub id: String,
    pub name: String,
    pub brand: String,
    pub class: String,
    pub skins: Vec<String>,
    pub tags: Vec<String>,
    /// True when the car ships a `script.lua` containing `ACI_ENTITLEMENTS` / onlineExtras
    /// server-IP entitlement checks that force throttle to 0 on private/Radmin/LAN servers.
    #[serde(default)]
    pub online_locked: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TrafficRole {
    #[default]
    Passenger,
    Taxi,
    Truck,
    Bus,
    StreetRacer,
}

impl TrafficRole {
    pub fn label(&self) -> &'static str {
        match self {
            TrafficRole::Passenger => "Traffic",
            TrafficRole::Taxi => "Taxi",
            TrafficRole::Truck => "Truck",
            TrafficRole::Bus => "Bus",
            TrafficRole::StreetRacer => "Racer",
        }
    }

    pub fn is_exact_rare(&self) -> bool {
        matches!(
            self,
            TrafficRole::Truck | TrafficRole::Bus | TrafficRole::StreetRacer
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CarSlot {
    pub car_id: String,
    pub display_name: String,
    pub skin: String,
    pub count: u32,
    pub is_traffic: bool,
    pub ballast_kg: u32,
    pub restrictor_pct: u32,
    #[serde(default)]
    pub role: TrafficRole,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeatherConfig {
    pub preset_name: String,
    pub graphics: String,
    pub base_temp_ambient: i32,
    pub base_temp_road: i32,
    pub sun_angle: i32,
    pub time_of_day_mult: f32,
    pub wind_speed_min: u32,
    pub wind_speed_max: u32,
    pub csp_rain_intensity: f32,
    pub csp_wetness: f32,
}

impl Default for WeatherConfig {
    fn default() -> Self {
        Self {
            preset_name: "Golden Hour".into(),
            graphics: "3_clear".into(),
            base_temp_ambient: 22,
            base_temp_road: 28,
            sun_angle: 64,
            time_of_day_mult: 1.0,
            wind_speed_min: 2,
            wind_speed_max: 6,
            csp_rain_intensity: 0.0,
            csp_wetness: 0.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrafficConfig {
    pub enabled: bool,
    pub preset_name: String,
    /// Virtual traffic target count (supports up to 5000 via bubble streaming)
    pub target_traffic_count: u32,
    /// Active simultaneous AI cars streamed around each player (keeps CPU/GPU light!)
    pub ai_per_player_active: u32,
    /// Maximum active AI network slots in entry_list.ini
    pub max_active_ai_slots: u32,
    /// Streaming bubble distances
    pub min_spawn_distance_m: u32,
    pub max_spawn_distance_m: u32,
    pub despawn_distance_m: u32,
    pub player_radius_m: u32,
    /// Driving behavior
    pub max_speed_kph: u32,
    pub right_lane_offset_kph: i32,
    pub lane_width_m: f32,
    pub min_safety_distance_m: u32,
    pub max_safety_distance_m: u32,
    pub smoothness: f32,
    pub overtake_chance: f32,
    pub two_way_traffic: bool,
    pub name_prefix: String,
    /// Performance / Zero-Lag streaming flags (Low-AI always on by default!)
    pub low_cpu_streaming_mode: bool,
    pub disable_ai_collisions: bool,
    pub hide_ai_from_leaderboard: bool,
    pub ai_update_hz: u32,
    #[serde(default = "default_true")]
    pub auto_multilane_shashki: bool,
    #[serde(default = "default_pack_kind")]
    pub selected_pack: TrafficPackKind,
    /// Assign distinct skins + AssettoServer `/ABAH` random color updates on every AI spawn.
    #[serde(default = "default_true")]
    pub randomize_ai_colors: bool,
    /// Speed variation across AI cars (0.0..=1.0). Higher = slower trucks vs faster cars.
    #[serde(default = "default_speed_variation")]
    pub max_speed_variation_pct: f32,
    /// Keep trucks & buses rare with exact counts, right/middle lanes, and MaxOverbooking=1.
    #[serde(default)]
    pub rare_heavy_vehicles: bool,
    /// Include rare aggressive street racers (~1 event per 150-200 cars, solo or pack of 3-5).
    #[serde(default)]
    pub street_racers_enabled: bool,
    #[serde(default = "default_racer_interval")]
    pub street_racer_interval: u32,
    #[serde(default = "default_racer_pack_min")]
    pub street_racer_pack_min: u32,
    #[serde(default = "default_racer_pack_max")]
    pub street_racer_pack_max: u32,
    /// Spawn plugin-driven police pursuit units that patrol and chase players exceeding 100 km/h.
    #[serde(default)]
    pub police_enabled: bool,
    #[serde(default = "default_police_count")]
    pub police_count: u32,
    /// Spawn unmarked undercover Phantom patrol cars blended into traffic that light up at >100 km/h.
    #[serde(default)]
    pub phantoms_enabled: bool,
    #[serde(default = "default_phantom_count")]
    pub phantom_count: u32,
    /// Optional custom car IDs for marked Police units (empty = auto-pick police mod or fast car).
    #[serde(default)]
    pub police_car_ids: Vec<String>,
    /// Optional custom car IDs for undercover Phantom units (empty = auto-pick civilian traffic sedans).
    #[serde(default)]
    pub phantom_car_ids: Vec<String>,
    /// Require installed Shutoko (SRP) traffic pack — never fall back to Kunos cars.
    #[serde(default)]
    pub shutoko_only_strict: bool,
    /// Seed controlling deterministic skin shuffle and solo vs crew street racer roll.
    #[serde(default = "default_seed")]
    pub variation_seed: u64,
}

fn default_true() -> bool {
    true
}

fn default_pack_kind() -> TrafficPackKind {
    TrafficPackKind::AutoForMap
}

fn default_speed_variation() -> f32 {
    0.25
}

fn default_racer_interval() -> u32 {
    175
}

fn default_racer_pack_min() -> u32 {
    3
}

fn default_racer_pack_max() -> u32 {
    5
}

fn default_police_count() -> u32 {
    2
}

fn default_phantom_count() -> u32 {
    2
}

fn default_seed() -> u64 {
    1
}

impl Default for TrafficConfig {
    fn default() -> Self {
        Self {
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
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServerRuleset {
    NoHesiFull,
    PhotoCruise,
    RealisticRace,
}

impl ServerRuleset {
    pub fn all() -> &'static [ServerRuleset] {
        &[
            ServerRuleset::NoHesiFull,
            ServerRuleset::PhotoCruise,
            ServerRuleset::RealisticRace,
        ]
    }

    pub fn title(&self) -> &'static str {
        match self {
            ServerRuleset::NoHesiFull => "No Hesi (no penalties)",
            ServerRuleset::PhotoCruise => "Photo & Cruise (F7 Free Cam)",
            ServerRuleset::RealisticRace => "Realistic Race (damage/fuel)",
        }
    }

    pub fn summary(&self) -> &'static str {
        match self {
            ServerRuleset::NoHesiFull => {
                "NO penalties or control locks (Controls Locked = 0), no 80 km/h pit limiter, 0% damage/fuel/wear, 100% grip, soft collisions, wrong way allowed, color change anywhere."
            }
            ServerRuleset::PhotoCruise => {
                "0% damage, calm traffic, F7 Free Cam, teleport, color change anywhere, clean HUD for screenshots."
            }
            ServerRuleset::RealisticRace => {
                "50% damage, 100% fuel consumption and tyre wear, realistic collisions and penalties."
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhotoAndFriendsConfig {
    pub enable_photo_mode: bool,
    pub allow_free_camera: bool,
    pub allow_wrong_way: bool,
    pub disable_damage_for_photos: bool,
    pub enable_teleport_to_players: bool,
    pub force_headlights: bool,
    pub allow_car_collisions: bool,
    pub csp_min_version: u32,
    pub public_ip: String,
    pub mod_download_url: String,
    pub welcome_message: String,
    #[serde(default = "default_ruleset")]
    pub ruleset: ServerRuleset,
    /// Opt-in only (off by default — renamed key so existing profiles also clear the HUD banner!)
    #[serde(default)]
    pub show_overtake_hud: bool,
    #[serde(default = "default_true_pf")]
    pub nohesi_soft_collisions: bool,
    #[serde(default = "default_true_pf")]
    pub disable_rain_physics: bool,
    #[serde(default = "default_true_pf")]
    pub allow_color_change_everywhere: bool,
    /// Opt-in only (off by default — renamed key so existing profiles clear `csp/.../../H/../`
    /// which causes checksum mismatches on CSP v0.3.x for `surfaces.ini` and `models_*.ini`!).
    #[serde(default)]
    pub force_csp_track_prefix: bool,
}

fn default_ruleset() -> ServerRuleset {
    ServerRuleset::NoHesiFull
}

fn default_true_pf() -> bool {
    true
}

impl Default for PhotoAndFriendsConfig {
    fn default() -> Self {
        Self {
            enable_photo_mode: true,
            allow_free_camera: true,
            allow_wrong_way: true,
            disable_damage_for_photos: true,
            enable_teleport_to_players: true,
            force_headlights: false,
            allow_car_collisions: false,
            csp_min_version: 2144,
            public_ip: "127.0.0.1".into(),
            mod_download_url: String::new(),
            welcome_message: "NO HESI RULES: 0% damage, 100% grip, no penalties or control locks. F7 for free camera.".into(),
            ruleset: ServerRuleset::NoHesiFull,
            show_overtake_hud: false,
            nohesi_soft_collisions: true,
            disable_rain_physics: true,
            allow_color_change_everywhere: true,
            force_csp_track_prefix: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerProfile {
    pub profile_name: String,
    pub ac_root_dir: String,
    pub server_dir: String,
    pub engine: ServerEngine,

    // Core server_cfg.ini settings
    pub server_name: String,
    pub password: String,
    pub admin_password: String,
    pub udp_port: u16,
    pub tcp_port: u16,
    pub http_port: u16,
    pub register_to_lobby: bool,
    pub max_clients: u32,
    pub client_send_interval_hz: u32,
    pub num_threads: u32,
    pub pickup_mode: bool,
    pub loop_mode: bool,
    /// Pin AssettoServer.exe to E-cores (hybrid CPUs) or trailing unused cores (standard CPUs).
    #[serde(default = "default_true")]
    pub pin_to_efficiency_cores: bool,
    /// Run AssettoServer.exe at Below Normal priority so Assetto Corsa keeps frame pacing priority.
    #[serde(default = "default_true")]
    pub lower_server_priority: bool,
    /// Check GitHub Releases in the background when the launcher opens.
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,

    // Track
    pub track_id: String,
    pub track_layout: String,

    // Rules & Assists
    pub abs_allowed: u8,       // 0=off, 1=factory, 2=on
    pub tc_allowed: u8,        // 0=off, 1=factory, 2=on
    pub stability_allowed: bool,
    pub autoclutch_allowed: bool,
    pub damage_multiplier: u32,
    pub fuel_rate: u32,
    pub tyre_wear_rate: u32,
    pub practice_time_min: u32,

    // Sub-configs
    pub weather: WeatherConfig,
    pub traffic: TrafficConfig,
    pub photo_friends: PhotoAndFriendsConfig,
    pub car_slots: Vec<CarSlot>,
}

impl Default for ServerProfile {
    fn default() -> Self {
        Self {
            profile_name: "My Traffic Server".into(),
            ac_root_dir: String::new(),
            server_dir: String::new(),
            engine: ServerEngine::AssettoServer,
            server_name: "NO HESI UA • Traffic & Photo".into(),
            password: String::new(),
            admin_password: "admin123".into(),
            udp_port: 9600,
            tcp_port: 9600,
            http_port: 8081,
            register_to_lobby: false,
            max_clients: 16,
            client_send_interval_hz: 16,
            num_threads: 2,
            pickup_mode: true,
            loop_mode: true,
            pin_to_efficiency_cores: true,
            lower_server_priority: true,
            auto_check_updates: true,
            track_id: "shuto_revival_project_beta".into(),
            track_layout: "shibaura_pa".into(),
            abs_allowed: 2,
            tc_allowed: 2,
            stability_allowed: true,
            autoclutch_allowed: true,
            damage_multiplier: 0,
            fuel_rate: 0,
            tyre_wear_rate: 0,
            practice_time_min: 1440, // 24h free roam session (0 causes instant session loop in AssettoServer!)
            weather: WeatherConfig::default(),
            traffic: TrafficConfig::default(),
            photo_friends: PhotoAndFriendsConfig::default(),
            car_slots: vec![
                CarSlot {
                    car_id: "ks_nissan_gtr".into(),
                    display_name: "Nissan GT-R NISMO".into(),
                    skin: String::new(),
                    count: 4,
                    is_traffic: false,
                    ballast_kg: 0,
                    restrictor_pct: 0,
                    role: TrafficRole::Passenger,
                },
                CarSlot {
                    car_id: "ks_mazda_rx7_tuned".into(),
                    display_name: "Mazda RX-7 Tuned".into(),
                    skin: String::new(),
                    count: 4,
                    is_traffic: false,
                    ballast_kg: 0,
                    restrictor_pct: 0,
                    role: TrafficRole::Passenger,
                },
                CarSlot {
                    car_id: "ks_audi_a1s1".into(),
                    display_name: "Audi S1 (Traffic)".into(),
                    skin: String::new(),
                    count: 20,
                    is_traffic: true,
                    ballast_kg: 0,
                    restrictor_pct: 0,
                    role: TrafficRole::Passenger,
                },
                CarSlot {
                    car_id: "abarth500".into(),
                    display_name: "Abarth 500 (Traffic)".into(),
                    skin: String::new(),
                    count: 20,
                    is_traffic: true,
                    ballast_kg: 0,
                    restrictor_pct: 0,
                    role: TrafficRole::Passenger,
                },
            ],
        }
    }
}

#[derive(Debug, Clone)]
pub struct LoadEstimate {
    pub cpu_pct: f32,
    pub ram_mb: u32,
    pub net_kbps_per_player: u32,
    pub active_rendered_cars: u32,
    pub verdict: &'static str,
    pub is_safe: bool,
}
