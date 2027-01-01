//! Oyun günlüğündeki ekran görüntülerinin saklanması.

use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::db;
use crate::platform;
use crate::text::folder_stamp;

/// Günlüğe eklenmeye hazır, kopyalanmış görüntü.
#[derive(Debug)]
pub struct Stored {
    pub path: PathBuf,
    pub taken_at: i64,
}

/// Görüntüyü kalitesini bozmadan `dir` klasörüne kopyalar; asıl dosyaya
/// dokunmaz. Çekildiği an olarak dosyanın değiştirilme tarihi alınır.
pub fn import(source: &Path, dir: &Path) -> Result<Stored, String> {
    let name = source.file_name().unwrap_or_default().to_string_lossy();
    let bytes = fs::read(source).map_err(|e| format!("{name} okunamadı: {e}"))?;
    let unsupported = |_| format!("{name} eklenemedi. JPG, PNG veya WebP görüntüsü seçin.");
    let format = image::guess_format(&bytes).map_err(unsupported)?;
    image::load_from_memory_with_format(&bytes, format).map_err(unsupported)?;
    let extension = format.extensions_str().first().copied().unwrap_or("png");

    let modified = fs::metadata(source).and_then(|meta| meta.modified()).ok();
    let taken_at = modified
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or_else(db::now, |elapsed| elapsed.as_secs() as i64);
    let path = write_new(dir, taken_at, extension, &bytes)?;
    Ok(Stored { path, taken_at })
}

/// Panodaki görüntüyü PNG olarak kaydeder.
pub fn save_pixels(
    width: usize,
    height: usize,
    rgba: Vec<u8>,
    dir: &Path,
) -> Result<Stored, String> {
    let failed = || "Panodaki görüntü kaydedilemedi.".to_owned();
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_raw(width as u32, height as u32, rgba)
        .ok_or_else(failed)?
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(|_| failed())?;
    let taken_at = db::now();
    let path = write_new(dir, taken_at, "png", png.get_ref())?;
    Ok(Stored { path, taken_at })
}

pub fn from_clipboard(dir: &Path) -> Result<Stored, String> {
    let image = arboard::Clipboard::new()
        .and_then(|mut clipboard| clipboard.get_image())
        .map_err(|_| {
            format!(
                "Panoda görüntü yok. {} ile bir görüntü alıp yeniden deneyin.",
                platform::SCREENSHOT_KEYS
            )
        })?;
    save_pixels(image.width, image.height, image.bytes.into_owned(), dir)
}

/// Aynı saniyede çekilmiş görüntülerin birbirini ezmemesi için boş ad arar.
fn write_new(dir: &Path, time: i64, extension: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let failed = |error: std::io::Error| format!("Ekran görüntüsü kaydedilemedi: {error}");
    fs::create_dir_all(dir).map_err(failed)?;
    let stamp = folder_stamp(time);
    let mut number = 1;
    loop {
        let suffix = if number == 1 {
            String::new()
        } else {
            format!(" ({number})")
        };
        let path = dir.join(format!("{stamp}{suffix}.{extension}"));
        match File::create_new(&path) {
            Ok(mut file) => {
                if let Err(error) = file.write_all(bytes) {
                    drop(file);
                    let _ = fs::remove_file(&path);
                    return Err(failed(error));
                }
                return Ok(path);
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => number += 1,
            Err(error) => return Err(failed(error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_images_unchanged_without_overwriting() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("görüntüler");
        let first = save_pixels(2, 1, vec![255; 8], &dir).unwrap();
        // Uzantısı yanlış dosya da içeriğinden tanınır.
        let source = temp.path().join("çekim.jpg");
        fs::copy(&first.path, &source).unwrap();
        let (a, b) = (
            import(&source, &dir).unwrap(),
            import(&source, &dir).unwrap(),
        );
        assert_ne!(a.path, b.path);
        assert_eq!(a.path.extension().unwrap(), "png");
        assert_eq!(fs::read(&a.path).unwrap(), fs::read(&source).unwrap());
        assert!((db::now() - a.taken_at).abs() < 60);

        fs::write(&source, "metin").unwrap();
        assert!(import(&source, &dir).unwrap_err().contains("JPG, PNG"));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
    }
}
