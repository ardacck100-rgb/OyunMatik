//! Görselleri arka planda yükleyen ve ekran kartında tutan önbellek.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions, load::SizedTexture};
use image::DynamicImage;
use image::imageops::FilterType;

/// Kapaklar 2:3 oranında, yüksek DPI ekranlarda da net kalacak boyutta tutulur.
pub const COVER_SIZE: [u32; 2] = [400, 600];
const THUMBNAIL_SIZE: [u32; 2] = [480, 270];
const FULL_SIZE: [u32; 2] = [2560, 1440];

/// Görselin hangi boyutta yükleneceği.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scale {
    /// 2:3 kutuyu dolduracak biçimde kırpılır.
    Cover,
    /// 16:9 kutuyu dolduracak biçimde kırpılır.
    Thumbnail,
    /// Kırpılmaz; yalnızca çok büyükse küçültülür.
    Full,
}

impl Scale {
    /// Bellekte tutulan en fazla görsel; görünmeyenlerin en eskisi atılır.
    fn capacity(self) -> usize {
        match self {
            Self::Cover => 150,
            Self::Thumbnail => 100,
            Self::Full => 3,
        }
    }

    fn apply(self, image: &DynamicImage) -> DynamicImage {
        let fill =
            |[width, height]: [u32; 2]| image.resize_to_fill(width, height, FilterType::Triangle);
        match self {
            Self::Cover => fill(COVER_SIZE),
            Self::Thumbnail => fill(THUMBNAIL_SIZE),
            Self::Full if image.width() > FULL_SIZE[0] || image.height() > FULL_SIZE[1] => {
                image.resize(FULL_SIZE[0], FULL_SIZE[1], FilterType::Triangle)
            }
            Self::Full => image.clone(),
        }
    }
}

#[derive(Clone, Copy)]
pub enum Picture {
    Loading,
    Ready(SizedTexture),
    /// Dosya yok ya da okunamıyor.
    Broken,
}

enum Entry {
    Loading,
    Ready {
        texture: TextureHandle,
        last_used: u64,
    },
    Broken,
}

pub struct Images {
    entries: HashMap<Scale, HashMap<PathBuf, Entry>>,
    requests: Sender<(PathBuf, Scale)>,
    results: Receiver<(PathBuf, Scale, Option<ColorImage>)>,
    frame: u64,
}

impl Images {
    pub fn new(ctx: &Context) -> Self {
        let (requests, incoming) = channel::<(PathBuf, Scale)>();
        let (outgoing, results) = channel();
        let ctx = ctx.clone();
        thread::spawn(move || {
            for (path, scale) in incoming {
                let image = load(&path, scale);
                if outgoing.send((path, scale, image)).is_err() {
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

    /// Her karede bir kez çağrılır: hazır görselleri alır, fazlalığı atar.
    pub fn update(&mut self, ctx: &Context) {
        self.frame += 1;
        while let Ok((path, scale, image)) = self.results.try_recv() {
            let entry = match image {
                Some(image) => Entry::Ready {
                    texture: ctx.load_texture(
                        path.to_string_lossy(),
                        image,
                        TextureOptions::LINEAR,
                    ),
                    last_used: self.frame,
                },
                None => Entry::Broken,
            };
            self.entries.entry(scale).or_default().insert(path, entry);
        }
        for (scale, entries) in &mut self.entries {
            evict(entries, scale.capacity(), self.frame);
        }
    }

    /// Görsel hazırsa döndürür; değilse yüklenmesini başlatır.
    pub fn get(&mut self, path: &Path, scale: Scale) -> Picture {
        let entries = self.entries.entry(scale).or_default();
        match entries.get_mut(path) {
            Some(Entry::Ready { texture, last_used }) => {
                *last_used = self.frame;
                Picture::Ready(SizedTexture::from_handle(texture))
            }
            Some(Entry::Loading) => Picture::Loading,
            Some(Entry::Broken) => Picture::Broken,
            None => {
                entries.insert(path.to_path_buf(), Entry::Loading);
                // Yükleyici yalnızca uygulama kapanırken durur.
                let _ = self.requests.send((path.to_path_buf(), scale));
                Picture::Loading
            }
        }
    }
}

fn evict(entries: &mut HashMap<PathBuf, Entry>, capacity: usize, frame: u64) {
    let mut idle: Vec<(u64, PathBuf)> = entries
        .iter()
        .filter_map(|(path, entry)| match entry {
            Entry::Ready { last_used, .. } => Some((*last_used, path.clone())),
            _ => None,
        })
        .collect();
    let excess = idle.len().saturating_sub(capacity);
    if excess == 0 {
        return;
    }
    idle.retain(|(last_used, _)| last_used + 1 < frame);
    idle.sort();
    for (_, path) in idle.into_iter().take(excess) {
        entries.remove(&path);
    }
}

fn load(path: &Path, scale: Scale) -> Option<ColorImage> {
    let image = scale.apply(&open_image(path).ok()?).into_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, &image))
}

/// Türü uzantıdan değil içerikten anlar; `.png` adlı JPEG'ler yaygındır.
pub fn open_image(path: &Path) -> Result<DynamicImage, String> {
    image::ImageReader::open(path)
        .and_then(|reader| reader.with_guessed_format())
        .map_err(|e| e.to_string())?
        .decode()
        .map_err(|e| e.to_string())
}
