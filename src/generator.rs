use crate::models::{CarInfo, LoadEstimate, ServerEngine, ServerProfile, ServerRuleset, TrafficRole};
use crate::nohesi_script::NO_HESI_OVERTAKE_LUA;
use crate::traffic_packs::SimpleRng;
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

/// Apply a complete 1-click ruleset (No Hesi Full / Photo Cruise / Realistic Race) to the profile.
pub fn apply_ruleset_to_profile(profile: &mut ServerProfile, ruleset: ServerRuleset) {
    profile.photo_friends.ruleset = ruleset;
    match ruleset {
        ServerRuleset::NoHesiFull => {
            profile.damage_multiplier = 0;
            profile.fuel_rate = 0;
            profile.tyre_wear_rate = 0;
            profile.abs_allowed = 2;
            profile.tc_allowed = 2;
            profile.stability_allowed = true;
            profile.autoclutch_allowed = true;
            profile.pickup_mode = true;
            profile.loop_mode = true;
            profile.practice_time_min = 1440;
            profile.photo_friends.enable_photo_mode = true;
            profile.photo_friends.allow_free_camera = true;
            profile.photo_friends.allow_wrong_way = true;
            profile.photo_friends.disable_damage_for_photos = true;
            profile.photo_friends.enable_teleport_to_players = true;
            profile.photo_friends.show_overtake_hud = false;
            profile.photo_friends.nohesi_soft_collisions = true;
            profile.photo_friends.disable_rain_physics = true;
            profile.photo_friends.allow_color_change_everywhere = true;
            profile.photo_friends.force_csp_track_prefix = false;
            profile.photo_friends.welcome_message =
                "NO HESI RULES: no penalties or control locks, 0% damage, 100% grip. F7 for free camera.".into();
            if let Some(nh) = crate::presets::builtin_traffic_presets()
                .into_iter()
                .find(|p| p.id == "shashki_pro")
            {
                let pack = profile.traffic.selected_pack;
                let multi = profile.traffic.auto_multilane_shashki;
                profile.traffic = nh.config;
                profile.traffic.selected_pack = pack;
                profile.traffic.auto_multilane_shashki = multi;
                profile.client_send_interval_hz = nh.recommended_send_hz;
            }
        }
        ServerRuleset::PhotoCruise => {
            profile.damage_multiplier = 0;
            profile.fuel_rate = 0;
            profile.tyre_wear_rate = 0;
            profile.abs_allowed = 2;
            profile.tc_allowed = 2;
            profile.stability_allowed = true;
            profile.autoclutch_allowed = true;
            profile.photo_friends.enable_photo_mode = true;
            profile.photo_friends.allow_free_camera = true;
            profile.photo_friends.allow_wrong_way = true;
            profile.photo_friends.disable_damage_for_photos = true;
            profile.photo_friends.enable_teleport_to_players = true;
            profile.photo_friends.show_overtake_hud = false;
            profile.photo_friends.nohesi_soft_collisions = true;
            profile.photo_friends.allow_color_change_everywhere = true;
            profile.photo_friends.force_csp_track_prefix = false;
            profile.photo_friends.welcome_message =
                "PHOTO CRUISE: F7 free camera, 0% damage, color change anywhere.".into();
            if let Some(photo) = crate::presets::builtin_traffic_presets()
                .into_iter()
                .find(|p| p.id == "photo_cruise")
            {
                let pack = profile.traffic.selected_pack;
                profile.traffic = photo.config;
                profile.traffic.selected_pack = pack;
                profile.client_send_interval_hz = photo.recommended_send_hz;
            }
        }
        ServerRuleset::RealisticRace => {
            profile.damage_multiplier = 50;
            profile.fuel_rate = 100;
            profile.tyre_wear_rate = 100;
            profile.abs_allowed = 1;
            profile.tc_allowed = 1;
            profile.stability_allowed = false;
            profile.autoclutch_allowed = true;
            profile.photo_friends.enable_photo_mode = false;
            profile.photo_friends.disable_damage_for_photos = false;
            profile.photo_friends.allow_wrong_way = false;
            profile.photo_friends.show_overtake_hud = false;
            profile.photo_friends.nohesi_soft_collisions = false;
            profile.photo_friends.disable_rain_physics = false;
            profile.photo_friends.force_csp_track_prefix = false;
            profile.photo_friends.welcome_message =
                "Realistic Race mode: 50% damage, 100% fuel consumption and tyre wear.".into();
        }
    }
}

pub fn script_server_port(profile: &ServerProfile) -> u16 {
    profile.http_port.saturating_add(1)
}

#[derive(Debug, Clone)]
pub struct GeneratedConfigs {
    pub server_cfg_ini: String,
    pub entry_list_ini: String,
    pub extra_cfg_yml: String,
    pub csp_extra_options_ini: String,
    pub mods_manifest_json: String,
    pub friends_readme_txt: String,
    pub active_player_slots: u32,
    pub active_ai_slots: u32,
    pub street_racer_session_ids: Vec<u32>,
    pub police_session_ids: Vec<u32>,
    pub phantom_session_ids: Vec<u32>,
    pub street_racers_settings_json: String,
}

/// Estimate real CPU, RAM, and per-player bandwidth load taking streaming bubble optimization into account.
pub fn estimate_load(profile: &ServerProfile) -> LoadEstimate {
    let players = profile.max_clients.max(1);
    let send_hz = profile.client_send_interval_hz.clamp(10, 60) as f32;

    if !profile.traffic.enabled {
        let cpu = (players as f32 * 0.6 * (send_hz / 18.0)).min(100.0);
        let ram = 180 + players * 12;
        let net = ((players as f32 * 2.2) * (send_hz / 18.0)) as u32;
        return LoadEstimate {
            cpu_pct: cpu,
            ram_mb: ram,
            net_kbps_per_player: net.max(20),
            active_rendered_cars: players,
            verdict: "Minimal load (no traffic)",
            is_safe: true,
        };
    }

    let t = &profile.traffic;
    // With low_cpu_streaming_mode, active rendered/simulated cars are bounded by bubble streaming!
    let effective_active_ai = if t.low_cpu_streaming_mode {
        t.max_active_ai_slots.min(t.target_traffic_count.max(1))
    } else {
        t.target_traffic_count
    };

    let per_player_rendered = if t.low_cpu_streaming_mode {
        t.ai_per_player_active.min(effective_active_ai)
    } else {
        t.target_traffic_count
    };

    let collision_factor = if t.disable_ai_collisions { 0.55 } else { 1.0 };
    let radius_factor = (t.despawn_distance_m as f32 / 550.0).clamp(0.55, 2.2);
    let ai_hz_factor = (t.ai_update_hz.clamp(10, 30) as f32) / 18.0;

    // Virtual pool overhead in AssettoServer is tiny (~0.0025% CPU & ~0.04 MB RAM per virtual spline agent)
    let virtual_pool_cpu = (t.target_traffic_count as f32) * 0.0022;
    let active_sim_cpu = (effective_active_ai as f32) * 0.24 * collision_factor * radius_factor * ai_hz_factor;
    let net_cpu = (players as f32) * (per_player_rendered as f32) * 0.012 * (send_hz / 18.0);

    let cpu_pct = (3.0 + virtual_pool_cpu + active_sim_cpu + net_cpu).clamp(2.0, 100.0);
    let ram_mb = 240
        + players * 14
        + effective_active_ai * 4
        + (t.target_traffic_count as f32 * 0.05) as u32;
    let net_kbps = (35.0 + (per_player_rendered as f32) * 3.1 * (send_hz / 18.0)) as u32;

    let (verdict, is_safe) = if cpu_pct < 45.0 && per_player_rendered <= 90 {
        ("Optimal - Low-AI streaming keeps traffic dense with smooth FPS", true)
    } else if cpu_pct < 68.0 && per_player_rendered <= 120 {
        ("Moderate load - comfortable for most PCs", true)
    } else if cpu_pct < 85.0 {
        ("High load - enable Low-AI Smart Stream or lower AI per player", false)
    } else {
        ("Critical load - enable Low-AI Streaming mode", false)
    };

    LoadEstimate {
        cpu_pct,
        ram_mb,
        net_kbps_per_player: net_kbps,
        active_rendered_cars: players + per_player_rendered,
        verdict,
        is_safe,
    }
}

