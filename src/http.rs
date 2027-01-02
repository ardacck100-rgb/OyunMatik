//! Ortak HTTP istemcisi.

use std::time::Duration;

use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

pub fn agent() -> Agent {
    let provider = if cfg!(windows) {
        TlsProvider::NativeTls
    } else {
        TlsProvider::Rustls
    };
    // Sertifikaları işletim sistemi doğrular; böylece bağlantıyı denetleyen
    // virüs programlarının yüklediği kök sertifikalar da tanınır.
    let tls = TlsConfig::builder()
        .provider(provider)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(Duration::from_secs(30)))
        .user_agent("OyunMerkezi")
        .http_status_as_error(false)
        .build()
        .into()
}

/// Sunucuya ulaşıldı ama güvenli bağlantı kurulamadı mı?
pub fn is_tls_problem(error: &ureq::Error) -> bool {
    match error {
        ureq::Error::Tls(_) => true,
        #[cfg(windows)]
        ureq::Error::NativeTls(_) => true,
        #[cfg(not(windows))]
        ureq::Error::Rustls(_) => true,
        // rustls, sertifika hatalarını okuma hatası olarak iletir.
        ureq::Error::Io(error) => error.kind() == std::io::ErrorKind::InvalidData,
        _ => false,
    }
}
