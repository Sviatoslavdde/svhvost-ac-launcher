#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod downloader;
mod generator;
mod hardware;
mod mod_installer;
mod models;
mod network;
mod nohesi_script;
mod presets;
mod runner;
mod scanner;
mod spline_builder;
mod traffic_packs;
mod ui;
mod updater;

use eframe::egui;

const ICON_64_RGBA: &[u8] = include_bytes!("../assets/icon_64.rgba");

fn main() -> eframe::Result<()> {
    let icon = egui::IconData {
        rgba: ICON_64_RGBA.to_vec(),
        width: 64,
        height: 64,
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("AC Server Launcher")
            .with_inner_size([1120.0, 720.0])
            .with_min_inner_size([880.0, 580.0])
            .with_icon(icon)
            .with_drag_and_drop(true),
        ..Default::default()
    };

    eframe::run_native(
        "AC Server Launcher",
        options,
        Box::new(|cc| Ok(Box::new(ui::AcLauncherApp::new(cc)))),
    )
}