pub fn build_cm_join_link_for_ip(profile: &ServerProfile, ip: &str) -> String {
    let clean_ip = if ip.trim().is_empty() {
        "127.0.0.1"
    } else {
        ip.trim()
    };
    if profile.password.trim().is_empty() {
        format!(
            "acmanager://race/online/join?ip={}&httpPort={}",
            clean_ip, profile.http_port
        )
    } else {
        format!(
            "acmanager://race/online/join?ip={}&httpPort={}&password={}",
            clean_ip,
            profile.http_port,
            profile.password.trim()
        )
    }
}

pub fn build_cm_join_link(profile: &ServerProfile) -> String {
    build_cm_join_link_for_ip(profile, &profile.photo_friends.public_ip)
}

pub fn collect_required_cars(profile: &ServerProfile) -> Vec<String> {
    let mut set = BTreeSet::new();
    for slot in &profile.car_slots {
        if slot.count > 0 && !slot.car_id.trim().is_empty() {
            if !slot.is_traffic || profile.traffic.enabled {
                set.insert(slot.car_id.trim().to_string());
            }
        }
    }
    if profile.traffic.enabled && profile.traffic.police_enabled {
        for cid in &profile.traffic.police_car_ids {
            if !cid.trim().is_empty() {
                set.insert(cid.trim().to_string());
            }
        }
    }
    if profile.traffic.enabled && profile.traffic.phantoms_enabled {
        for cid in &profile.traffic.phantom_car_ids {
            if !cid.trim().is_empty() {
                set.insert(cid.trim().to_string());
            }
        }
    }
    if set.is_empty() {
        set.insert("abarth500".to_string());
    }
    set.into_iter().collect()
}

pub fn is_police_car_keyword(text: &str) -> bool {
    let l = text.to_lowercase();
    l.contains("police")
        || l.contains("keisatsu")
        || l.contains("patrol")
        || l.contains("sheriff")
        || l.contains("interceptor")
        || l.contains("gendarmerie")
        || l.contains("carabinieri")
        || l.contains("polizei")
}

pub fn select_police_car_id(profile: &ServerProfile, installed_cars: &[CarInfo]) -> String {
    if let Some(c) = installed_cars
        .iter()
        .find(|c| is_police_car_keyword(&c.id) || is_police_car_keyword(&c.name))
    {
        return c.id.clone();
    }
    if let Some(s) = profile
        .car_slots
        .iter()
        .find(|s| is_police_car_keyword(&s.car_id) || is_police_car_keyword(&s.display_name))
    {
        return s.car_id.clone();
    }
    let fast_keywords = [
        "charger", "mustang", "gtr", "skyline", "r34", "r33", "evo", "wrx", "impreza", "crown",
    ];
    if let Some(s) = profile.car_slots.iter().find(|s| {
        !s.is_traffic
            && fast_keywords
                .iter()
                .any(|k| s.car_id.to_lowercase().contains(k))
    }) {
        return s.car_id.clone();
    }
    if let Some(s) = profile
        .car_slots
        .iter()
        .find(|s| !s.is_traffic && !s.car_id.trim().is_empty())
    {
        return s.car_id.clone();
    }
    if let Some(s) = profile
        .car_slots
        .iter()
        .find(|s| s.role == TrafficRole::StreetRacer && !s.car_id.trim().is_empty())
    {
        return s.car_id.clone();
    }
    "ks_nissan_gtr".to_string()
}

/// Select civilian sedan/passenger car IDs for undercover Phantom patrol cars blended into traffic.
pub fn select_phantom_car_ids(profile: &ServerProfile, installed_cars: &[CarInfo]) -> Vec<String> {
    let mut picked = Vec::new();
    for s in &profile.car_slots {
        if s.is_traffic
            && matches!(s.role, TrafficRole::Passenger)
            && !is_police_car_keyword(&s.car_id)
            && !picked.contains(&s.car_id)
        {
            picked.push(s.car_id.clone());
        }
    }
    if picked.is_empty() {
        for c in installed_cars {
            let id = c.id.to_lowercase();
            if (id.contains("traffic") || id.contains("prius") || id.contains("crown") || id.contains("mark"))
                && !id.contains("bus")
                && !id.contains("truck")
                && !id.contains("izuzu")
                && !id.contains("isuzu")
                && !is_police_car_keyword(&id)
                && !picked.contains(&c.id)
            {
                picked.push(c.id.clone());
                if picked.len() >= 4 {
                    break;
                }
            }
        }
    }
    if picked.is_empty() {
        for s in &profile.car_slots {
            if !s.car_id.trim().is_empty() && !picked.contains(&s.car_id) {
                picked.push(s.car_id.clone());
            }
        }
    }
    if picked.is_empty() {
        picked.push("ks_nissan_gtr".to_string());
    }
    picked
}

pub fn generate_all_configs(profile: &ServerProfile) -> GeneratedConfigs {
    generate_all_configs_with_cars(profile, &[])
}

