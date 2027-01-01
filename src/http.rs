//! Ortak HTTP istemcisi.

use std::time::Duration;

use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

pub fn agent() -> Agent {
    // Sertifikaları Windows doğrular; böylece bağlantıyı denetleyen
    // virüs programlarının yüklediği kök sertifikalar da tanınır.
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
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
