//! IsThereAnyDeal API istemcisi.
//!
//! Belgeler: <https://github.com/IsThereAnyDeal/API>. Hizmet şartları gereği
//! gelen veriler ve mağaza bağlantıları değiştirilmeden kullanılır.

use std::collections::HashMap;
use std::fmt;
use std::time::Duration;

use serde_json::Value;
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::money::{LIRA, Money};

const BASE_URL: &str = "https://api.isthereanydeal.com";
pub const WEBSITE: &str = "https://isthereanydeal.com";
/// Anahtarın alındığı sayfa.
pub const KEY_PAGE: &str = "https://isthereanydeal.com/apps/my/";
const COUNTRY: &str = "TR";
const MAX_IDS: usize = 200;
const MAX_RESULTS: &str = "12";

#[derive(Debug, Clone, PartialEq)]
pub struct SearchHit {
    pub id: String,
    pub title: String,
    /// "Ek paket" gibi, oyun olmayan sonuçları ayırt eden açıklama.
    pub note: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Deal {
    pub shop: String,
    pub price: Money,
    pub regular: Money,
    /// İndirim yüzdesi
    pub cut: u8,
    /// Fiyatın geçerli olması için gereken kupon kodu
    pub voucher: Option<String>,
    pub url: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct GamePrices {
    pub history_low: Option<Money>,
    /// Önce TL fiyatlar; her para birimi kendi içinde ucuzdan pahalıya.
    pub deals: Vec<Deal>,
}

#[derive(Debug, PartialEq)]
pub enum ApiError {
    BadKey,
    TooManyRequests,
    Offline,
    /// Sunucunun sertifikası doğrulanamadı; içinde teknik ayrıntı vardır.
    Insecure(String),
    Other(String),
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadKey => write!(
                f,
                "IsThereAnyDeal API anahtarını kabul etmedi. Ayarlar'dan anahtarı kontrol edin."
            ),
            Self::TooManyRequests => write!(
                f,
                "IsThereAnyDeal çok fazla istek aldı. Birkaç dakika sonra yeniden deneyin."
            ),
            Self::Offline => write!(
                f,
                "IsThereAnyDeal'e ulaşılamadı. İnternet bağlantınızı kontrol edin."
            ),
            Self::Insecure(detail) => write!(
                f,
                "IsThereAnyDeal ile güvenli bağlantı kurulamadı. Bilgisayarınızın tarih ve saatini \
                 kontrol edin. ({detail})"
            ),
            Self::Other(reason) => write!(f, "IsThereAnyDeal'den fiyat alınamadı: {reason}"),
        }
    }
}

type Result<T> = std::result::Result<T, ApiError>;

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
        // Sertifikaları Windows doğrular; böylece bağlantıyı denetleyen
        // virüs programlarının yüklediği kök sertifikalar da tanınır.
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let agent = Agent::config_builder()
            .tls_config(tls)
            .timeout_global(Some(Duration::from_secs(30)))
            .user_agent("OyunMerkezi")
            .http_status_as_error(false)
            .build()
            .into();
        Self { agent, base_url }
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

fn read(
    response: std::result::Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<Value> {
    let mut response = response.map_err(|error| match error {
        ureq::Error::Io(_)
        | ureq::Error::Timeout(_)
        | ureq::Error::HostNotFound
        | ureq::Error::ConnectionFailed => ApiError::Offline,
        ureq::Error::Tls(detail) => ApiError::Insecure(detail.to_owned()),
        ureq::Error::NativeTls(error) => ApiError::Insecure(error.to_string()),
        other => ApiError::Other(other.to_string()),
    })?;
    match response.status().as_u16() {
        200..=299 => {}
        401 | 403 => return Err(ApiError::BadKey),
        429 => return Err(ApiError::TooManyRequests),
        status => {
            let reason = response
                .body_mut()
                .read_to_string()
                .ok()
                .and_then(|body| serde_json::from_str::<Value>(&body).ok())
                .and_then(|json| json["reason_phrase"].as_str().map(str::to_owned))
                .unwrap_or_default();
            return Err(ApiError::Other(
                format!("sunucu hatası {status} {reason}").trim().to_owned(),
            ));
        }
    }
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|_| ApiError::Offline)?;
    serde_json::from_str(&body).map_err(|_| unexpected())
}

fn unexpected() -> ApiError {
    ApiError::Other("yanıt beklenen biçimde değil".to_owned())
}

fn parse_search(json: &Value) -> Result<Vec<SearchHit>> {
    json.as_array()
        .ok_or_else(unexpected)?
        .iter()
        .map(|game| {
            Some(SearchHit {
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
pub(crate) mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{Read, Write};
    use std::net::TcpListener;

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

    /// Tek isteğe verilen yanıtı döndüren yerel sunucu; gelen isteği de verir.
    fn serve(status: &str, body: String) -> (Client, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let reply = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buffer = [0; 4096];
            loop {
                let count = stream.read(&mut buffer).unwrap();
                request.extend_from_slice(&buffer[..count]);
                let text = String::from_utf8_lossy(&request).into_owned();
                let complete = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
                    !head.starts_with("POST") || body.trim_end().ends_with(']')
                });
                if complete || count == 0 {
                    stream.write_all(reply.as_bytes()).unwrap();
                    return text;
                }
            }
        });
        (Client::with_base_url(url), handle)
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