pub fn generate_all_configs_with_cars(
    profile: &ServerProfile,
    installed_cars: &[CarInfo],
) -> GeneratedConfigs {
    let mut cars_set: BTreeSet<String> = collect_required_cars(profile).into_iter().collect();
    let cars_list_initial: Vec<String> = cars_set.iter().cloned().collect();

    // Separate player slots & traffic slots
    let player_slots: Vec<_> = profile
        .car_slots
        .iter()
        .filter(|s| !s.is_traffic && s.count > 0)
        .collect();
    let traffic_slots: Vec<_> = profile
        .car_slots
        .iter()
        .filter(|s| s.is_traffic && s.count > 0)
        .collect();

    // Build deterministically shuffled skin pools per car model so every spawned copy gets a different skin/color!
    let mut rng = SimpleRng::new(profile.traffic.variation_seed.wrapping_add(17));
    let mut skin_pools: HashMap<&str, Vec<String>> = HashMap::new();
    for car in installed_cars {
        if !car.skins.is_empty() {
            let mut list = car.skins.clone();
            rng.shuffle(&mut list);
            skin_pools.insert(car.id.as_str(), list);
        }
    }
    let mut skin_cursors: HashMap<String, usize> = HashMap::new();

    let pick_ai_skin = |car_id: &str,
                        explicit_skin: &str,
                        role: TrafficRole,
                        cursors: &mut HashMap<String, usize>|
     -> String {
        let base_skin = if !explicit_skin.trim().is_empty() {
            explicit_skin.trim().to_string()
        } else if let Some(pool) = skin_pools.get(car_id) {
            let idx = *cursors.get(car_id).unwrap_or(&0);
            cursors.insert(car_id.to_string(), idx + 1);
            pool[idx % pool.len()].clone()
        } else {
            String::new()
        };

        // AssettoServer's CSPDriverOptions.Parse requires `separatorPos > 0` (`<skin>/ABAH`)!
        // Skip tinting on branded taxis/buses/Isekai livery so liveries stay authentic while rotating distinct skins.
        let keep_livery = matches!(role, TrafficRole::Taxi | TrafficRole::Bus)
            || base_skin.eq_ignore_ascii_case("isekai");
        if profile.traffic.randomize_ai_colors
            && !base_skin.is_empty()
            && !base_skin.contains('/')
            && !keep_livery
        {
            format!("{}/ABAH", base_skin)
        } else {
            base_skin
        }
    };

    let mut entry_list = String::new();
    let mut car_idx: u32 = 0;

    // 1. Human player slots
    let mut active_player_slots: u32 = 0;
    if player_slots.is_empty() {
        let fallback_car = cars_list_initial
            .first()
            .map(|s| s.as_str())
            .unwrap_or("abarth500");
        for _ in 0..profile.max_clients.clamp(1, 32) {
            entry_list.push_str(&format!(
                "[CAR_{}]\nMODEL={}\nSKIN=\nSPECTATOR_MODE=0\nDRIVERNAME=\nTEAM=\nGUID=\nBALLAST=0\nRESTRICTOR=0\n\n",
                car_idx, fallback_car
            ));
            car_idx += 1;
            active_player_slots += 1;
        }
    } else {
        for slot in &player_slots {
            for _ in 0..slot.count {
                entry_list.push_str(&format!(
                    "[CAR_{}]\nMODEL={}\nSKIN={}\nSPECTATOR_MODE=0\nDRIVERNAME=\nTEAM=\nGUID=\nBALLAST={}\nRESTRICTOR={}\n\n",
                    car_idx, slot.car_id, slot.skin, slot.ballast_kg, slot.restrictor_pct
                ));
                car_idx += 1;
                active_player_slots += 1;
            }
        }
    }

    // 2. AI Traffic slots (AI=fixed) + dedicated plugin-driven Street Racer, Police & Phantom slots
    let mut active_ai_slots: u32 = 0;
    let mut street_racer_session_ids: Vec<u32> = Vec::new();
    let mut police_session_ids: Vec<u32> = Vec::new();
    let mut phantom_session_ids: Vec<u32> = Vec::new();
    let mut car_overrides: Vec<(String, TrafficRole)> = Vec::new();
    let mut seen_override_models: BTreeSet<String> = BTreeSet::new();

    if profile.traffic.enabled && profile.engine == ServerEngine::AssettoServer {
        // Reserve room inside AC's 250-slot SessionId protocol limit so requested Police/Phantom counts fit cleanly!
        let max_total_ai_budget = 250u32.saturating_sub(active_player_slots);
        let police_want = if profile.traffic.police_enabled {
            profile.traffic.police_count.clamp(1, 100)
        } else {
            0
        };
        let phantom_want = if profile.traffic.phantoms_enabled {
            profile.traffic.phantom_count.clamp(1, 100)
        } else {
            0
        };
        let reserved_law_slots = (police_want + phantom_want).min(max_total_ai_budget);
        let base_target_slots = if profile.traffic.low_cpu_streaming_mode {
            profile
                .traffic
                .max_active_ai_slots
                .min(profile.traffic.target_traffic_count.max(1))
                .clamp(1, 250)
        } else {
            profile.traffic.target_traffic_count.clamp(1, 250)
        };
        let target_slots = base_target_slots.min(max_total_ai_budget.saturating_sub(reserved_law_slots));

        let mut allocated: u32 = 0;
        let use_exact_rare = profile.traffic.rare_heavy_vehicles
            || profile.traffic.street_racers_enabled
            || profile.traffic.shutoko_only_strict;

        if !traffic_slots.is_empty() {
            let mut rare_entries = Vec::new();
            let mut common_entries = Vec::new();
            for s in &traffic_slots {
                if s.role == TrafficRole::StreetRacer && !profile.traffic.street_racers_enabled {
                    continue;
                }
                if use_exact_rare && s.role.is_exact_rare() {
                    rare_entries.push(*s);
                } else {
                    common_entries.push(*s);
                }
            }

            // First reserve exact counts for rare trucks, buses, and plugin-driven street racers
            let mut rare_reserved = 0u32;
            for s in &rare_entries {
                if allocated >= target_slots {
                    break;
                }
                let take = s.count.max(1).min(target_slots.saturating_sub(allocated));
                for _ in 0..take {
                    let skin = pick_ai_skin(&s.car_id, &s.skin, s.role, &mut skin_cursors);
                    if s.role == TrafficRole::StreetRacer {
                        let reserved_guid = 76561199999000001u64 + street_racer_session_ids.len() as u64;
                        entry_list.push_str(&format!(
                            "[CAR_{}]\nMODEL={}\nSKIN={}\nSPECTATOR_MODE=0\nDRIVERNAME=\nTEAM=\nGUID={}\nBALLAST=0\nRESTRICTOR=0\n\n",
                            car_idx, s.car_id, skin, reserved_guid
                        ));
                        street_racer_session_ids.push(car_idx);
                    } else {
                        entry_list.push_str(&format!(
                            "[CAR_{}]\nMODEL={}\nSKIN={}\nSPECTATOR_MODE=0\nDRIVERNAME=\nTEAM=\nGUID=\nBALLAST=0\nRESTRICTOR=0\nAI=fixed\n\n",
                            car_idx, s.car_id, skin
                        ));
                    }
                    car_idx += 1;
                    allocated += 1;
                    rare_reserved += 1;
                    active_ai_slots += 1;
                }
                if s.role != TrafficRole::StreetRacer && seen_override_models.insert(s.car_id.clone())
                {
                    car_overrides.push((s.car_id.clone(), s.role));
                }
            }

            // Distribute remaining slots proportionally across passenger cars & taxis!
            let remaining_budget = target_slots.saturating_sub(rare_reserved);
            if !common_entries.is_empty() && remaining_budget > 0 {
                let total_weight: u32 = common_entries.iter().map(|x| x.count.max(1)).sum::<u32>().max(1);
                let mut common_alloc: u32 = 0;

                for (i, s) in common_entries.iter().enumerate() {
                    let share = if i + 1 == common_entries.len() {
                        remaining_budget.saturating_sub(common_alloc)
                    } else {
                        ((remaining_budget as f32) * (s.count.max(1) as f32 / total_weight as f32))
                            .round() as u32
                    };
                    let count = share.max(if common_alloc < remaining_budget { 1 } else { 0 });
                    for _ in 0..count {
                        if common_alloc >= remaining_budget || allocated >= target_slots {
                            break;
                        }
                        let skin = pick_ai_skin(&s.car_id, &s.skin, s.role, &mut skin_cursors);
                        entry_list.push_str(&format!(
                            "[CAR_{}]\nMODEL={}\nSKIN={}\nSPECTATOR_MODE=0\nDRIVERNAME=\nTEAM=\nGUID=\nBALLAST=0\nRESTRICTOR=0\nAI=fixed\n\n",
                            car_idx, s.car_id, skin
                        ));
                        car_idx += 1;
                        allocated += 1;
                        common_alloc += 1;
                        active_ai_slots += 1;
                    }
                }
            }
        } else {
            // Fallback to player cars if no dedicated traffic car was marked
            let total_weight = cars_list_initial.len().max(1) as u32;
            for (i, car_id) in cars_list_initial.iter().enumerate() {
                let share = if i + 1 == cars_list_initial.len() {
                    target_slots.saturating_sub(allocated)
                } else {
                    ((target_slots as f32) / (total_weight as f32)).round() as u32
                };
                let count = share.max(if allocated < target_slots { 1 } else { 0 });
                for _ in 0..count {
                    if allocated >= target_slots {
                        break;
                    }
                    let skin = pick_ai_skin(car_id, "", TrafficRole::Passenger, &mut skin_cursors);
                    entry_list.push_str(&format!(
                        "[CAR_{}]\nMODEL={}\nSKIN={}\nSPECTATOR_MODE=0\nDRIVERNAME=\nTEAM=\nGUID=\nBALLAST=0\nRESTRICTOR=0\nAI=fixed\n\n",
                        car_idx, car_id, skin
                    ));
                    car_idx += 1;
                    allocated += 1;
                    active_ai_slots += 1;
                }
            }
        }

        // 2b. Optional plugin-driven Police pursuit units (up to 100, capped inside AC's 250-slot limit!)
        if profile.traffic.police_enabled {
            let police_pool: Vec<String> = if !profile.traffic.police_car_ids.is_empty() {
                profile.traffic.police_car_ids.clone()
            } else {
                vec![select_police_car_id(profile, installed_cars)]
            };
            let police_units = profile
                .traffic
                .police_count
                .clamp(1, 100)
                .min(250u32.saturating_sub(car_idx));
            for i in 0..police_units {
                let police_car_id = &police_pool[(i as usize) % police_pool.len()];
                let police_skin_base = installed_cars
                    .iter()
                    .find(|c| &c.id == police_car_id)
                    .and_then(|c| {
                        c.skins
                            .iter()
                            .find(|sk| is_police_car_keyword(sk))
                            .or_else(|| c.skins.first())
                    })
                    .map(|s| s.as_str())
                    .unwrap_or("00_default");
                let use_custom_police_color = !is_police_car_keyword(police_car_id)
                    && !is_police_car_keyword(police_skin_base);
                let police_skin = if use_custom_police_color && !police_skin_base.contains("/ABAH") {
                    format!("{}/ABAH", police_skin_base)
                } else {
                    police_skin_base.to_string()
                };
                let reserved_guid = 76561199999100001u64 + i as u64;
                cars_set.insert(police_car_id.clone());
                entry_list.push_str(&format!(
                    "[CAR_{}]\nMODEL={}\nSKIN={}\nSPECTATOR_MODE=0\nDRIVERNAME=\nTEAM=\nGUID={}\nBALLAST=0\nRESTRICTOR=0\n\n",
                    car_idx, police_car_id, police_skin, reserved_guid
                ));
                police_session_ids.push(car_idx);
                car_idx += 1;
                active_ai_slots += 1;
            }
        }

        // 2c. Optional undercover Phantom patrol units blended into regular traffic!
        if profile.traffic.phantoms_enabled {
            let phantom_pool = if !profile.traffic.phantom_car_ids.is_empty() {
                profile.traffic.phantom_car_ids.clone()
            } else {
                select_phantom_car_ids(profile, installed_cars)
            };
            let phantom_units = profile
                .traffic
                .phantom_count
                .clamp(1, 100)
                .min(250u32.saturating_sub(car_idx));
            for i in 0..phantom_units {
                let p_car_id = &phantom_pool[(i as usize) % phantom_pool.len()];
                let p_skin_base = installed_cars
                    .iter()
                    .find(|c| &c.id == p_car_id)
                    .and_then(|c| c.skins.first())
                    .map(|s| s.as_str())
                    .unwrap_or("00_default");
                let p_skin = if !p_skin_base.contains("/ABAH") {
                    format!("{}/ABAH", p_skin_base)
                } else {
                    p_skin_base.to_string()
                };
                let reserved_guid = 76561199999200001u64 + i as u64;
                cars_set.insert(p_car_id.clone());
                entry_list.push_str(&format!(
                    "[CAR_{}]\nMODEL={}\nSKIN={}\nSPECTATOR_MODE=0\nDRIVERNAME=\nTEAM=\nGUID={}\nBALLAST=0\nRESTRICTOR=0\n\n",
                    car_idx, p_car_id, p_skin, reserved_guid
                ));
                phantom_session_ids.push(car_idx);
                car_idx += 1;
                active_ai_slots += 1;
            }
        }
    }

    let cars_list: Vec<String> = cars_set.into_iter().collect();
    let cars_joined = cars_list.join(";");
    let total_max_clients = active_player_slots.max(profile.max_clients) + active_ai_slots;
    let damage_mult = if profile.photo_friends.enable_photo_mode
        && profile.photo_friends.disable_damage_for_photos
    {
        0
    } else {
        profile.damage_multiplier
    };

    // Keep plain `TRACK=<track_id>` by default! Emitting `csp/<ver>/../H/../<track>` makes
    // AssettoServer embed virtual `H/../` paths and mutate `SURFACE_0` -> `CSPFACE_0` during
    // checksumming, which causes "one of the files doesn't match the server" on CSP v0.3.x.
    // All No Hesi rules already work via `cfg/csp_extra_options.ini` in the welcome message.
    let effective_track_field = if profile.engine == ServerEngine::AssettoServer
        && profile.photo_friends.force_csp_track_prefix
        && profile.photo_friends.csp_min_version > 0
        && !profile.track_id.trim().starts_with("csp/")
    {
        format!(
            "csp/{}/../E/../{}",
            profile.photo_friends.csp_min_version,
            profile.track_id.trim()
        )
    } else {
        profile.track_id.trim().to_string()
    };

    let session_title = match profile.photo_friends.ruleset {
        ServerRuleset::NoHesiFull => "No Hesi Traffic",
        ServerRuleset::PhotoCruise => "Free Roam & Photo",
        ServerRuleset::RealisticRace => "Track Day / Race",
    };

    let server_cfg_ini = format!(
        r#"[SERVER]
NAME={server_name}
CARS={cars}
CONFIG_TRACK={layout}
TRACK={track}
SUN_ANGLE={sun_angle}
PASSWORD={password}
ADMIN_PASSWORD={admin_password}
UDP_PORT={udp_port}
TCP_PORT={tcp_port}
HTTP_PORT={http_port}
MAX_BALLAST_KG=0
QUALIFY_MAX_WAIT_PERC=120
RACE_PIT_WINDOW_START=0
RACE_PIT_WINDOW_END=0
REVERSED_GRID_RACE_POSITIONS=0
LOCKED_ENTRY_LIST=0
PICKUP_MODE_ENABLED={pickup}
LOOP_MODE={loop_mode}
SLEEP_TIME=1
CLIENT_SEND_INTERVAL_HZ={send_hz}
SEND_BUFFER_SIZE=0
RECV_BUFFER_SIZE=0
RACE_OVER_TIME=180
KICK_QUORUM=85
VOTING_QUORUM=80
VOTE_DURATION=20
BLACKLIST_MODE=0
MAX_CONTACTS_PER_KM=-1
START_RULE=0
RACE_GAS_PENALTY_DISABLED=1
FUEL_RATE={fuel_rate}
DAMAGE_MULTIPLIER={damage}
TYRE_WEAR_RATE={tyre_wear}
ALLOWED_TYRES_OUT=-1
ABS_ALLOWED={abs}
TC_ALLOWED={tc}
STABILITY_ALLOWED={stability}
AUTOCLUTCH_ALLOWED={autoclutch}
TYRE_BLANKETS_ALLOWED=1
FORCE_VIRTUAL_MIRROR=0
REGISTER_TO_LOBBY={lobby}
MAX_CLIENTS={max_clients}
UDP_PLUGIN_LOCAL_PORT=0
UDP_PLUGIN_ADDRESS=
AUTH_PLUGIN_ADDRESS=
LEGAL_TYRES=
TIME_OF_DAY_MULT={tod_mult:.2}
NUM_THREADS={threads}
WELCOME_MESSAGE=

[PRACTICE]
NAME={session_title}
TIME={practice_time}
IS_OPEN=1

[DYNAMIC_TRACK]
SESSION_START=100
RANDOMNESS=0
SESSION_TRANSFER=100
LAP_GAIN=10

[WEATHER_0]
GRAPHICS={weather_gfx}
BASE_TEMPERATURE_AMBIENT={temp_amb}
BASE_TEMPERATURE_ROAD={temp_road}
VARIATION_AMBIENT=1
VARIATION_ROAD=1
WIND_BASE_SPEED_MIN={wind_min}
WIND_BASE_SPEED_MAX={wind_max}
WIND_BASE_DIRECTION=30
WIND_VARIATION_DIRECTION=15
"#,
        server_name = profile.server_name,
        cars = cars_joined,
        layout = profile.track_layout,
        track = effective_track_field,
        session_title = session_title,
        sun_angle = profile.weather.sun_angle,
        password = profile.password,
        admin_password = if profile.admin_password.trim().is_empty() {
            "admin123"
        } else {
            profile.admin_password.trim()
        },
        udp_port = profile.udp_port,
        tcp_port = profile.tcp_port,
        http_port = profile.http_port,
        pickup = if profile.pickup_mode { 1 } else { 0 },
        loop_mode = if profile.loop_mode { 1 } else { 0 },
        send_hz = profile.client_send_interval_hz.clamp(10, 60),
        fuel_rate = profile.fuel_rate,
        damage = damage_mult,
        tyre_wear = profile.tyre_wear_rate,
        abs = profile.abs_allowed,
        tc = profile.tc_allowed,
        stability = if profile.stability_allowed { 1 } else { 0 },
        autoclutch = if profile.autoclutch_allowed { 1 } else { 0 },
        lobby = if profile.register_to_lobby { 1 } else { 0 },
        max_clients = total_max_clients,
        tod_mult = profile.weather.time_of_day_mult,
        threads = profile.num_threads.clamp(1, 16),
        practice_time = if profile.practice_time_min == 0 {
            1440
        } else {
            profile.practice_time_min
        },
        weather_gfx = profile.weather.graphics,
        temp_amb = profile.weather.base_temp_ambient,
        temp_road = profile.weather.base_temp_road,
        wind_min = profile.weather.wind_speed_min,
        wind_max = profile.weather.wind_speed_max,
    );

    let network_bubble = if profile.traffic.low_cpu_streaming_mode {
        profile.traffic.despawn_distance_m.clamp(300, 1000)
    } else {
        700
    };
    let outside_hz = if profile.traffic.low_cpu_streaming_mode {
        3
    } else {
        5
    };
    let min_coll_stop = if profile.traffic.disable_ai_collisions { 0 } else { 1 };
    let max_coll_stop = if profile.traffic.disable_ai_collisions { 0 } else { 3 };
    let ignore_obstacles_after = if profile.traffic.disable_ai_collisions { 2 } else { 8 };
    let safe_desc = profile
        .photo_friends
        .welcome_message
        .replace('\'', "")
        .replace('\n', " ");
    let ai_prefix = profile
        .traffic
        .name_prefix
        .trim()
        .replace('"', "")
        .replace('\'', "");
    let ai_prefix = if ai_prefix.is_empty() {
        "Traffic".to_string()
    } else {
        ai_prefix
    };

    // Build verified AssettoServer v0.0.54 `CarSpecificOverrides` for rare trucks, buses & aggressive street racers
    let car_overrides_yaml = if car_overrides.is_empty() {
        "  CarSpecificOverrides: []\n".to_string()
    } else {
        let mut y = String::from("  CarSpecificOverrides:\n");
        for (model, role) in &car_overrides {
            match role {
                TrafficRole::Truck => {
                    y.push_str(&format!(
                        r#"    - Model: {model}
      EngineIdleRpm: 700
      EngineMaxRpm: 3200
      Acceleration: 1.5
      Deceleration: 6.5
      CorneringSpeedFactor: 0.48
      CorneringBrakeDistanceFactor: 3.5
      CorneringBrakeForceFactor: 0.5
      TyreDiameterMeters: 0.85
      MaxOverbooking: 1
      VehicleLengthPreMeters: 4.0
      VehicleLengthPostMeters: 4.0
      MinAiSafetyDistanceMeters: 22
      MaxAiSafetyDistanceMeters: 38
      AllowedLanes:
        - Right
        - Middle
"#,
                        model = model
                    ));
                }
                TrafficRole::Bus => {
                    y.push_str(&format!(
                        r#"    - Model: {model}
      EngineIdleRpm: 650
      EngineMaxRpm: 2800
      Acceleration: 1.1
      Deceleration: 5.5
      CorneringSpeedFactor: 0.42
      CorneringBrakeDistanceFactor: 4.0
      CorneringBrakeForceFactor: 0.45
      TyreDiameterMeters: 0.95
      MaxOverbooking: 1
      VehicleLengthPreMeters: 5.5
      VehicleLengthPostMeters: 5.5
      MinAiSafetyDistanceMeters: 28
      MaxAiSafetyDistanceMeters: 48
      AllowedLanes:
        - Right
"#,
                        model = model
                    ));
                }
                TrafficRole::StreetRacer => {
                    y.push_str(&format!(
                        r#"    - Model: {model}
      EngineIdleRpm: 1100
      EngineMaxRpm: 7600
      Acceleration: 5.5
      Deceleration: 11.0
      CorneringSpeedFactor: 0.95
      CorneringBrakeDistanceFactor: 1.5
      CorneringBrakeForceFactor: 0.85
      TyreDiameterMeters: 0.65
      MaxOverbooking: 1
      VehicleLengthPreMeters: 2.2
      VehicleLengthPostMeters: 2.2
      MinAiSafetyDistanceMeters: 8
      MaxAiSafetyDistanceMeters: 15
      AllowedLanes:
        - Left
"#,
                        model = model
                    ));
                }
                TrafficRole::Passenger | TrafficRole::Taxi => {}
            }
        }
        y
    };

    let enable_plugins_yaml = if !street_racer_session_ids.is_empty()
        || !police_session_ids.is_empty()
        || !phantom_session_ids.is_empty()
    {
        "EnablePlugins:\n  - StreetRacersPlugin"
    } else {
        "EnablePlugins: []"
    };

    // 100% strict schema compatible with AssettoServer v0.0.54+
    let extra_cfg_yml = format!(
        r#"# Generated by AC Server Launcher (Rust) - AssettoServer 0.0.54+ compatible
# Traffic preset: {preset_name}
UseSteamAuth: false
EnableAntiAfk: {anti_afk}
MaxAfkTimeMinutes: 30
MaxPing: 600
MaxPingSeconds: 15
ForceLights: {headlights}
NetworkBubbleDistance: {net_bubble}
OutsideNetworkBubbleRefreshRateHz: {outside_hz}
EnableServerDetails: true
ServerDescription: '{server_desc}'
EnableRealTime: false
EnableWeatherFx: true
LockServerDate: true
EnableAi: {enable_ai}
{enable_plugins}
IgnoreConfigurationErrors:
  MissingCarChecksums: true
  MissingTrackParams: true
  WrongServerDetails: true
  UnsafeAdminWhitelist: true
EnableClientMessages: true
EnableUdpClientMessages: false
EnableCustomUpdate: true
EnableUPnP: false

AiParams:
  PlayerRadiusMeters: {player_radius}
  PlayerPositionOffsetMeters: 150
  PlayerAfkTimeoutSeconds: 180
  MaxPlayerDistanceToAiSplineMeters: 25
  MinSpawnDistancePoints: {min_spawn_pts}
  MaxSpawnDistancePoints: {max_spawn_pts}
  MinAiSafetyDistanceMeters: {min_safe}
  MaxAiSafetyDistanceMeters: {max_safe}
  StateSpawnDistanceMeters: 480
  MinStateDistanceMeters: 100
  SpawnSafetyDistanceToPlayerMeters: {spawn_safe_player}
  MinSpawnProtectionTimeSeconds: 3
  MaxSpawnProtectionTimeSeconds: 6
  MinCollisionStopTimeSeconds: {min_coll_stop}
  MaxCollisionStopTimeSeconds: {max_coll_stop}
  MaxSpeedKph: {max_speed}
  RightLaneOffsetKph: {right_offset}
  MaxSpeedVariationPercent: {speed_var:.2}
  MaxPlayerCount: 0
  HideAiCars: {hide_ai}
  LaneWidthMeters: {lane_width:.2}
  TwoWayTraffic: {two_way}
  WrongWayTraffic: {wrong_way}
  NamePrefix: {prefix}
  IgnoreObstaclesAfterSeconds: {ignore_after}
  SmoothCamber: false
  Debug: false
  AiBehaviorUpdateIntervalHz: 2
  DefaultDeceleration: 9.0
  DefaultAcceleration: 3.0
  MaxAiTargetCount: {target_count}
  AiPerPlayerTargetCount: {per_player}
  SplineHeightOffsetMeters: 0
  CorneringSpeedFactor: 0.72
  CorneringBrakeDistanceFactor: 3
  CorneringBrakeForceFactor: 0.5
  TrafficDensity: 1
  TyreDiameterMeters: 0.65
{car_overrides_yaml}"#,
        preset_name = profile.traffic.preset_name,
        anti_afk = !profile.photo_friends.enable_photo_mode,
        headlights = profile.photo_friends.force_headlights,
        net_bubble = network_bubble,
        outside_hz = outside_hz,
        server_desc = safe_desc,
        enable_ai = profile.traffic.enabled,
        enable_plugins = enable_plugins_yaml,
        player_radius = profile.traffic.player_radius_m.clamp(80, 1000),
        min_spawn_pts = profile.traffic.min_spawn_distance_m.clamp(50, 500),
        max_spawn_pts = profile.traffic.max_spawn_distance_m.clamp(150, 1500),
        min_safe = profile.traffic.min_safety_distance_m.clamp(5, 80),
        max_safe = profile
            .traffic
            .max_safety_distance_m
            .max(profile.traffic.min_safety_distance_m + 5)
            .clamp(10, 150),
        spawn_safe_player = profile.traffic.min_spawn_distance_m.clamp(80, 300),
        min_coll_stop = min_coll_stop,
        max_coll_stop = max_coll_stop,
        max_speed = profile.traffic.max_speed_kph,
        right_offset = profile.traffic.right_lane_offset_kph,
        speed_var = profile.traffic.max_speed_variation_pct.clamp(0.0, 1.0),
        hide_ai = profile.traffic.hide_ai_from_leaderboard,
        lane_width = profile.traffic.lane_width_m,
        two_way = profile.traffic.two_way_traffic,
        wrong_way = profile.photo_friends.allow_wrong_way,
        prefix = ai_prefix,
        ignore_after = ignore_obstacles_after,
        target_count = profile.traffic.target_traffic_count,
        per_player = profile.traffic.ai_per_player_active,
        car_overrides_yaml = car_overrides_yaml,
    );

    let script_port = script_server_port(profile);
    let soft_collisions_block = if profile.photo_friends.nohesi_soft_collisions {
        r#"
[CUSTOM_COLLISIONS]
SOFT_ERP = 0.99
SOFT_CFM = 0.0005
BOUNCE = 0.01
FRICTION = 0.20
INTENSITY = 0.35
MAX_DEPTH = 0.2
"#
    } else {
        ""
    };

    let rain_preview_block = if profile.weather.csp_rain_intensity > 0.01 {
        format!(
            "\n[RAIN_PREVIEW]\nINTENSITY = {:.2}\nREQUIRED = 0\nWITH_PHYSICS = {}\n",
            profile.weather.csp_rain_intensity,
            if profile.photo_friends.disable_rain_physics { 0 } else { 1 }
        )
    } else {
        String::new()
    };

    let mut overtake_script_block = if profile.photo_friends.show_overtake_hud {
        format!(
            "\n; Optional Overtake Score HUD (served by launcher on port {port})\n[SCRIPT_0]\nSCRIPT = 'http://{{ServerIP}}:{port}/nohesi_overtake.lua'\nREQUIRED = 0\n",
            port = script_port
        )
    } else {
        String::new()
    };
    if !police_session_ids.is_empty() || !phantom_session_ids.is_empty() {
        overtake_script_block.push_str(&format!(
            "\n; Police & Phantom Red/Blue Emergency Lightbar Strobes (served on port {port})\n[SCRIPT_1]\nSCRIPT = 'http://{{ServerIP}}:{port}/police_lights.lua'\nREQUIRED = 0\n",
            port = script_port
        ));
    }
    let overtake_script_block = overtake_script_block;

    let no_penalties = profile.photo_friends.ruleset != ServerRuleset::RealisticRace;

    // 100% official Custom Shaders Patch (CSP) server extra options matching No Hesi servers:
    // Eliminates CONTROLS ARE LOCKED penalties, removes 80 km/h pit speed penalty, allows wrong way & color change!
    let csp_extra_options_ini = format!(
        r#"; Generated by AC Server Launcher (Rust)
; Ruleset: {ruleset_title}
; Official Custom Shaders Patch (CSP) options matching No Hesi servers (no penalties/control locks)

[EXTRA_TWEAKS]
CUSTOM_MOTION = 1, SMOOTH, RESET
JUMP_LIMIT = 0.35
JUMP_PAUSE_COLLISIONS_FOR = 5
FORCE_HEADLIGHTS = {headlights}

[CUSTOM_PHYSICS]
REAL_MASS = 1
NEW_MOTION_PREDICTION = 1
YIELDING_COLLIDERS = {yielding}
{soft_collisions}
[PHYSICS_EXPERIMENTS]
EQUALIZE_PITS_CHECK = 1
AWAKE_IN_PITS = 2

[EXTRA_RULES]
ALLOW_WRONG_WAY = {wrong_way}
ENFORCE_BACK_TO_PITS_PENALTY = 0
ENFORCE_BACK_TO_PITS_STOP = 0
NO_BACK_TO_PITS = 0
NO_BACK_TO_PITS_OUTSIDE_OF_PITS = 0
LIMIT_LOCK_CONTROLS_TIME = {lock_cap}
LIMIT_LOCK_CONTROLS_TOTAL_TIME = {lock_cap}
DISABLE_RAIN_PHYSICS = {disable_rain_phys}
DISABLE_AUTOBRAKING = 1
SLIPSTREAM_MULT = 1.25

[PITS_SPEED_LIMITER]
DISABLE_FORCED = 1
KEEP_COLLISIONS = {pit_coll}
SPEED_KMH = {pit_speed}

[EMERGENCY_RESET]
FALL = 5
COLLISION = 3
PENALTY = 0

[CUSTOM_COLOR]
ALLOW_IN_PITS = 1
ALLOW_EVERYWHERE = {color_everywhere}

[EXTRA_DATA]
CAMBER_TOE_STATE = 1
TYRES_BLOWN_STATE = 0
{rain_block}{script_block}"#,
        ruleset_title = profile.photo_friends.ruleset.title(),
        headlights = if profile.photo_friends.force_headlights { 1 } else { 0 },
        yielding = if profile.photo_friends.nohesi_soft_collisions { 1 } else { 0 },
        soft_collisions = soft_collisions_block,
        wrong_way = if profile.photo_friends.allow_wrong_way { 1 } else { 0 },
        lock_cap = if no_penalties { 0 } else { 30 },
        disable_rain_phys = if profile.photo_friends.disable_rain_physics { 1 } else { 0 },
        pit_coll = if profile.photo_friends.allow_car_collisions { 1 } else { 0 },
        pit_speed = if no_penalties { 500 } else { 80 },
        color_everywhere = if profile.photo_friends.allow_color_change_everywhere { 1 } else { 0 },
        rain_block = rain_preview_block,
        script_block = overtake_script_block,
    );

    let join_link = build_cm_join_link(profile);

    let manifest = serde_json::json!({
        "server_name": profile.server_name,
        "profile_name": profile.profile_name,
        "engine": format!("{:?}", profile.engine),
        "track": profile.track_id,
        "layout": profile.track_layout,
        "traffic_preset": profile.traffic.preset_name,
        "traffic_target_pool": profile.traffic.target_traffic_count,
        "traffic_active_per_player": profile.traffic.ai_per_player_active,
        "photo_mode_enabled": profile.photo_friends.enable_photo_mode,
        "free_camera_enabled": profile.photo_friends.allow_free_camera,
        "content_manager_join_link": join_link,
        "mod_download_url": profile.photo_friends.mod_download_url,
        "required_cars": cars_list,
    });
    let mods_manifest_json =
        serde_json::to_string_pretty(&manifest).unwrap_or_else(|_| "{}".to_string());

    let cars_bullets = cars_list
        .iter()
        .map(|c| format!("  - {}", c))
        .collect::<Vec<_>>()
        .join("\n");

    let mod_url_line = if profile.photo_friends.mod_download_url.trim().is_empty() {
        "(mod pack URL not specified)".to_string()
    } else {
        profile.photo_friends.mod_download_url.trim().to_string()
    };

    let friends_readme_txt = format!(
        r#"============================================================
  ASSETTO CORSA - SERVER & PHOTO MODE PACK FOR FRIENDS
============================================================

Server:  {server_name}
Track:   {track} (layout: {layout})
Traffic: {traffic_state} ({traffic_preset})
Weather: {weather_preset}

1) HOW TO JOIN (Content Manager):
   Copy and open this link in your browser or Content Manager:
   {join_link}

2) HOW TO HOST THE SAME SERVER LOCALLY:
   - Extract this folder anywhere on your PC.
   - Run ac-server-launcher.exe (all presets are already saved inside).
   - Point it to your Assetto Corsa and AssettoServer folders.
   - Click "Start Server".

