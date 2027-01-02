fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    winresource::WindowsResource::new()
        .set_icon("assets/icon.ico")
        .set("ProductName", "Oyun Merkezi")
        .set("FileDescription", "Oyun Merkezi")
        .set_language(0x041f) // Türkçe
        .compile()
        .expect("Windows kaynakları (ikon, sürüm bilgisi) derlenemedi");
}
