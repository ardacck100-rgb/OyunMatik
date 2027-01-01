//! Kapak görsellerini arka planda yükleyen ve ekran kartında tutan önbellek.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use eframe::egui::{ColorImage, Context, TextureHandle, TextureId, TextureOptions};
use image::imageops::FilterType;

/// Kapaklar 2:3 oranında, yüksek DPI ekranlarda da net kalacak boyutta tutulur.
const SIZE: [u32; 2] = [400, 600];
/// Bellekte tutulan en fazla kapak; görünmeyenlerin en eskisi atılır.
const CAPACITY: usize = 150;

enum Entry {
    Loading,
    Ready {
        texture: TextureHandle,
        last_used: u64,
    },
    Failed,
}

pub struct Covers {
    entries: HashMap<PathBuf, Entry>,
    requests: Sender<PathBuf>,
    results: Receiver<(PathBuf, Option<ColorImage>)>,
    frame: u64,
}

impl Covers {
    pub fn new(ctx: &Context) -> Self {
        let (requests, incoming) = channel::<PathBuf>();
        let (outgoing, results) = channel();
        let ctx = ctx.clone();
        thread::spawn(move || {
            for path in incoming {
                let image = load(&path);
                if outgoing.send((path, image)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self {
            entries: HashMap::new(),
            requests,
            results,
            frame: 0,
        }
    }

    /// Her karede bir kez çağrılır: hazır kapakları alır, fazlalığı atar.
    pub fn update(&mut self, ctx: &Context) {
        self.frame += 1;
        while let Ok((path, image)) = self.results.try_recv() {
            let entry = match image {
                Some(image) => Entry::Ready {
                    texture: ctx.load_texture(
                        path.to_string_lossy(),
                        image,
                        TextureOptions::LINEAR,
                    ),
                    last_used: self.frame,
                },
                None => Entry::Failed,
            };
            self.entries.insert(path, entry);
        }
        self.evict();
    }

    fn evict(&mut self) {
        let mut idle: Vec<(u64, PathBuf)> = self
            .entries
            .iter()
            .filter_map(|(path, entry)| match entry {
                Entry::Ready { last_used, .. } => Some((*last_used, path.clone())),
                _ => None,
            })
            .collect();
        let excess = idle.len().saturating_sub(CAPACITY);
        if excess == 0 {
            return;
        }
        idle.retain(|(last_used, _)| last_used + 1 < self.frame);
        idle.sort();
        for (_, path) in idle.into_iter().take(excess) {
            self.entries.remove(&path);
        }
    }

    /// Kapak hazırsa döndürür; değilse yüklenmesini başlatır.
    pub fn get(&mut self, path: &Path) -> Option<TextureId> {
        match self.entries.get_mut(path) {
            Some(Entry::Ready { texture, last_used }) => {
                *last_used = self.frame;
                Some(texture.id())
            }
            Some(_) => None,
            None => {
                self.entries.insert(path.to_path_buf(), Entry::Loading);
                // Yükleyici yalnızca uygulama kapanırken durur.
                let _ = self.requests.send(path.to_path_buf());
                None
            }
        }
    }
}

fn load(path: &Path) -> Option<ColorImage> {
    let image = open_image(path).ok()?;
    let image = image
        .resize_to_fill(SIZE[0], SIZE[1], FilterType::Triangle)
        .into_rgba8();
    Some(ColorImage::from_rgba_unmultiplied(
        [SIZE[0] as usize, SIZE[1] as usize],
        &image,
    ))
}

/// Türü uzantıdan değil içerikten anlar; `.png` adlı JPEG'ler yaygındır.
fn open_image(path: &Path) -> Result<image::DynamicImage, String> {
    image::ImageReader::open(path)
        .and_then(|reader| reader.with_guessed_format())
        .map_err(|e| e.to_string())?
        .decode()
        .map_err(|e| e.to_string())
}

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
        .resize_to_fill(SIZE[0], SIZE[1], FilterType::Lanczos3)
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
        assert!(load(&saved).is_some());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 3);
        assert!(!dir.path().join("1-indirilen-5.png").exists());
        assert!(save_fetched(b"<html>", dir.path(), 2).is_err());
    }
}
