//! Fiyat kaynaklarının ortak türleri ve hata açıklamaları.

use serde_json::Value;

use crate::http;
use crate::money::Money;

/// Oyunun fiyatının sorulduğu yer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Catalog {
    /// Anahtar gerektirmez, yalnızca Steam fiyatını verir.
    Steam,
    /// Birçok mağazanın fiyatını verir, API anahtarı ister.
    Itad,
}

impl Catalog {
    pub fn key(self) -> &'static str {
        match self {
            Self::Steam => "steam",
            Self::Itad => "itad",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "steam" => Self::Steam,
            _ => Self::Itad,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Steam => "Steam",
            Self::Itad => "IsThereAnyDeal",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SearchHit {
    pub catalog: Catalog,
    /// Oyunun o katalogdaki kimliği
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

impl ApiError {
    /// Kullanıcıya gösterilecek açıklama
    pub fn explain(&self, catalog: Catalog) -> String {
        let service = catalog.label();
        match self {
            Self::BadKey => {
                format!("{service} API anahtarını kabul etmedi. Ayarlar'dan anahtarı kontrol edin.")
            }
            Self::TooManyRequests => {
                format!("{service} çok fazla istek aldı. Birkaç dakika sonra yeniden deneyin.")
            }
            Self::Offline => {
                format!("{service} sunucusuna ulaşılamadı. İnternet bağlantınızı kontrol edin.")
            }
            Self::Insecure(detail) => format!(
                "{service} ile güvenli bağlantı kurulamadı. Bilgisayarınızın tarih ve saatini \
                 kontrol edin. ({detail})"
            ),
            Self::Other(reason) => format!("{service} fiyatları alınamadı: {reason}"),
        }
    }
}

pub type Result<T> = std::result::Result<T, ApiError>;

/// Yanıtın JSON içeriği
pub fn read(
    response: std::result::Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<Value> {
    let mut response = response.map_err(|error| match error {
        error if http::is_tls_problem(&error) => ApiError::Insecure(error.to_string()),
        ureq::Error::Io(_)
        | ureq::Error::Timeout(_)
        | ureq::Error::HostNotFound
        | ureq::Error::ConnectionFailed => ApiError::Offline,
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

pub fn unexpected() -> ApiError {
    ApiError::Other("yanıt beklenen biçimde değil".to_owned())
}

#[cfg(test)]
pub mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// Tek isteğe verilen yanıtı döndüren yerel sunucu; gelen isteği de verir.
    pub fn serve_url(status: &str, body: String) -> (String, std::thread::JoinHandle<String>) {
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
        (url, handle)
    }
}
