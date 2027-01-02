//! IsThereAnyDeal API istemcisi.
//!
//! Belgeler: <https://github.com/IsThereAnyDeal/API>. Hizmet şartları gereği
//! gelen veriler ve mağaza bağlantıları değiştirilmeden kullanılır.

use std::collections::HashMap;

use serde_json::Value;
use ureq::Agent;

use crate::http;
use crate::money::{LIRA, Money};
use crate::shops::{Catalog, Deal, GamePrices, Result, SearchHit, read, unexpected};

const BASE_URL: &str = "https://api.isthereanydeal.com";
pub const WEBSITE: &str = "https://isthereanydeal.com";
/// Anahtarın alındığı sayfa.
pub const KEY_PAGE: &str = "https://isthereanydeal.com/apps/my/";
const COUNTRY: &str = "TR";
const MAX_IDS: usize = 200;
const MAX_RESULTS: &str = "12";

pub struct Client {
    agent: Agent,
    base_url: String,
}

impl Client {
    pub fn new() -> Self {
        // Denemede yerel bir sunucu kullanabilmek için; yayın sürümünde yoktur.
        #[cfg(debug_assertions)]
        if let Ok(url) = std::env::var("OYUN_MERKEZI_ITAD") {
            return Self::with_base_url(url);
        }
        Self::with_base_url(BASE_URL.to_owned())
    }

    fn with_base_url(base_url: String) -> Self {
        Self {
            agent: http::agent(),
            base_url,
        }
    }

    pub fn search(&self, key: &str, title: &str) -> Result<Vec<SearchHit>> {
        let response = self
            .agent
            .get(format!("{}/games/search/v1", self.base_url))
            .header("ITAD-API-Key", key)
            .query("title", title)
            .query("results", MAX_RESULTS)
            .call();
        parse_search(&read(response)?)
    }

    /// Oyunların Türkiye fiyatları. Yanıtta olmayan oyun sonuçta da yoktur.
    pub fn prices(&self, key: &str, ids: &[String]) -> Result<HashMap<String, GamePrices>> {
        let mut prices = HashMap::new();
        for ids in ids.chunks(MAX_IDS) {
            let response = self
                .agent
                .post(format!("{}/games/prices/v3", self.base_url))
                .header("ITAD-API-Key", key)
                .header("Content-Type", "application/json")
                .query("country", COUNTRY)
                .send(Value::from(ids).to_string());
            prices.extend(parse_prices(&read(response)?)?);
        }
        Ok(prices)
    }
}

fn parse_search(json: &Value) -> Result<Vec<SearchHit>> {
    json.as_array()
        .ok_or_else(unexpected)?
        .iter()
        .map(|game| {
            Some(SearchHit {
                catalog: Catalog::Itad,
                id: game["id"].as_str()?.to_owned(),
                title: game["title"].as_str()?.to_owned(),
                note: match game["type"].as_str() {
                    Some("dlc") => Some("Ek paket"),
                    Some("package") => Some("Paket"),
                    _ => None,
                },
            })
        })
        .collect::<Option<_>>()
        .ok_or_else(unexpected)
}

fn parse_prices(json: &Value) -> Result<Vec<(String, GamePrices)>> {
    json.as_array()
        .ok_or_else(unexpected)?
        .iter()
        .map(|game| {
            let mut deals = game["deals"]
                .as_array()?
                .iter()
                .map(parse_deal)
                .collect::<Option<Vec<_>>>()?;
            deals.sort_by(|a, b| {
                let key = |deal: &Deal| (deal.price.currency != LIRA, deal.price.currency.clone());
                (key(a), a.price.cents).cmp(&(key(b), b.price.cents))
            });
            let prices = GamePrices {
                history_low: parse_money(&game["historyLow"]["all"]),
                deals,
            };
            Some((game["id"].as_str()?.to_owned(), prices))
        })
        .collect::<Option<_>>()
        .ok_or_else(unexpected)
}