3) PHOTO MODE (F5 / F7 / CSP Photo Mode):
   - Press F7 for free camera (WASD / arrow keys + mouse).
   - Open "Photo Mode" (CSP) on the right sidebar for depth of field and filters.
   - Wrong way allowed, zero damage/penalties, player teleport enabled.

4) REQUIRED MODS:
   Mod pack URL: {mod_url}
   Track: {track}
   Cars ({car_count}):
{cars_bullets}
"#,
        server_name = profile.server_name,
        track = profile.track_id,
        layout = if profile.track_layout.is_empty() {
            "default"
        } else {
            &profile.track_layout
        },
        traffic_state = if profile.traffic.enabled {
            format!(
                "Enabled - pool {} cars (Smart Stream: {} active near player)",
                profile.traffic.target_traffic_count, profile.traffic.ai_per_player_active
            )
        } else {
            "Disabled".to_string()
        },
        traffic_preset = profile.traffic.preset_name,
        weather_preset = profile.weather.preset_name,
        join_link = join_link,
        mod_url = mod_url_line,
        car_count = cars_list.len(),
        cars_bullets = cars_bullets,
    );

    let street_racers_settings_json = serde_json::to_string_pretty(&serde_json::json!({
        "Enabled": profile.traffic.street_racers_enabled && !street_racer_session_ids.is_empty(),
        "SlotSessionIds": street_racer_session_ids,
        "NamePrefix": "Street Racer",
        "PoliceEnabled": profile.traffic.police_enabled && !police_session_ids.is_empty(),
        "PoliceSessionIds": police_session_ids,
        "PoliceNamePrefix": "Police Unit",
        "PhantomEnabled": profile.traffic.phantoms_enabled && !phantom_session_ids.is_empty(),
        "PhantomSessionIds": phantom_session_ids,
        "PhantomNamePrefix": "Phantom",
        "PoliceTriggerSpeedKph": 100.0,
        "PoliceTriggerDistanceMeters": 150.0,
        "PoliceMaxSpeedKph": 218.0,
        "MinSpeedKph": 135.0,
        "MaxSpeedKph": 260.0,
        "RespawnBehindMeters": 130.0,
        "MaxBehindMeters": 235.0,
        "MaxAheadMeters": 380.0,
        "CrewSpreadMeters": 24.0,
        "LaneWidthMeters": profile.traffic.lane_width_m,
        "RandomizeColors": profile.traffic.randomize_ai_colors,
        "HideNametags": profile.traffic.hide_ai_from_leaderboard
    }))
    .unwrap_or_else(|_| "{}".to_string());

    GeneratedConfigs {
        server_cfg_ini,
        entry_list_ini: entry_list,
        extra_cfg_yml,
        csp_extra_options_ini,
        mods_manifest_json,
        friends_readme_txt,
        active_player_slots,
        active_ai_slots,
        street_racer_session_ids,
        police_session_ids,
        phantom_session_ids,
        street_racers_settings_json,
    }
}

