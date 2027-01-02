//! Kapağı olmayan oyunların kapağını internetten indiren iş parçacığı.
//!
//! Steam oyunlarında oyunun kendi kapağı, Epic oyunlarında Epic'in katalogunda
//! yazan görsel kullanılır. İkisi de yoksa Steam mağazasında adı birebir
//! eşleşen oyun aranır; yanlış kapak göstermektense ad yazan kutu kalır.

use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use ureq::Agent;

use crate::covers;
use crate::db::{Db, MissingCover, Source};
use crate::http;
use crate::text::fold;

const MAX_IMAGE_BYTES: u64 = 25 * 1024 * 1024;
/// Mağazaları art arda istekle yormamak için oyunlar arasındaki bekleme.
const PAUSE: Duration = Duration::from_millis(300);

/// Kapakları `dir` klasörüne indirir. Dönen kanala her yazıldığında eksik
/// kapaklara bakılır; yeni kapak gelince `report` çağrılır.
pub fn start(db: Db, dir: PathBuf, report: impl Fn() + Send + 'static) -> Sender<()> {
    let (sender, wakeups) = channel();
    thread::spawn(move || {
        let shops = Shops::new();
        while wakeups.recv().is_ok() {
            // Biriken istekler tek seferde karşılanır.
            while wakeups.try_recv().is_ok() {}
            for game in db.missing_covers().unwrap_or_default() {
                let Ok(image) = shops.cover(&game) else {
                    break; // Bağlantı yok; sonraki taramada yeniden denenir.
                };
                let path = image.and_then(|image| covers::save_fetched(&image, &dir, game.id).ok());
                if db.set_fetched_cover(game.id, path.as_deref()).is_ok() && path.is_some() {
                    report();
                }
                thread::sleep(PAUSE);
            }
        }
    });
    sender
}

/// Geçici sorun: bağlantı yok ya da sunucu yanıt veremiyor.
#[derive(Debug)]
struct Unavailable;

struct Shops {
    agent: Agent,
    api: String,
    store: String,
    images: String,
}

impl Shops {
    fn new() -> Self {
        // Denemede yerel bir sunucu kullanabilmek için; yayın sürümünde yoktur.
        #[cfg(debug_assertions)]
        if let Ok(url) = std::env::var("OYUN_MERKEZI_KAPAK") {
            return Self::with_urls(&url, &url, &url);
        }
        Self::with_urls(
            "https://api.steampowered.com",
            "https://store.steampowered.com",
            "https://shared.akamai.steamstatic.com",
        )
    }

    fn with_urls(api: &str, store: &str, images: &str) -> Self {
        Self {
            agent: http::agent(),
            api: api.to_owned(),
            store: store.to_owned(),
            images: images.to_owned(),
        }
    }

    /// Kapak hiçbir yerde yoksa `Ok(None)` döner.
    fn cover(&self, game: &MissingCover) -> Result<Option<Vec<u8>>, Unavailable> {
        if let Some(url) = &game.cover_url
            && let Some(image) = self.download(url)?
        {
            return Ok(Some(image));
        }
        let app_id = match game.source {
            Source::Steam => Some(game.source_id.clone()),
            _ => self.find_on_steam(&game.name)?,
        };
        match app_id {
            Some(app_id) => self.steam_cover(&app_id),
            None => Ok(None),
        }
    }

    fn steam_cover(&self, app_id: &str) -> Result<Option<Vec<u8>>, Unavailable> {
        let Ok(id) = app_id.parse::<u32>() else {
            return Ok(None);
        };
        // Yeni oyunların görsel adresinde önceden bilinemeyen bir özet bulunur.
        let query = json!({
            "ids": [{"appid": id}],
            "context": {"language": "english", "country_code": "TR"},
            "data_request": {"include_assets": true}
        });
        let url = format!("{}/IStoreBrowseService/GetItems/v1", self.api);
        let answer = self.json(&url, &[("input_json", &query.to_string())])?;
        let mut paths = cover_paths(&answer);
        paths.push(format!("steam/apps/{id}/library_600x900.jpg"));
        for path in paths {
            let url = format!("{}/store_item_assets/{path}", self.images);
            if let Some(image) = self.download(&url)? {
                return Ok(Some(image));
            }
        }
        Ok(None)
    }

    fn find_on_steam(&self, name: &str) -> Result<Option<String>, Unavailable> {
        let url = format!("{}/api/storesearch/", self.store);
        let query = [("term", name), ("l", "english"), ("cc", "US")];
        Ok(matching_app(&self.json(&url, &query)?, name))
    }

    fn json(&self, url: &str, query: &[(&str, &str)]) -> Result<Value, Unavailable> {
        let request = self.agent.get(url).query_pairs(query.iter().copied());
        let mut response = request.call().map_err(|_| Unavailable)?;
        if !response.status().is_success() {
            return Err(Unavailable);
        }
        let body = response.body_mut().read_to_string();
        serde_json::from_str(&body.map_err(|_| Unavailable)?).map_err(|_| Unavailable)
    }