fn parse_deal(deal: &Value) -> Option<Deal> {
    let price = parse_money(&deal["price"])?;
    Some(Deal {
        shop: deal["shop"]["name"].as_str()?.to_owned(),
        regular: parse_money(&deal["regular"]).unwrap_or_else(|| price.clone()),
        price,
        cut: deal["cut"].as_u64().unwrap_or(0).min(100) as u8,
        voucher: deal["voucher"].as_str().map(str::to_owned),
        url: deal["url"].as_str()?.to_owned(),
    })
}

fn parse_money(price: &Value) -> Option<Money> {
    Some(Money::new(
        price["amountInt"].as_i64()?,
        price["currency"].as_str()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shops::ApiError;
    use crate::shops::tests::serve_url;
    use serde_json::json;

    fn price(cents: i64, currency: &str) -> Value {
        json!({"amount": cents as f64 / 100.0, "amountInt": cents, "currency": currency})
    }

    /// Belgelerdeki örnek yanıtın biçiminde bir teklif.
    fn deal(shop: &str, cents: i64, currency: &str) -> Value {
        json!({
            "shop": {"id": 61, "name": shop}, "price": price(cents, currency),
            "regular": price(cents * 2, currency), "cut": 50, "voucher": null,
            "storeLow": null, "flag": null, "drm": [], "platforms": [],
            "timestamp": "2026-02-11T01:47:46+01:00", "expiry": null,
            "url": "https://itad.link/x/?a=1"
        })
    }

    fn serve(status: &str, body: String) -> (Client, std::thread::JoinHandle<String>) {
        let (url, server) = serve_url(status, body);
        (Client::with_base_url(url), server)
    }

    #[test]
    fn requests_turkish_prices_and_puts_lira_first() {
        let body = json!([{
            "id": "oyun-1",
            "historyLow": {"all": price(499, "USD"), "y1": null, "m3": null},
            "deals": [deal("Steam", 999, "USD"), deal("Epic", 45_000, "TRY"), deal("GOG", 40_000, "TRY")]
        }]);
        let (client, server) = serve("200 OK", body.to_string());
        let prices = client.prices("anahtar", &["oyun-1".into()]).unwrap();
        let request = server.join().unwrap();
        assert!(
            request.starts_with("POST /games/prices/v3?country=TR "),
            "{request}"
        );
        assert!(request.to_lowercase().contains("itad-api-key: anahtar"));
        assert!(request.ends_with("[\"oyun-1\"]"));

        let game = &prices["oyun-1"];
        let shops: Vec<_> = game.deals.iter().map(|d| d.shop.as_str()).collect();
        assert_eq!(shops, ["GOG", "Epic", "Steam"]);
        assert_eq!(game.history_low, Some(Money::new(499, "USD")));
        assert_eq!(game.deals[0].url, "https://itad.link/x/?a=1");
    }

    #[test]
    fn search_escapes_the_title() {
        let body = json!([
            {"id": "a", "slug": "a", "title": "Işık", "type": "game", "mature": false, "assets": {}},
            {"id": "b", "slug": "b", "title": "Işık DLC", "type": "dlc", "mature": false, "assets": {}}
        ]);
        let (client, server) = serve("200 OK", body.to_string());
        let hits = client.search("k", "ışık & gölge").unwrap();
        assert!(
            server
                .join()
                .unwrap()
                .contains("title=%C4%B1%C5%9F%C4%B1k%20%26%20g%C3%B6lge")
        );
        assert_eq!(hits[0].note, None);
        assert_eq!(hits[1].note, Some("Ek paket"));
    }

    #[test]
    fn explains_failures() {
        let result = |status: &str, body: &str| {
            let (client, server) = serve(status, body.to_owned());
            let error = client.search("k", "x").unwrap_err();
            server.join().unwrap();
            error
        };
        assert_eq!(result("403 Forbidden", "{}"), ApiError::BadKey);
        assert_eq!(
            result("429 Too Many Requests", ""),
            ApiError::TooManyRequests
        );
        let error = result("500 X", r#"{"status_code":500,"reason_phrase":"Bakım"}"#);
        assert_eq!(error, ApiError::Other("sunucu hatası 500 Bakım".into()));
        assert_eq!(result("200 OK", "<html>"), unexpected());
        let closed = Client::with_base_url("http://127.0.0.1:1".into());
        assert_eq!(closed.search("k", "x").unwrap_err(), ApiError::Offline);
    }
}