/// Embedded compiled AssettoServer v0.0.54 StreetRacersPlugin (weaving + pack pacing + respawn behind player).
const STREET_RACERS_PLUGIN_DLL: &[u8] = include_bytes!("../assets/StreetRacersPlugin.dll");

/// Write generated configs into `<server_dir>/cfg/` and deploy `StreetRacersPlugin.dll` when enabled.
#[allow(dead_code)]
pub fn write_configs_to_server_dir(profile: &ServerProfile) -> Result<(PathBuf, GeneratedConfigs), String> {
    write_configs_to_server_dir_with_cars(profile, &[])
}

pub fn write_configs_to_server_dir_with_cars(
    profile: &ServerProfile,
    installed_cars: &[CarInfo],
) -> Result<(PathBuf, GeneratedConfigs), String> {
    let base = if profile.server_dir.trim().is_empty() {
        crate::presets::data_dir().join("generated_server")
    } else {
        PathBuf::from(profile.server_dir.trim())
    };
    let cfg_dir = base.join("cfg");
    fs::create_dir_all(&cfg_dir).map_err(|e| format!("Failed to create cfg folder: {}", e))?;

    let generated = generate_all_configs_with_cars(profile, installed_cars);

    fs::write(cfg_dir.join("server_cfg.ini"), &generated.server_cfg_ini)
        .map_err(|e| format!("Failed to write server_cfg.ini: {}", e))?;
    fs::write(cfg_dir.join("entry_list.ini"), &generated.entry_list_ini)
        .map_err(|e| format!("Failed to write entry_list.ini: {}", e))?;
    fs::write(cfg_dir.join("extra_cfg.yml"), &generated.extra_cfg_yml)
        .map_err(|e| format!("Failed to write extra_cfg.yml: {}", e))?;
    fs::write(
        cfg_dir.join("csp_extra_options.ini"),
        &generated.csp_extra_options_ini,
    )
    .map_err(|e| format!("Failed to write csp_extra_options.ini: {}", e))?;
    let _ = fs::write(cfg_dir.join("nohesi_overtake.lua"), NO_HESI_OVERTAKE_LUA);
    fs::write(base.join("mods_manifest.json"), &generated.mods_manifest_json)
        .map_err(|e| format!("Failed to write mods_manifest.json: {}", e))?;

    // Deploy / update StreetRacersPlugin when racers, police, or phantoms are enabled
    let plugin_dir = base.join("plugins").join("StreetRacersPlugin");
    if !generated.street_racer_session_ids.is_empty()
        || !generated.police_session_ids.is_empty()
        || !generated.phantom_session_ids.is_empty()
    {
        fs::create_dir_all(&plugin_dir)
            .map_err(|e| format!("Failed to create StreetRacersPlugin folder: {}", e))?;
        fs::write(
            plugin_dir.join("StreetRacersPlugin.dll"),
            STREET_RACERS_PLUGIN_DLL,
        )
        .map_err(|e| format!("Failed to write StreetRacersPlugin.dll: {}", e))?;
        fs::write(
            plugin_dir.join("settings.json"),
            &generated.street_racers_settings_json,
        )
        .map_err(|e| format!("Failed to write StreetRacersPlugin settings.json: {}", e))?;
    }

    Ok((cfg_dir, generated))
}

