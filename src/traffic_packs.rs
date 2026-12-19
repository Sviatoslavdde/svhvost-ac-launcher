use crate::models::{CarInfo, CarSlot, ServerProfile, TrackInfo, TrafficRole};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrafficPackKind {
    AutoForMap,
    ShutokoTrafficOnly,
    JapaneseShutoko,
    NoHesiModern,
    DedicatedTrafficOnly,
    KunosZeroMods,
}

impl TrafficPackKind {
    pub fn all() -> &'static [TrafficPackKind] {
        &[
            TrafficPackKind::AutoForMap,
            TrafficPackKind::ShutokoTrafficOnly,
            TrafficPackKind::JapaneseShutoko,
            TrafficPackKind::NoHesiModern,
            TrafficPackKind::DedicatedTrafficOnly,
            TrafficPackKind::KunosZeroMods,
        ]
    }

    pub fn title(&self) -> &'static str {
        match self {
            TrafficPackKind::AutoForMap => "Auto-match for map",
            TrafficPackKind::ShutokoTrafficOnly => "Shutoko Traffic (SRP + Racers)",
            TrafficPackKind::JapaneseShutoko => "Japanese (Shutoko / JDM)",
            TrafficPackKind::NoHesiModern => "No Hesi / Modern City",
            TrafficPackKind::DedicatedTrafficOnly => "Low-Poly Traffic Mods Only",
            TrafficPackKind::KunosZeroMods => "Stock Kunos (0 mods required)",
        }
    }

    pub fn subtitle(&self) -> &'static str {
        match self {
            TrafficPackKind::AutoForMap => {
                "Automatically matches track style (SRP -> Japanese, No Hesi -> Modern, etc.)"
            }
            TrafficPackKind::ShutokoTrafficOnly => {
                "Requires installed SRP Traffic Pack. Common passenger cars, rare trucks/buses, random colors (/ABAH), and weaving street racers (solo or 3-5 crew)."
            }
            TrafficPackKind::JapaneseShutoko => {
                "Picks SRP Traffic Pack / JDM cars (Toyota, Nissan, Honda, Kei, Taxi)"
            }
            TrafficPackKind::NoHesiModern => {
                "Picks No Hesi / 2REAL Traffic or modern city cars (BMW, Audi, VW, SUV)"
            }
            TrafficPackKind::DedicatedTrafficOnly => {
                "Only selects lightweight dedicated traffic mods from your AC folder"
            }
            TrafficPackKind::KunosZeroMods => {
                "Built-in lightweight Kunos cars - friends need zero traffic mods"
            }
        }
    }
}

/// Small deterministic PRNG (xorshift64) so previews match server configs and re-rolling gives variety.
#[derive(Debug, Clone)]
pub struct SimpleRng {
    state: u64,
}

