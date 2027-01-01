# Oyun Merkezi

Windows için oyun kütüphanesi. Rust, egui/eframe ve SQLite ile yazılmıştır.

## Aşamalar

- [x] **Kütüphane:** Kurulu Steam ve Epic Games oyunlarını bulur, elle oyun eklemeye izin verir.
- [x] **Kayıt Yedekleyici:** Oyun kapanınca tarihli yedek alır, geri yükler.
- [x] **İndirim Takibi:** IsThereAnyDeal ile istek listesindeki fiyatları izler, hedef fiyata inince
  bildirim gönderir.
- [x] **Oyun Günlüğü:** Oynama süresini kaydeder; oyun başına not ve ekran görüntüsü saklar.

## Derleme

1. [Rust](https://rustup.rs)'ı kurun. Kurulum sırasında istenen Visual Studio C++ Build Tools ve
   Windows SDK gereklidir; SQLite ve uygulama ikonu bunlarla derlenir.
2. Proje klasöründe çalıştırın:

   ```
   cargo run --release
   ```

Hazır dosya `target\release\oyun-merkezi.exe` konumundadır; tek başına çalışır, kurulum istemez.

Testler için: `cargo test`

Linux'ta çapraz derleme için `mingw-w64` ve `x86_64-pc-windows-gnu` hedefi yeterlidir:
`cargo build --release --target x86_64-pc-windows-gnu`

## Kullanım

- Oyunlar açılışta ve sonra 10 dakikada bir taranır; `F5` hemen tarar, `Ctrl+F` arama kutusuna gider.
- Kutuya bir kez tıklamak oyunu seçer, çift tıklamak başlatır.
- Kapağı olmayan oyunların kapağı kendiliğinden indirilir: Steam oyunlarında Steam'den, Epic
  oyunlarında Epic'in katalogundaki adresten. Epic'te bulunamayanlar ve elle eklenenler Steam
  mağazasında adıyla aranır, yani oyunun adı Steam'e gönderilir; "Remastered" gibi sürüm
  ekleri dışında aynı ad aranır. "Kapağı değiştir" ile seçtiğiniz görsel her zaman önceliklidir.
- Launcher'ı başka klasörde olan oyunlarda launcher'ı oyun dosyası olarak seçin, "Oyunun klasörü"ne
  de oyunun kurulu olduğu yeri yazın. Süre o zaman yalnızca bu klasördeki programlarla sayılır.
- Diskten kaldırılan mağaza oyunları silinmez, "Kurulu olmayanlar" listesine geçer.
- Pencereyi kapatmak uygulamayı tepsiye indirir. Çıkmak için tepsi simgesine sağ tıklayın.
- Ayarlar'daki "Windows açılınca başlat" seçeneği uygulamayı pencere açmadan tepside başlatır.

### Kayıt yedekleri

- Oyunu seçip "Kayıtlar" bölümünden kayıt klasörünü belirtin. Oyun Merkezi açıkken (tepsideyken de)
  oyun kapandıktan yaklaşık 10 saniye sonra yedek alınır. Kayıt değişmemişse yeni yedek oluşmaz.
- "Kayıt klasörünü bul", son oynadığınız sırada değişen dosyalara bakıp olası klasörleri önerir.
  Klasörü seçilmemiş oyun kapanınca bu arama kendiliğinden yapılır ve ilk öneride bildirim gelir.
  Öneri siz onaylamadan kullanılmaz.
- Otomatik yedeklerin son 10'u tutulur. Elle alınanlar ve geri yükleme öncesi yedekler siz
  silmedikçe kalır.
- Geri yükleme, mevcut kaydı önce ayrıca yedekler; bu yedek alınamazsa kayda dokunmaz. Klasör
  yedekle birebir aynı olur, yani yedekte olmayan dosyalar silinir.
- Yedekler sıradan klasörlerdir; gerekirse elle de kopyalanabilir.

### Oyun günlüğü

- Oynama süresi Oyun Merkezi açıkken (tepsideyken de) kendiliğinden kaydedilir. Bir dakikadan kısa
  açılışlar ve bilgisayarın uykuda geçirdiği süre sayılmaz. Süre, oyunun klasöründeki herhangi bir
  program açık kaldığı sürece işler.
- Not ve ekran görüntüsü, oyunun "Günlük" bölümünden eklenir. Görüntüler dosyadan seçilir, pencereye
  sürüklenir ya da panodan yapıştırılır (`Win+Shift+S`, sonra `Ctrl+V`); kopyaları saklanır.
- "Oyun günlüğü" ekranı bütün oyunları gün gün listeler. Gece yarısını geçen oturum başladığı güne
  yazılır.

### İndirim takibi

- Ayarlar'a bir [IsThereAnyDeal API anahtarı](https://isthereanydeal.com/apps/my/) girilmelidir.
  Anahtar, veritabanında şifrelenmeden saklanır ve yalnızca IsThereAnyDeal'e gönderilir.
- Fiyatlar Türkiye için, Oyun Merkezi açıkken (tepsideyken de) 6 saatte bir alınır.
- Kur çevrilmez: TL fiyatı olmayan oyun, mağazanın kendi para birimiyle gösterilir. Hedef fiyat da
  yalnızca aynı para birimindeki fiyatlarla karşılaştırılır.
- Aynı fiyat için bir kez bildirim gelir; fiyat daha da düşerse ya da indirim bitip yeniden başlarsa
  tekrar gelir.

Fiyat verileri [IsThereAnyDeal](https://isthereanydeal.com)'den alınır; bu proje onlarla bağlantılı
değildir.

Veriler `%LOCALAPPDATA%\OyunMerkezi` klasöründedir: `oyunmerkezi.db`, kayıt yedekleri (`yedekler`),
ekran görüntüleri (`ekran-goruntuleri`) ve seçtiğiniz ya da indirilen kapaklar (`kapaklar`).

### Güncelleme

- Program açılışta ve sonra 12 saatte bir GitHub'daki son sürüme bakar. Yeni sürüm varsa kenar
  çubuğunda görünür; pencere kapalıysa bir kez bildirim gelir.
- Siz Ayarlar'da onaylamadan hiçbir şey indirilmez. İnen dosyanın SHA-256 özeti GitHub'dakiyle aynı
  değilse kurulmaz.
- Programın kendi klasörüne yazabilmesi gerekir; `Program Files` yerine Belgeler gibi bir klasörde
  tutun.

## Yeni sürüm yayımlama

1. `Cargo.toml` içindeki `version` değerini yükseltip `cargo check` çalıştırın (`Cargo.lock` da
   güncellenir), `SURUM_NOTLARI.md` dosyasına bu sürümde değişenleri yazın ve gönderin.
2. Aynı numarayla etiket gönderin: `git tag v0.5.2 && git push origin v0.5.2`.
   GitHub'ın "Draft a new release" sayfasından da etiket oluşturabilirsiniz; program dosyası hazır
   olana kadar görünmemesi için "Set as a pre-release" kutusunu işaretleyin.

GitHub Actions programı Windows'ta test edip derler ve sürümü herkese açık olarak yayımlar; kurulu
kopyalar onu kendiliğinden bulur.

## Lisans notu

Arayüzde SIL Open Font License ile dağıtılan Barlow yazı tipi kullanılır (`assets/fonts/OFL.txt`).
