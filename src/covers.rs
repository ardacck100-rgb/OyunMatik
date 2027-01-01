//! Seçilen ve indirilen kapakların uygulamanın klasöründe saklanması.

use std::path::{Path, PathBuf};

use image::imageops::FilterType;

use crate::images::{COVER_SIZE, open_image};

/// Seçilen görseli uygulamanın klasörüne küçültülmüş olarak kopyalar; böylece
/// kullanıcı asıl dosyayı taşısa da kapak kalır.
pub fn import(source: &Path, covers_dir: &Path, game_id: i64) -> Result<PathBuf, String> {
    let image = open_image(source)
        .map_err(|_| "Görsel okunamadı. JPG, PNG veya WebP dosyası seçin.".to_owned())?;
    save(&image, covers_dir, &format!("{game_id}-"))
}

/// İndirilen kapağı kaydeder; oyunun önceki indirilmiş kapağını siler.
pub fn save_fetched(bytes: &[u8], covers_dir: &Path, game_id: i64) -> Result<PathBuf, String> {
    let image = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    let prefix = format!("{game_id}-indirilen-");
    let old = std::fs::read_dir(covers_dir)
        .into_iter()
        .flatten()
        .flatten();
    for file in old.filter(|file| file.file_name().to_string_lossy().starts_with(&prefix)) {
        let _ = std::fs::remove_file(file.path());
    }
    save(&image, covers_dir, &prefix)
}

fn save(image: &image::DynamicImage, dir: &Path, prefix: &str) -> Result<PathBuf, String> {
    let image = image
        .resize_to_fill(COVER_SIZE[0], COVER_SIZE[1], FilterType::Lanczos3)
        .into_rgba8();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis());
    let target = dir.join(format!("{prefix}{stamp}.png"));
    std::fs::create_dir_all(dir)
        .map_err(|e| e.to_string())
        .and_then(|()| image.save(&target).map_err(|e| e.to_string()))
        .map_err(|e| format!("Kapak kaydedilemedi: {e}"))?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fetched_cover_replaces_only_its_own_predecessor() {
        let dir = tempfile::tempdir().unwrap();
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(30, 40)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        std::fs::write(dir.path().join("1-5.png"), "elle").unwrap();
        std::fs::write(dir.path().join("1-indirilen-5.png"), "eski").unwrap();
        std::fs::write(dir.path().join("11-indirilen-5.png"), "başka").unwrap();
        let saved = save_fetched(png.get_ref(), dir.path(), 1).unwrap();
        assert!(open_image(&saved).is_ok());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 3);
        assert!(!dir.path().join("1-indirilen-5.png").exists());
        assert!(save_fetched(b"<html>", dir.path(), 2).is_err());
    }
}
