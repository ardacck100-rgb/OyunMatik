//! Steam mağazasında oyun arama ve fiyat sorma. API anahtarı gerekmez.
//!
//! Mağazanın kendi sayfalarının kullandığı adreslerdir; Valve bunları
//! belgelemez, bu yüzden beklenmeyen her yanıt hata sayılır.

use std::collections::HashMap;

use serde_json::Value;
use ureq::Agent;

use crate::http;
use crate::money::Money;
use crate::shops::{ApiError, Catalog, Deal, GamePrices, Result, SearchHit, read, unexpected};

const BASE_URL: &str = "https://store.steampowered.com";
const COUNTRY: &str = "TR";
const LANGUAGE: &str = "turkish";
const MAX_IDS: usize = 100;

pub struct Client {
    agent: Agent,
    base_url: String,
}

impl Client {
    pub fn new() -> Self {
        // Denemede yerel bir sunucu kullanabilmek için; yayın sürümünde yoktur.
        #[cfg(debug_assertions)]
        if let Ok(url) = std::env::var("OYUN_MERKEZI_STEAM") {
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

    pub fn search(&self, title: &str) -> Result<Vec<SearchHit>> {
        let url = format!("{}/api/storesearch/", self.base_url);
        parse_search(&self.get(&url, &[("term", title), ("cc", COUNTRY), ("l", LANGUAGE)])?)
    }

    /// Oyunların Türkiye fiyatları. Ücretsiz ya da satışta olmayan oyunun
    /// teklif listesi boştur.
    pub fn prices(&self, ids: &[String]) -> Result<HashMap<String, GamePrices>> {
        let url = format!("{}/api/appdetails", self.base_url);
        let mut prices = HashMap::new();
        for ids in ids.chunks(MAX_IDS) {
            let list = ids.join(",");
            let query = [
                ("appids", list.as_str()),
                ("filters", "price_overview"),
                ("cc", COUNTRY),
            ];
            prices.extend(parse_prices(&self.get(&url, &query)?, ids)?);
        }
        Ok(prices)
    }

    fn get(&self, url: &str, query: &[(&str, &str)]) -> Result<Value> {
        let request = self.agent.get(url).query_pairs(query.iter().copied());
        read(request.call()).map_err(|error| match error {
            // Mağaza, çok sık sorulunca da erişimi reddeder.
            ApiError::BadKey => ApiError::TooManyRequests,
            other => other,
        })
    }
}

fn parse_search(json: &Value) -> Result<Vec<SearchHit>> {
    let items = json["items"].as_array().ok_or_else(unexpected)?;
    let apps = items.iter().filter(|item| item["type"] == "app");
    apps.map(|app| {
        Some(SearchHit {
            catalog: Catalog::Steam,
            id: app["id"].as_u64()?.to_string(),
            title: app["name"].as_str()?.to_owned(),
            note: None,
        })
    })
    .collect::<Option<_>>()
    .ok_or_else(unexpected)
}

fn parse_prices(json: &Value, ids: &[String]) -> Result<Vec<(String, GamePrices)>> {
    let apps = json.as_object().ok_or_else(unexpected)?;
    let known = ids.iter().filter_map(|id| Some((id, apps.get(id)?)));
    known
        .map(|(id, app)| {
            let overview = &app["data"]["price_overview"];
            let deals = if overview.is_null() {
                Vec::new()
            } else {
                vec![parse_deal(id, overview).ok_or_else(unexpected)?]
            };
            let prices = GamePrices {
                history_low: None,
                deals,
            };
            Ok((id.clone(), prices))
        })
        .collect()
}

fn parse_deal(id: &str, overview: &Value) -> Option<Deal> {
    let currency = overview["currency"].as_str()?;
    let price = Money::new(overview["final"].as_i64()?, currency);
    let regular = overview["initial"].as_i64();
    Some(Deal {
        shop: Catalog::Steam.label().to_owned(),
        regular: regular.map_or_else(|| price.clone(), |cents| Money::new(cents, currency)),
        price,
        cut: overview["discount_percent"].as_u64().unwrap_or(0).min(100) as u8,
        voucher: None,
        url: format!("{BASE_URL}/app/{id}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shops::tests::serve_url;
    use serde_json::json;

    /// Mağazanın gerçek yanıtlarından kısaltılmıştır.
    #[test]
    fn reads_prices_in_the_currency_steam_uses() {
        let body = json!({
            "1145360": {"success": true, "data": {"price_overview": {
                "currency": "USD", "initial": 825, "final": 206, "discount_percent": 75,
                "initial_formatted": "$8.25", "final_formatted": "$2.06 USD"}}},
            "730": {"success": true, "data": []},
            "1": {"success": false}
        });
        let (url, server) = serve_url("200 OK", body.to_string());
        let ids = ["1145360", "730", "1", "2"].map(str::to_owned);
        let prices = Client::with_base_url(url).prices(&ids).unwrap();
        let request = server.join().unwrap();
        assert!(
            request.contains("appids=1145360%2C730%2C1%2C2&filters=price_overview&cc=TR"),
            "{request}"
        );

        let deal = &prices["1145360"].deals[0];
        assert_eq!(deal.price, Money::new(206, "USD"));
        assert_eq!((deal.regular.cents, deal.cut), (825, 75));
        assert_eq!(deal.url, "https://store.steampowered.com/app/1145360");
        assert!(prices["730"].deals.is_empty() && prices["1"].deals.is_empty());
        assert!(!prices.contains_key("2"));
    }

    #[test]
    fn search_lists_only_games() {
        let body = json!({"total": 2, "items": [
            {"type": "app", "name": "Hades", "id": 1145360},
            {"type": "bundle", "name": "Hades Paketi", "id": 5}
        ]});
        let (url, server) = serve_url("200 OK", body.to_string());
        let hits = Client::with_base_url(url).search("hades & co").unwrap();
        assert!(
            server
                .join()
                .unwrap()
                .contains("term=hades%20%26%20co&cc=TR")
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(
            (hits[0].catalog, hits[0].id.as_str()),
            (Catalog::Steam, "1145360")
        );
    }

    #[test]
    fn refusals_and_odd_answers_are_errors() {
        let error = |status: &str, body: &str| {
            let (url, server) = serve_url(status, body.to_owned());
            let error = Client::with_base_url(url)
                .prices(&["1".into()])
                .unwrap_err();
            server.join().unwrap();
            error
        };
        assert_eq!(error("403 Forbidden", ""), ApiError::TooManyRequests);
        assert_eq!(error("200 OK", "null"), unexpected());
    }

    /// Mağazanın gerçek yanıtı hâlâ anlaşılıyor mu?
    #[test]
    #[ignore = "internet gerektirir"]
    fn reaches_the_real_store() {
        let client = Client::new();
        let hits = client.search("Hades").unwrap();
        let hades = hits.iter().find(|hit| hit.title == "Hades").unwrap();
        let ids = [hades.id.clone(), "367520".to_owned()];
        let prices = client.prices(&ids).unwrap();
        for id in &ids {
            assert!(prices[id].deals[0].regular.cents > 0, "{id}");
        }
    }
}