/// Export a self-contained portable Friend Pack (launcher .exe + preset + cfg/ + README + join link)
/// so the user can zip the folder and send it to friends!
pub fn export_friend_pack(profile: &ServerProfile, target_dir: &Path) -> Result<PathBuf, String> {
    let pack_dir = target_dir.join("AC_Friend_Server_Pack");
    let cfg_dir = pack_dir.join("cfg");
    let data_dir = pack_dir.join("ac_launcher_data");
    let profiles_dir = data_dir.join("profiles");

    fs::create_dir_all(&cfg_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&profiles_dir).map_err(|e| e.to_string())?;

    let generated = generate_all_configs(profile);
    fs::write(cfg_dir.join("server_cfg.ini"), &generated.server_cfg_ini)
        .map_err(|e| e.to_string())?;
    fs::write(cfg_dir.join("entry_list.ini"), &generated.entry_list_ini)
        .map_err(|e| e.to_string())?;
    fs::write(cfg_dir.join("extra_cfg.yml"), &generated.extra_cfg_yml)
        .map_err(|e| e.to_string())?;
    fs::write(
        cfg_dir.join("csp_extra_options.ini"),
        &generated.csp_extra_options_ini,
    )
    .map_err(|e| e.to_string())?;
    fs::write(pack_dir.join("mods_manifest.json"), &generated.mods_manifest_json)
        .map_err(|e| e.to_string())?;
    fs::write(
        pack_dir.join("README_FOR_FRIENDS.txt"),
        &generated.friends_readme_txt,
    )
    .map_err(|e| e.to_string())?;
    fs::write(pack_dir.join("JOIN_LINK.txt"), build_cm_join_link(profile))
        .map_err(|e| e.to_string())?;

    // Save a portable profile without machine-specific local paths so friends auto-detect their own AC folder
    let mut friend_profile = profile.clone();
    friend_profile.ac_root_dir.clear();
    friend_profile.server_dir.clear();
    let json = serde_json::to_string_pretty(&friend_profile).map_err(|e| e.to_string())?;
    fs::write(data_dir.join("last_profile.json"), &json).map_err(|e| e.to_string())?;
    fs::write(profiles_dir.join("friend_preset.json"), &json).map_err(|e| e.to_string())?;

    // Copy current launcher executable into the portable friend pack!
    if let Ok(exe_path) = std::env::current_exe() {
        let exe_name = exe_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("ac-server-launcher.exe");
        let _ = fs::copy(&exe_path, pack_dir.join(exe_name));
    }

    Ok(pack_dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets::builtin_traffic_presets;

    #[test]
    fn ultra_3000_traffic_stays_safe_with_smart_stream() {
        let mut profile = ServerProfile::default();
        let presets = builtin_traffic_presets();
        let ultra = presets
            .into_iter()
            .find(|p| p.id == "ultra_3000_zerolag")
            .expect("ultra 3000 preset must exist");
        profile.traffic = ultra.config;
        profile.client_send_interval_hz = ultra.recommended_send_hz;

        let load = estimate_load(&profile);
        assert!(load.is_safe, "3000 smart stream should be safe: {:?}", load);
        assert!(load.cpu_pct < 50.0, "CPU should stay low: {}", load.cpu_pct);

        let cfgs = generate_all_configs(&profile);
        assert!(cfgs.extra_cfg_yml.contains("MaxAiTargetCount: 3000"));
        assert!(cfgs.extra_cfg_yml.contains("AiPerPlayerTargetCount: 85"));
        assert!(cfgs.active_ai_slots <= 150);
        assert!(cfgs.csp_extra_options_ini.contains("ALLOW_WRONG_WAY = 1"));
        assert!(cfgs.csp_extra_options_ini.contains("LIMIT_LOCK_CONTROLS_TIME = 0"));
        assert!(cfgs.csp_extra_options_ini.contains("SPEED_KMH = 500"));
        assert!(cfgs.csp_extra_options_ini.contains("YIELDING_COLLIDERS = 1"));
        assert!(!cfgs.csp_extra_options_ini.contains("nohesi_overtake.lua"));
        assert!(cfgs.server_cfg_ini.contains("RACE_GAS_PENALTY_DISABLED=1"));
        assert!(cfgs.server_cfg_ini.contains("TIME=1440"));
        assert!(cfgs
            .server_cfg_ini
            .contains(&format!("TRACK={}", profile.track_id)));
        assert!(!cfgs.server_cfg_ini.contains("../H/../"));
        assert!(!cfgs.server_cfg_ini.contains("TRACK=csp/"));
    }

    #[test]
    fn legacy_profile_with_use_csp_track_prefix_resets_to_plain_track() {
        let mut val = serde_json::to_value(ServerProfile::default()).unwrap();
        let pf = val
            .get_mut("photo_friends")
            .and_then(|v| v.as_object_mut())
            .unwrap();
        pf.remove("force_csp_track_prefix");
        pf.insert("use_csp_track_prefix".into(), serde_json::json!(true));
        let legacy_json = serde_json::to_string(&val).unwrap();

        let mut loaded: ServerProfile = serde_json::from_str(&legacy_json).unwrap();
        assert!(!loaded.photo_friends.force_csp_track_prefix);

        loaded.track_id = "shuto_revival_project_beta".into();
        loaded.track_layout = "main_layout".into();
        apply_ruleset_to_profile(&mut loaded, ServerRuleset::NoHesiFull);
        let cfgs = generate_all_configs(&loaded);
        assert!(cfgs
            .server_cfg_ini
            .contains("TRACK=shuto_revival_project_beta\n"));
        assert!(!cfgs.server_cfg_ini.contains("../H/../"));
    }

    #[test]
    fn shutoko_configs_emit_distinct_skins_abah_and_car_overrides() {
        use crate::traffic_packs::apply_shutoko_exclusive_preset;

        let mk = |id: &str, name: &str, skins: Vec<&str>| CarInfo {
            id: id.into(),
            name: name.into(),
            brand: String::new(),
            class: String::new(),
            skins: skins.into_iter().map(String::from).collect(),
            tags: Vec::new(),
            online_locked: false,
        };
        let cars = vec![
            mk(
                "traffic_aegis_toyota_prius",
                "Prius",
                vec!["Barcelona Red Metallic", "Black", "Super White"],
            ),
            mk(
                "traffic_toyota_camry",
                "Camry",
                vec!["generated-1", "generated-2", "generated-3"],
            ),
            mk(
                "traffic_aegis_toyota_markii_taxi",
                "Mark II Taxi",
                vec!["vacant_1", "occupied_1"],
            ),
            mk(
                "traffic_aegis_izuzu_npr",
                "Isuzu NPR",
                vec!["white", "blue", "Isekai"],
            ),
            mk("traffic_aegis_airport_bus", "Airport Bus", vec!["1", "2", "3"]),
            mk(
                "srp_bcnr33_wangan",
                "R33 Wangan",
                vec!["1_GV1_Black_Pearl", "3_BT2_Champion_Blue"],
            ),
            mk("wm_mazda_rx7_fd_rgo", "RX-7 RGO", vec!["yellow", "red"]),
            mk("ddm_nissan_silvia_s15", "S15", vec!["white", "blue"]),
            mk("bksy_nissan_skyline_r34_vspec", "R34", vec!["bayside"]),
        ];

        let mut profile = ServerProfile::default();
        let shutoko = builtin_traffic_presets()
            .into_iter()
            .find(|p| p.id == "shutoko_exclusive")
            .unwrap();
        profile.traffic = shutoko.config;
        profile.traffic.max_active_ai_slots = 40;
        apply_shutoko_exclusive_preset(&mut profile, &cars, &[], false).unwrap();

        let cfgs = generate_all_configs_with_cars(&profile, &cars);
        assert!(cfgs.entry_list_ini.contains("Barcelona Red Metallic/ABAH"));
        assert!(cfgs.entry_list_ini.contains("Super White/ABAH"));
        assert!(!cfgs.entry_list_ini.contains("SKIN=/ABAH"));
        assert!(!cfgs.entry_list_ini.contains("SKIN=vacant_1/ABAH")); // taxi livery preserved
        assert!(!cfgs.entry_list_ini.contains("SKIN=1/ABAH")); // bus livery preserved
        assert!(!cfgs.entry_list_ini.contains("SKIN=Isekai/ABAH")); // Isekai truck livery preserved
        assert!(cfgs.extra_cfg_yml.contains("CarSpecificOverrides:"));
        assert!(cfgs.extra_cfg_yml.contains("Model: traffic_aegis_izuzu_npr"));
        assert!(cfgs.extra_cfg_yml.contains("Model: traffic_aegis_airport_bus"));
        assert!(cfgs.extra_cfg_yml.contains("MaxOverbooking: 1"));
        assert!(cfgs.extra_cfg_yml.contains("MaxSpeedVariationPercent: 0.45"));
        assert!(cfgs.extra_cfg_yml.contains("StreetRacersPlugin"));
        assert!(cfgs.entry_list_ini.contains("GUID=76561199999000001"));
        assert!(!cfgs.street_racer_session_ids.is_empty());
        assert!(cfgs.street_racers_settings_json.contains("\"Enabled\": true"));
    }

    #[test]
    fn police_toggle_works_independently_of_street_racers() {
        let mut profile = ServerProfile::default();
        profile.traffic.street_racers_enabled = false;
        profile.traffic.police_enabled = true;
        profile.traffic.police_count = 2;
        profile.traffic.phantoms_enabled = true;
        profile.traffic.phantom_count = 2;

        let cfgs = generate_all_configs_with_cars(&profile, &[]);
        assert_eq!(cfgs.police_session_ids.len(), 2);
        assert_eq!(cfgs.phantom_session_ids.len(), 2);
        assert!(cfgs.street_racer_session_ids.is_empty());
        assert!(cfgs.entry_list_ini.contains("GUID=76561199999100001"));
        assert!(cfgs.entry_list_ini.contains("GUID=76561199999200001"));
        assert!(cfgs.extra_cfg_yml.contains("EnablePlugins:\n  - StreetRacersPlugin"));
        assert!(cfgs.csp_extra_options_ini.contains("police_lights.lua"));
        assert!(cfgs.street_racers_settings_json.contains("\"PoliceEnabled\": true"));
        assert!(cfgs.street_racers_settings_json.contains("\"PhantomEnabled\": true"));
        assert!(cfgs.street_racers_settings_json.contains("\"PoliceTriggerSpeedKph\": 100.0"));
        assert!(cfgs.street_racers_settings_json.contains("\"Enabled\": false"));
    }

    #[test]
    fn custom_police_and_phantom_cars_rotate_across_units() {
        let mut profile = ServerProfile::default();
        profile.traffic.police_enabled = true;
        profile.traffic.police_count = 3;
        profile.traffic.police_car_ids = vec!["my_cop_charger".into(), "my_cop_gtr".into()];
        profile.traffic.phantoms_enabled = true;
        profile.traffic.phantom_count = 2;
        profile.traffic.phantom_car_ids = vec!["my_phantom_crown".into()];

        let cfgs = generate_all_configs_with_cars(&profile, &[]);
        assert_eq!(cfgs.police_session_ids.len(), 3);
        assert_eq!(cfgs.phantom_session_ids.len(), 2);
        assert!(cfgs.entry_list_ini.contains("MODEL=my_cop_charger"));
        assert!(cfgs.entry_list_ini.contains("MODEL=my_cop_gtr"));
        assert!(cfgs.entry_list_ini.contains("MODEL=my_phantom_crown"));
        let req = collect_required_cars(&profile);
        assert!(req.contains(&"my_cop_charger".to_string()));
        assert!(req.contains(&"my_phantom_crown".to_string()));
    }

    #[test]
    fn supports_up_to_100_police_units_within_ac_slot_limit() {
        let mut profile = ServerProfile::default();
        profile.max_clients = 8;
        profile.traffic.police_enabled = true;
        profile.traffic.police_count = 100;
        profile.traffic.phantoms_enabled = true;
        profile.traffic.phantom_count = 50;

        let cfgs = generate_all_configs_with_cars(&profile, &[]);
        assert_eq!(cfgs.police_session_ids.len(), 100);
        assert_eq!(cfgs.phantom_session_ids.len(), 50);
        assert!(cfgs.active_player_slots + cfgs.active_ai_slots <= 250);
    }

    #[test]
    fn leaves_legal_tyres_empty_and_syncs_auto_police_into_cars_list() {
        let auto_cop = CarInfo {
            id: "srp_auto_interceptor".into(),
            name: "SRP Auto Interceptor".into(),
            brand: String::new(),
            class: String::new(),
            skins: vec!["police_black".into()],
            tags: Vec::new(),
            online_locked: false,
        };
        let mut profile = ServerProfile::default();
        profile.traffic.police_enabled = true;
        profile.traffic.police_count = 2;
        profile.traffic.police_car_ids.clear();

        let cfgs = generate_all_configs_with_cars(&profile, &[auto_cop]);
        assert!(cfgs.server_cfg_ini.contains("LEGAL_TYRES=\n"));
        assert!(cfgs.entry_list_ini.contains("MODEL=srp_auto_interceptor"));
        assert!(cfgs.server_cfg_ini.contains("srp_auto_interceptor"));
    }
}