impl SimpleRng {
    pub fn new(seed: u64) -> Self {
        let s = if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed };
        Self { state: s }
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x
    }

    pub fn gen_range(&mut self, lo: usize, hi_inclusive: usize) -> usize {
        if hi_inclusive <= lo {
            return lo;
        }
        let span = (hi_inclusive - lo + 1) as u64;
        lo + (self.next_u64() % span) as usize
    }

    pub fn shuffle<T>(&mut self, slice: &mut [T]) {
        if slice.len() <= 1 {
            return;
        }
        for i in (1..slice.len()).rev() {
            let j = self.gen_range(0, i);
            slice.swap(i, j);
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ShutokoInstallStatus {
    pub passenger_count: usize,
    pub taxi_count: usize,
    pub truck_count: usize,
    pub bus_count: usize,
    pub street_racer_count: usize,
    pub has_shutoko_map: bool,
}

impl ShutokoInstallStatus {
    pub fn total_traffic_cars(&self) -> usize {
        self.passenger_count + self.taxi_count + self.truck_count + self.bus_count
    }

    /// Preset requires actual SRP/Japanese traffic cars installed (never Kunos or NoHesi traffic).
    pub fn is_traffic_ready(&self) -> bool {
        self.total_traffic_cars() >= 3
    }

    pub fn badge_text(&self) -> String {
        if self.is_traffic_ready() {
            let map_txt = if self.has_shutoko_map { "map OK" } else { "map missing" };
            format!(
                "Ready: {} traffic ({} pass. / {} truck / {} bus / {} racers) | {}",
                self.total_traffic_cars(),
                self.passenger_count + self.taxi_count,
                self.truck_count,
                self.bus_count,
                self.street_racer_count,
                map_txt
            )
        } else {
            "Locked: Requires SRP Traffic Pack".to_string()
        }
    }

    pub fn missing_reason(&self) -> String {
        format!(
            "Shutoko Traffic preset requires an installed SRP Traffic Pack (found {}/3 traffic_aegis_* / traffic_isuzu_* / traffic_toyota_* cars). Drop the pack archive onto the launcher window.",
            self.total_traffic_cars()
        )
    }
}

pub fn is_bus_car(c: &CarInfo) -> bool {
    let id = c.id.to_lowercase();
    let name = c.name.to_lowercase();
    id.contains("airport_bus")
        || id.contains("_bus")
        || id.starts_with("bus_")
        || id.contains("coach")
        || name.contains(" bus")
        || name.starts_with("bus ")
}

pub fn is_truck_car(c: &CarInfo) -> bool {
    if is_bus_car(c) {
        return false;
    }
    let id = c.id.to_lowercase();
    let name = c.name.to_lowercase();
    let keys = [
        "isuzu",
        "izuzu", // real SRP traffic pack folder typo: traffic_aegis_izuzu_npr
        "npr",
        "ud_quon",
        "quon",
        "flatbed",
        "hauler",
        "tanker",
        "truck",
        "box_truck",
        "lorry",
        "acty",
    ];
    keys.iter().any(|k| id.contains(k) || name.contains(k))
}

pub fn is_taxi_car(c: &CarInfo) -> bool {
    let id = c.id.to_lowercase();
    let name = c.name.to_lowercase();
    id.contains("taxi") || name.contains("taxi")
}

/// Strictly identifies Shutoko Revival Project / Japanese highway traffic cars (excludes `nohesi_traffic_*` & Kunos).
pub fn is_srp_traffic_car(c: &CarInfo) -> bool {
    let id = c.id.to_lowercase();
    if id.starts_with("nohesi_") || id.starts_with("ks_") {
        return false;
    }
    if id.starts_with("traffic_aegis_")
        || id.starts_with("traffic_isuzu_")
        || id.starts_with("rize_traffic_")
        || id.starts_with("srp_traffic_")
    {
        return true;
    }
    if id.starts_with("traffic_") {
        let jp_tokens = [
            "_jp",
            "toyota",
            "nissan",
            "mazda",
            "subaru",
            "suzuki",
            "daihatsu",
            "isuzu",
            "izuzu",
            "honda",
            "audi_a4_jp",
            "volvo_v70jp",
            "prius",
            "camry",
            "rav4",
            "leaf",
            "hiace",
            "crown",
            "vellfire",
            "quon",
            "airport_bus",
            "taxi",
        ];
        return jp_tokens.iter().any(|k| id.contains(k));
    }
    false
}

/// Identifies tuned JDM / SRP street racer cars suitable for rare solo / crew appearances on Shutoko.
pub fn is_srp_street_racer_candidate(c: &CarInfo) -> bool {
    let id = c.id.to_lowercase();
    if id.starts_with("traffic_")
        || id.contains("traffic")
        || id.starts_with("nohesi_")
        || id.starts_with("ks_")
        || is_bus_car(c)
        || is_truck_car(c)
        || is_taxi_car(c)
    {
        return false;
    }
    // Exclude pure circuit / formula / GT3 / vintage cars
    if id.contains("gt3")
        || id.contains("gt2")
        || id.contains("cup")
        || id.contains("dtm")
        || id.contains("f1")
        || id.contains("lmp")
        || id.contains("drift")
    {
        return false;
    }
    let prefixes = [
        "srp_",
        "wm_",
        "ddm_",
        "bksy_",
        "gmp_",
        "j8_",
        "art_",
        "bati_",
        "rize_",
        "aegis_",
        "amy_",
        "lk_",
        "pear_",
        "rj_",
        "sl_",
        "naz_",
        "hsrc_",
        "ltkaeri_",
        "spear_",
    ];
    prefixes.iter().any(|p| id.starts_with(p))
}

pub fn check_shutoko_traffic_installed(
    installed_cars: &[CarInfo],
    installed_tracks: &[TrackInfo],
) -> ShutokoInstallStatus {
    let mut st = ShutokoInstallStatus {
        has_shutoko_map: installed_tracks
            .iter()
            .any(|t| t.id.to_lowercase().contains("shuto")),
        ..Default::default()
    };

    for c in installed_cars {
        if is_srp_traffic_car(c) {
            if is_bus_car(c) {
                st.bus_count += 1;
            } else if is_truck_car(c) {
                st.truck_count += 1;
            } else if is_taxi_car(c) {
                st.taxi_count += 1;
            } else {
                st.passenger_count += 1;
            }
        } else if is_srp_street_racer_candidate(c) {
            st.street_racer_count += 1;
        }
    }
    st
}

pub fn summarize_traffic_roles(slots: &[CarSlot]) -> String {
    let mut passenger = 0u32;
    let mut taxi = 0u32;
    let mut truck = 0u32;
    let mut bus = 0u32;
    let mut racers: Vec<&str> = Vec::new();

    for s in slots.iter().filter(|x| x.is_traffic && x.count > 0) {
        match s.role {
            TrafficRole::Passenger => passenger += s.count,
            TrafficRole::Taxi => taxi += s.count,
            TrafficRole::Truck => truck += s.count,
            TrafficRole::Bus => bus += s.count,
            TrafficRole::StreetRacer => {
                for _ in 0..s.count {
                    racers.push(&s.car_id);
                }
            }
        }
    }

    let racer_part = if racers.is_empty() {
        "Racers: off".to_string()
    } else if racers.len() == 1 {
        "Racer: 1 solo".to_string()
    } else {
        format!("Racers: {} (crew, mixed cars)", racers.len())
    };

    format!(
        "Cars: {} | Taxi: {} | Trucks: {} | Buses: {} | {}",
        passenger, taxi, truck, bus, racer_part
    )
}

const KUNOS_LIGHT_TRAFFIC_CARS: &[(&str, &str)] = &[
    ("abarth500", "Abarth 500"),
    ("ks_audi_a1s1", "Audi S1"),
    ("alfa_romeo_giulietta_qv", "Alfa Romeo Giulietta QV"),
    ("ks_mazda_mx5_nd", "Mazda MX-5 ND"),
    ("ks_toyota_gt86", "Toyota GT86"),
    ("ks_nissan_370z", "Nissan 370Z"),
    ("bmw_m3_e30", "BMW M3 E30"),
    ("ks_ford_mustang_2015", "Ford Mustang GT"),
    ("ks_alfa_romeo_mito_qv", "Alfa Romeo MiTo QV"),
];

fn is_dedicated_traffic_car(c: &CarInfo) -> bool {
    let id = c.id.to_lowercase();
    let name = c.name.to_lowercase();
    let has_tag = c.tags.iter().any(|t| {
        let tl = t.to_lowercase();
        tl.contains("traffic") || tl == "ai" || tl.contains("srp") || tl.contains("2real")
    });
    has_tag
        || id.contains("traffic")
        || id.starts_with("srp_")
        || id.starts_with("ai_")
        || id.contains("nohesi_traffic")
        || id.contains("2real")
        || id.contains("lowpoly")
        || id.contains("civilian")
        || name.contains("traffic")
}

fn is_japanese_car(c: &CarInfo) -> bool {
    let hay = format!(
        "{} {} {} {}",
        c.id.to_lowercase(),
        c.name.to_lowercase(),
        c.brand.to_lowercase(),
        c.tags.join(" ").to_lowercase()
    );
    let keys = [
        "srp",
        "shutoko",
        "jdm",
        "japan",
        "toyota",
        "nissan",
        "honda",
        "mazda",
        "subaru",
        "mitsubishi",
        "suzuki",
        "daihatsu",
        "isuzu",
        "lexus",
        "hiace",
        "crown",
        "prius",
        "kei",
        "taxi",
        "ae86",
        "gt86",
        "mx5",
        "rx7",
        "silvia",
        "skyline",
        "civic",
        "impreza",
        "evo",
        "chaser",
        "mark_ii",
        "s2000",
    ];
    keys.iter().any(|k| hay.contains(k))
}

fn is_modern_city_car(c: &CarInfo) -> bool {
    let hay = format!(
        "{} {} {}",
        c.id.to_lowercase(),
        c.name.to_lowercase(),
        c.brand.to_lowercase()
    );
    let keys = [
        "nohesi",
        "2real",
        "traffic",
        "bmw",
        "mercedes",
        "audi",
        "volkswagen",
        "vw_",
        "golf",
        "passat",
        "ford",
        "chevrolet",
        "dodge",
        "porsche",
        "skoda",
        "volvo",
        "kia",
        "hyundai",
        "peugeot",
        "renault",
        "alfa",
        "abarth",
        "mini",
        "suv",
        "sedan",
        "van",
        "sprinter",
    ];
    keys.iter().any(|k| hay.contains(k))
}

pub fn resolve_auto_pack_for_track(track_id: &str) -> TrafficPackKind {
    let t = track_id.to_lowercase();
    if t.contains("shuto")
        || t.contains("srp")
        || t.contains("daikoku")
        || t.contains("tokyo")
        || t.contains("wangan")
        || t.contains("hakone")
        || t.contains("tsukuba")
        || t.contains("gunsai")
        || t.contains("ebisu")
        || t.contains("akina")
        || t.contains("irohazaka")
        || t.contains("japan")
    {
        TrafficPackKind::JapaneseShutoko
    } else if t.contains("nohesi")
        || t.contains("415")
        || t.contains("fdr")
        || t.contains("manhattan")
        || t.contains("belt")
        || t.contains("autobahn")
        || t.contains("lac")
        || t.contains("canyon")
    {
        TrafficPackKind::NoHesiModern
    } else {
        TrafficPackKind::DedicatedTrafficOnly
    }
}

/// Automatically select 4-6 lightweight Low-AI car models from installed `cars` matching the chosen Traffic Pack!
pub fn pick_traffic_cars(
    kind: TrafficPackKind,
    track_id: &str,
    installed_cars: &[CarInfo],
) -> (Vec<CarSlot>, String) {
    let effective = if kind == TrafficPackKind::AutoForMap {
        resolve_auto_pack_for_track(track_id)
    } else {
        kind
    };

    let max_models = 6usize;
    let mut picked: Vec<(&CarInfo, i32)> = Vec::new();

    match effective {
        TrafficPackKind::ShutokoTrafficOnly => {
            // Strict mode: handled by `pick_shutoko_exclusive_slots`; never fall back to Kunos!
            return pick_shutoko_exclusive_slots(
                installed_cars,
                true,
                true,
                3,
                5,
                175,
                180,
                42,
            );
        }
        TrafficPackKind::JapaneseShutoko => {
            for c in installed_cars {
                if is_japanese_car(c) {
                    // Dedicated traffic / SRP low-poly cars get top priority!
                    let score = if is_dedicated_traffic_car(c) {
                        0
                    } else if c.id.starts_with("ks_") {
                        1
                    } else {
                        2
                    };
                    picked.push((c, score));
                }
            }
        }
        TrafficPackKind::NoHesiModern => {
            for c in installed_cars {
                if is_dedicated_traffic_car(c) || is_modern_city_car(c) {
                    let score = if is_dedicated_traffic_car(c) {
                        0
                    } else if c.id.starts_with("ks_") {
                        1
                    } else {
                        2
                    };
                    picked.push((c, score));
                }
            }
        }
        TrafficPackKind::DedicatedTrafficOnly => {
            for c in installed_cars {
                if is_dedicated_traffic_car(c) {
                    picked.push((c, 0));
                }
            }
        }
        TrafficPackKind::KunosZeroMods => {
            for (k_id, _) in KUNOS_LIGHT_TRAFFIC_CARS {
                if let Some(c) = installed_cars.iter().find(|x| x.id == *k_id) {
                    picked.push((c, 0));
                }
            }
        }
        TrafficPackKind::AutoForMap => {}
    }

    picked.sort_by_key(|(_, score)| *score);
    picked.truncate(max_models);

    // Fallback to Kunos light cars if user doesn't have specialized mods installed yet
    let mut used_fallback = false;
    let mut slots: Vec<CarSlot> = picked
        .into_iter()
        .map(|(c, _)| CarSlot {
            car_id: c.id.clone(),
            display_name: format!("{} (Traffic)", c.name),
            skin: String::new(),
            count: 15,
            is_traffic: true,
            ballast_kg: 0,
            restrictor_pct: 0,
            role: if is_bus_car(c) {
                TrafficRole::Bus
            } else if is_truck_car(c) {
                TrafficRole::Truck
            } else if is_taxi_car(c) {
                TrafficRole::Taxi
            } else {
                TrafficRole::Passenger
            },
        })
        .collect();

    if slots.is_empty() {
        used_fallback = true;
        for (k_id, k_name) in KUNOS_LIGHT_TRAFFIC_CARS.iter().take(5) {
            if installed_cars.is_empty() || installed_cars.iter().any(|c| c.id == *k_id) {
                slots.push(CarSlot {
                    car_id: (*k_id).to_string(),
                    display_name: format!("{} (Traffic)", k_name),
                    skin: String::new(),
                    count: 15,
                    is_traffic: true,
                    ballast_kg: 0,
                    restrictor_pct: 0,
                    role: TrafficRole::Passenger,
                });
            }
        }
    }

    if slots.is_empty() && !installed_cars.is_empty() {
        for c in installed_cars.iter().take(4) {
            slots.push(CarSlot {
                car_id: c.id.clone(),
                display_name: format!("{} (Traffic)", c.name),
                skin: String::new(),
                count: 15,
                is_traffic: true,
                ballast_kg: 0,
                restrictor_pct: 0,
                role: TrafficRole::Passenger,
            });
        }
    }

    let note = if used_fallback && effective != TrafficPackKind::KunosZeroMods {
        format!(
            "No specialized mods found for '{}' yet - using {} lightweight Kunos cars (drop an SRP/NoHesi traffic pack archive anytime).",
            effective.title(),
            slots.len()
        )
    } else {
        format!(
            "Pack '{}': auto-selected {} lightweight traffic models (Low-AI).",
            effective.title(),
            slots.len()
        )
    };

    (slots, note)
}

/// Build a strictly-SRP traffic composition with weighted rarity:
/// - Passenger cars (common, ~78-84% of AI slots)
/// - Taxis (uncommon, ~6-8%)
/// - Trucks (rare, exact count 1-2 per model, `MaxOverbooking: 1`, right/middle lanes)
/// - Buses (very rare, exact count 2-3 total, `MaxOverbooking: 1`, right lane)
/// - Street racers (~1 event per 150-200 cars: solo 1 OR pack of 3-5 distinct tuned JDM/SRP cars!)
#[allow(clippy::too_many_arguments)]
pub fn pick_shutoko_exclusive_slots(
    installed_cars: &[CarInfo],
    rare_heavy_vehicles: bool,
    street_racers_enabled: bool,
    racer_pack_min: u32,
    racer_pack_max: u32,
    racer_interval: u32,
    max_active_slots: u32,
    seed: u64,
) -> (Vec<CarSlot>, String) {
    let mut rng = SimpleRng::new(seed);
    let mut passengers: Vec<&CarInfo> = Vec::new();
    let mut taxis: Vec<&CarInfo> = Vec::new();
    let mut trucks: Vec<&CarInfo> = Vec::new();
    let mut buses: Vec<&CarInfo> = Vec::new();
    let mut racers: Vec<&CarInfo> = Vec::new();

    for c in installed_cars {
        if is_srp_traffic_car(c) {
            if is_bus_car(c) {
                buses.push(c);
            } else if is_truck_car(c) {
                trucks.push(c);
            } else if is_taxi_car(c) {
                taxis.push(c);
            } else {
                passengers.push(c);
            }
        } else if is_srp_street_racer_candidate(c) {
            racers.push(c);
        }
    }

    if passengers.len() + taxis.len() + trucks.len() + buses.len() < 3 {
        return (
            Vec::new(),
            "Not enough Shutoko Traffic Pack cars installed (need at least 3 traffic_aegis_* / traffic_isuzu_* / traffic_toyota_* models).".into(),
        );
    }

    rng.shuffle(&mut passengers);
    rng.shuffle(&mut taxis);
    rng.shuffle(&mut trucks);
    rng.shuffle(&mut buses);
    rng.shuffle(&mut racers);

    let mut slots = Vec::new();

    // 1. Common passenger traffic (high weight, distinct models)
    for c in passengers.iter() {
        let base_weight = rng.gen_range(8, 13) as u32;
        slots.push(CarSlot {
            car_id: c.id.clone(),
            display_name: format!("{} (Traffic)", c.name),
            skin: String::new(),
            count: base_weight,
            is_traffic: true,
            ballast_kg: 0,
            restrictor_pct: 0,
            role: TrafficRole::Passenger,
        });
    }

    // 2. Taxis (uncommon — roughly 1/12th of passenger cars)
    for c in taxis.iter().take(2) {
        slots.push(CarSlot {
            car_id: c.id.clone(),
            display_name: format!("{} (Taxi)", c.name),
            skin: String::new(),
            count: 8,
            is_traffic: true,
            ballast_kg: 0,
            restrictor_pct: 0,
            role: TrafficRole::Taxi,
        });
    }

    // 3. Rare trucks (capped exact counts + MaxOverbooking: 1 in extra_cfg.yml)
    let truck_take = if rare_heavy_vehicles { 5 } else { 2 };
    for c in trucks.iter().take(truck_take) {
        let cnt = if rare_heavy_vehicles {
            if c.id.to_lowercase().contains("npr") { 2 } else { 1 }
        } else {
            1
        };
        slots.push(CarSlot {
            car_id: c.id.clone(),
            display_name: format!("{} (Truck)", c.name),
            skin: String::new(),
            count: cnt,
            is_traffic: true,
            ballast_kg: 0,
            restrictor_pct: 0,
            role: TrafficRole::Truck,
        });
    }

    // 4. Very rare buses (2-3 total across the highway)
    let bus_take = if rare_heavy_vehicles { 2 } else { 1 };
    for c in buses.iter().take(bus_take) {
        slots.push(CarSlot {
            car_id: c.id.clone(),
            display_name: format!("{} (Bus)", c.name),
            skin: String::new(),
            count: if buses.len() == 1 && rare_heavy_vehicles { 3 } else { 2 },
            is_traffic: true,
            ballast_kg: 0,
            restrictor_pct: 0,
            role: TrafficRole::Bus,
        });
    }

    // 5. Rare aggressive street racers: default crew of 3-5 DISTINCT tuned JDM/SRP cars
    //    (never just 1 repeated car clone!)
    let mut racer_desc = "disabled".to_string();
    if street_racers_enabled && !racers.is_empty() {
        let min_p = racer_pack_min.clamp(1, 5) as usize;
        let max_p = racer_pack_max.clamp(min_p as u32, 5) as usize;
        let pack_size = rng.gen_range(min_p, max_p);
        let events = (max_active_slots as f32 / racer_interval.clamp(100, 300) as f32)
            .round()
            .max(1.0) as usize;
        let total_racers = (pack_size * events).min(racers.len()).min(6);

        // Deduplicate loosely by prefix+chassis so a crew feels truly varied
        let mut chosen_models: Vec<&CarInfo> = Vec::with_capacity(total_racers);
        let mut used_ids: Vec<String> = Vec::with_capacity(total_racers);
        for c in &racers {
            if chosen_models.len() >= total_racers {
                break;
            }
            let norm = c.id.to_lowercase();
            let base_key = norm
                .replace("_opt", "")
                .replace("_tuned", "")
                .replace("_street", "")
                .replace("_ii_nur", "");
            if used_ids.iter().any(|u| u == &base_key) {
                continue;
            }
            used_ids.push(base_key);
            chosen_models.push(c);
        }
        // Top up if dedup filtered too aggressively
        if chosen_models.len() < total_racers {
            for c in &racers {
                if chosen_models.len() >= total_racers {
                    break;
                }
                if !chosen_models.iter().any(|x| x.id == c.id) {
                    chosen_models.push(c);
                }
            }
        }

        for c in chosen_models {
            slots.push(CarSlot {
                car_id: c.id.clone(),
                display_name: format!("{} (Racer)", c.name),
                skin: String::new(),
                count: 1,
                is_traffic: true,
                ballast_kg: 0,
                restrictor_pct: 0,
                role: TrafficRole::StreetRacer,
            });
        }
        racer_desc = if total_racers == 1 {
            "1 solo".to_string()
        } else {
            format!("crew of {} mixed cars", total_racers)
        };
    }

    let note = format!(
        "Shutoko SRP mix ready: {} cars, {} taxis, {} trucks, {} buses, street racers: {} (random colors /ABAH enabled).",
        passengers.len(),
        taxis.len().min(2),
        trucks.len().min(truck_take),
        buses.len().min(bus_take),
        racer_desc,
    );
    (slots, note)
}

/// Strictly apply the Shutoko-only preset composition (fails loudly if SRP Traffic Pack is not installed).
pub fn apply_shutoko_exclusive_preset(
    profile: &mut ServerProfile,
    installed_cars: &[CarInfo],
    installed_tracks: &[TrackInfo],
    reroll_seed: bool,
) -> Result<String, String> {
    let status = check_shutoko_traffic_installed(installed_cars, installed_tracks);
    if !status.is_traffic_ready() {
        return Err(status.missing_reason());
    }

    if reroll_seed {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos() as u64 ^ d.as_secs().wrapping_mul(31))
            .unwrap_or(1337);
        profile.traffic.variation_seed = nanos.wrapping_add(profile.traffic.variation_seed.wrapping_mul(1_664_525));
    }

    let (slots, note) = pick_shutoko_exclusive_slots(
        installed_cars,
        profile.traffic.rare_heavy_vehicles,
        profile.traffic.street_racers_enabled,
        profile.traffic.street_racer_pack_min,
        profile.traffic.street_racer_pack_max,
        profile.traffic.street_racer_interval,
        profile.traffic.max_active_ai_slots,
        profile.traffic.variation_seed,
    );
    if slots.is_empty() {
        return Err(note);
    }

    profile.traffic.selected_pack = TrafficPackKind::ShutokoTrafficOnly;
    profile.traffic.shutoko_only_strict = true;
    profile.traffic.randomize_ai_colors = true;
    profile.car_slots.retain(|s| !s.is_traffic);
    profile.car_slots.extend(slots);
    Ok(note)
}

/// Replace traffic slots in `profile` with the auto-selected traffic pack, keeping player cars intact.
pub fn apply_traffic_pack_to_profile(
    profile: &mut ServerProfile,
    kind: TrafficPackKind,
    installed_cars: &[CarInfo],
) -> String {
    if kind == TrafficPackKind::ShutokoTrafficOnly {
        let (slots, note) = pick_shutoko_exclusive_slots(
            installed_cars,
            profile.traffic.rare_heavy_vehicles,
            profile.traffic.street_racers_enabled,
            profile.traffic.street_racer_pack_min,
            profile.traffic.street_racer_pack_max,
            profile.traffic.street_racer_interval,
            profile.traffic.max_active_ai_slots,
            profile.traffic.variation_seed,
        );
        if !slots.is_empty() {
            profile.car_slots.retain(|s| !s.is_traffic);
            profile.car_slots.extend(slots);
            profile.traffic.shutoko_only_strict = true;
            profile.traffic.randomize_ai_colors = true;
        }
        return note;
    }
    profile.traffic.shutoko_only_strict = false;
    let (new_traffic, note) = pick_traffic_cars(kind, &profile.track_id, installed_cars);
    profile.car_slots.retain(|s| !s.is_traffic);
    profile.car_slots.extend(new_traffic);
    note
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_car(id: &str, name: &str) -> CarInfo {
        CarInfo {
            id: id.into(),
            name: name.into(),
            brand: String::new(),
            class: String::new(),
            skins: vec!["white".into(), "black".into(), "red".into()],
            tags: Vec::new(),
            online_locked: false,
        }
    }

    #[test]
    fn shutoko_gate_blocks_without_srp_traffic() {
        let cars = vec![
            mk_car("ks_audi_a1s1", "Audi S1"),
            mk_car("nohesi_traffic_toyota_prius", "NoHesi Prius"),
            mk_car("srp_bcnr33_wangan", "R33"),
        ];
        let st = check_shutoko_traffic_installed(&cars, &[]);
        assert!(!st.is_traffic_ready());
        assert_eq!(st.street_racer_count, 1);

        let mut prof = ServerProfile::default();
        assert!(apply_shutoko_exclusive_preset(&mut prof, &cars, &[], false).is_err());
    }

    #[test]
    fn shutoko_preset_builds_rare_heavy_and_street_racers() {
        let cars = vec![
            mk_car("traffic_aegis_toyota_prius", "Prius"),
            mk_car("traffic_toyota_camry", "Camry"),
            mk_car("traffic_aegis_mazda_cx3", "CX-3"),
            mk_car("traffic_aegis_toyota_markii_taxi", "Mark II Taxi"),
            mk_car("traffic_aegis_izuzu_npr", "Isuzu NPR"),
            mk_car("traffic_isuzu_tanker", "Isuzu Tanker"),
            mk_car("traffic_aegis_airport_bus", "Airport Bus"),
            mk_car("srp_bcnr33_wangan", "R33"),
            mk_car("wm_mazda_rx7_fd_rgo", "RX-7"),
            mk_car("ddm_nissan_silvia_s15", "S15"),
            mk_car("bksy_nissan_skyline_r34_vspec", "R34"),
            mk_car("sl_toyota_supra_mkiv_ridox", "Supra"),
        ];
        let st = check_shutoko_traffic_installed(&cars, &[]);
        assert!(st.is_traffic_ready());
        assert_eq!(st.passenger_count, 3);
        assert_eq!(st.taxi_count, 1);
        assert_eq!(st.truck_count, 2);
        assert_eq!(st.bus_count, 1);
        assert_eq!(st.street_racer_count, 5);

        let mut prof = ServerProfile::default();
        prof.traffic.rare_heavy_vehicles = true;
        prof.traffic.street_racers_enabled = true;
        prof.traffic.max_active_ai_slots = 180;
        let msg = apply_shutoko_exclusive_preset(&mut prof, &cars, &[], false).unwrap();
        assert!(msg.contains("Shutoko SRP"));

        let racers: Vec<_> = prof
            .car_slots
            .iter()
            .filter(|s| s.role == TrafficRole::StreetRacer)
            .collect();
        assert!(racers.len() == 1 || (3..=5).contains(&racers.len()));
        assert!(prof.car_slots.iter().any(|s| s.role == TrafficRole::Truck));
        assert!(prof.car_slots.iter().any(|s| s.role == TrafficRole::Bus));
    }
}
