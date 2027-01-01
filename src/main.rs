// Yayın sürümünde arkada konsol penceresi açılmasın.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod artwork;
mod autostart;
mod backup;
mod covers;
mod db;
mod events;
mod folders;
mod http;
mod images;
mod instance;
mod itad;
mod journal;
mod launch;
mod money;
mod monitor;
mod playtime;
mod prices;
mod scan;
mod screenshots;
mod text;
mod tray;
mod ui;
mod worker;

use std::path::PathBuf;

use eframe::egui;

const APP_NAME: &str = "Oyun Merkezi";

fn main() {
    if let Err(message) = run() {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title(APP_NAME)
            .set_description(format!("Oyun Merkezi açılamadı.\n\n{message}"))
            .show();
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let background = std::env::args().any(|arg| arg == autostart::BACKGROUND_FLAG);
    let Some(instance) = instance::acquire(!background) else {
        return Ok(()); // Uygulama zaten çalışıyor.
    };
    autostart::repair();
    let data_dir = data_dir()?;
    let open_db = || db::Db::open(&data_dir.join("oyunmerkezi.db")).map_err(|e| e.to_string());
    let databases = app::Databases {
        ui: open_db()?,
        backups: open_db()?,
        prices: open_db()?,
        covers: open_db()?,
        playtime: open_db()?,
    };
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"))
        .map_err(|e| e.to_string())?;

    let mut viewport = egui::ViewportBuilder::default()
        .with_icon(icon)
        .with_inner_size([1240.0, 780.0])
        .with_min_inner_size([900.0, 560.0]);
    if background {
        // eframe ilk karede pencereyi mutlaka gösterir; `App` hemen gizler.
        // O an ekranda belirmemesi için pencere görünmeyen bir yerde açılır.
        viewport = viewport.with_position([-32000.0, -32000.0]);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        APP_NAME,
        options,
        Box::new(|cc| {
            let app = app::App::new(&cc.egui_ctx, databases, data_dir, instance, background);
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| format!("Pencere oluşturulamadı: {e}"))
}

/// Veritabanı ve kapakların tutulduğu klasör: `%LOCALAPPDATA%\OyunMerkezi`.
fn data_dir() -> Result<PathBuf, String> {
    let base = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA klasörü bulunamadı.")?;
    let dir = PathBuf::from(base).join("OyunMerkezi");
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Veri klasörü oluşturulamadı: {} ({e})", dir.display()))?;
    Ok(dir)
}