    /// Görsel sunucuda yoksa `Ok(None)` döner.
    fn download(&self, url: &str) -> Result<Option<Vec<u8>>, Unavailable> {
        let mut response = match self.agent.get(url).call() {
            Ok(response) => response,
            // Katalogdaki bozuk bir adres bütün sırayı durdurmamalı.
            Err(ureq::Error::BadUri(_) | ureq::Error::Http(_)) => return Ok(None),
            Err(_) => return Err(Unavailable),
        };
        match response.status().as_u16() {
            200 => {}
            429 | 500.. => return Err(Unavailable),
            _ => return Ok(None),
        }
        let body = response.body_mut().with_config().limit(MAX_IMAGE_BYTES);
        body.read_to_vec().map(Some).map_err(|_| Unavailable)
    }
}

/// Mağaza yanıtındaki dikey kapakların yolları, büyük olan önce.
fn cover_paths(answer: &Value) -> Vec<String> {
    let assets = &answer["response"]["store_items"][0]["assets"];
    let Some(format) = assets["asset_url_format"].as_str() else {
        return Vec::new();
    };
    ["library_capsule_2x", "library_capsule"]
        .iter()
        .filter_map(|kind| assets[*kind].as_str())
        .map(|file| format.replace("${FILENAME}", file))
        .collect()
}

/// Önce adı birebir aynı olanı, yoksa yalnızca sürüm adı farklı olanı seçer.
fn matching_app(answer: &Value, name: &str) -> Option<String> {
    let apps: Vec<(&str, u64)> = answer["items"]
        .as_array()?
        .iter()
        .filter(|item| item["type"] == "app")
        .filter_map(|item| Some((item["name"].as_str()?, item["id"].as_u64()?)))
        .collect();
    [simplify, without_edition].iter().find_map(|key| {
        let wanted = key(name);
        let found = apps.iter().find(|(name, _)| key(name) == wanted)?;
        (!wanted.is_empty()).then(|| found.1.to_string())
    })
}

/// "Hades™: II" ile "hades ii" aynı oyundur.
fn simplify(name: &str) -> String {
    fold(name).chars().filter(|c| c.is_alphanumeric()).collect()
}

/// "The Witcher 3: Wild Hunt — Remastered" ile "The Witcher 3: Wild Hunt"
/// aynı oyunun sürümleridir.
fn without_edition(name: &str) -> String {
    const EDITIONS: [&str; 9] = [
        "edition",
        "remastered",
        "enhanced",
        "legacy",
        "definitive",
        "complete",
        "deluxe",
        "gameoftheyear",
        "goty",
    ];
    let mut name = simplify(name);
    while let Some(rest) = EDITIONS.iter().find_map(|word| name.strip_suffix(word)) {
        name = rest.to_owned();
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_hashed_steam_cover_address() {
        let answer = json!({"response": {"store_items": [{"appid": 1, "assets": {
            "asset_url_format": "steam/apps/1/${FILENAME}?t=5",
            "library_capsule": "ab/library_600x900.jpg",
            "library_capsule_2x": "ab/library_600x900_2x.jpg"
        }}]}});
        assert_eq!(
            cover_paths(&answer),
            [
                "steam/apps/1/ab/library_600x900_2x.jpg?t=5",
                "steam/apps/1/ab/library_600x900.jpg?t=5"
            ]
        );
        assert!(cover_paths(&json!({"response": {}})).is_empty());
    }

    #[test]
    fn only_the_same_game_matches() {
        let answer = json!({"total": 3, "items": [
            {"type": "app", "name": "Hades II", "id": 1145350},
            {"type": "sub", "name": "Hades", "id": 7},
            {"type": "app", "name": "HADES™", "id": 1145360}
        ]});
        assert_eq!(matching_app(&answer, "Hades").as_deref(), Some("1145360"));
        assert_eq!(
            matching_app(&answer, "hades: ii").as_deref(),
            Some("1145350")
        );
        assert_eq!(matching_app(&answer, "Had"), None);
        assert_eq!(matching_app(&answer, "™"), None);
    }

    #[test]
    fn accepts_other_editions_but_not_add_ons() {
        let answer = json!({"items": [
            {"type": "app", "name": "The Witcher 3: Wild Hunt — Songs of the Past", "id": 1},
            {"type": "app", "name": "The Witcher 3: Wild Hunt — Remastered Soundtrack", "id": 2},
            {"type": "app", "name": "The Witcher 3: Wild Hunt — Remastered", "id": 3}
        ]});
        for name in [
            "The Witcher 3: Wild Hunt",
            "The Witcher 3 Wild Hunt - Game of the Year Edition",
        ] {
            assert_eq!(matching_app(&answer, name).as_deref(), Some("3"), "{name}");
        }
        assert_eq!(matching_app(&answer, "The Witcher 2"), None);
    }
}
