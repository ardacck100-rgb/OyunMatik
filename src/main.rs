// Yayın sürümünde arkada konsol penceresi açılmasın.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod artwork;
mod backup;
mod covers;
mod db;
mod events;
mod folders;
mod http;
mod images;
mod itad;
mod journal;
mod money;
mod monitor;
mod platform;
mod playtime;
mod prices;
mod save_finder;
mod scan;
mod screenshots;
mod shops;
mod stats;
mod steam_store;
mod text;
mod ui;
mod update;
mod worker;

use std::path::PathBuf;
use std::time::Duration;

use eframe::egui;

use platform::{autostart, instance};

const APP_NAME: &str = "Oyun Merkezi";
/// Güncellemeden sonra eski sürümün kapanması için tanınan süre
const OLD_VERSION_WAIT: Duration = Duration::from_secs(60);

fn main() {
    if let Err(message) = run() {
        // Linux'ta iletişim penceresini gösterecek program kurulu olmayabilir.
        eprintln!("Oyun Merkezi açılamadı. {message}");
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title(APP_NAME)
            .set_description(format!("Oyun Merkezi açılamadı.\n\n{message}"))
            .show();
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let has_flag = |flag: &str| std::env::args().any(|arg| arg == flag);
    let background = has_flag(platform::BACKGROUND_FLAG);
    let updated = has_flag(update::UPDATED_FLAG);
    let wait = if updated {
        OLD_VERSION_WAIT
    } else {
        Duration::ZERO
    };
    let Some(instance) = instance::acquire(!background, wait) else {
        return Ok(()); // Uygulama zaten çalışıyor.
    };
    update::clean_up();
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
            let mut app = app::App::new(&cc.egui_ctx, databases, data_dir, instance, background);
            if updated {
                app.show_updated();
            }
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| format!("Pencere oluşturulamadı: {e}"))
}

fn data_dir() -> Result<PathBuf, String> {
    let dir = folders::data_dir().ok_or("Kullanıcı klasörünüz bulunamadı.")?;
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Veri klasörü oluşturulamadı: {} ({e})", dir.display()))?;
    Ok(dir)
}
