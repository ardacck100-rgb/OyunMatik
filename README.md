# Oyun Merkezi

Windows ve Linux için oyun kütüphanesi. Farklı mağazalardan kurduğunuz oyunları tek rafta toplar,
kayıtlarınızı yedekler, ne kadar oynadığınızı tutar ve istek listenizdeki indirimleri haber verir.
Arayüzü Türkçedir.

**[Son sürümü indir](https://github.com/ardacck100-rgb/OyunMatik/releases/latest)** (Windows için
`OyunMerkezi.exe`, Linux için `OyunMerkezi-x86_64.AppImage`; 64 bit)

![Kütüphane ekranı: oyun kapakları ve seçili oyunun günlüğü](docs/kutuphane.png)

## Neler yapar?

- **Kütüphane:** Steam, Epic Games, GOG, Ubisoft Connect, EA app ve Riot Games ile kurulmuş oyunları
  kendiliğinden bulur, kapaklarını indirir. Diğer oyunları elle eklersiniz.
- **Kayıt yedekleri:** Oyun kapanınca kayıtlarınızın tarihli bir kopyasını alır. İstediğiniz tarihe
  geri dönebilirsiniz. Yedekler ikinci bir diske ya da klasöre de kopyalanabilir.
- **Oyun günlüğü:** Oynama sürenizi kaydeder; her oyun için not ve ekran görüntüsü saklar.
- **İstatistikler:** Haftalık ve aylık oynama sürenizi, en çok oynadığınız oyunları gösterir.
- **İndirim takibi:** İstek listenizdeki oyun hedef fiyatınıza inince bildirim gönderir.

![Oyun günlüğü ekranı: gün gün oynanan oyunlar, notlar ve süreler](docs/gunluk.png)

![İstatistik ekranı: haftalık oynama süreleri ve en çok oynanan oyunlar](docs/istatistikler.png)

## Kurulum

### Windows

1. `OyunMerkezi.exe` dosyasını indirip Belgeler gibi bir klasöre koyun. `Program Files` içine
   koyarsanız program kendini güncelleyemez.
2. Dosyayı açın. Ayrı bir kurulum yoktur.
3. Dosya imzasız olduğu için Windows uyarı gösterebilir: "Ek bilgi"ye, ardından "Yine de çalıştır"a
   basın.

### Linux

1. `OyunMerkezi-x86_64.AppImage` dosyasını indirip ev klasörünüzde bir yere koyun.
2. Dosyaya sağ tıklayıp özelliklerinden program olarak çalıştırılmasına izin verin ya da terminalde
   `chmod +x OyunMerkezi-x86_64.AppImage` yazın. Sonra dosyayı açın.

Ubuntu 22.04 ve ondan yeni sistemlerde çalışır. Pencere, Wayland masaüstlerinde de XWayland ile
açılır. Tepsi simgesi olmayan masaüstlerinde (örneğin AppIndicator eklentisi kurulu olmayan GNOME)
pencereyi kapatmak programı da kapatır.

### Açık kalması

Pencereyi kapatınca program tepside çalışmaya devam eder; süreyi kaydetmesi ve yedek alması için açık
kalması gerekir. Çıkmak için tepsi simgesine sağ tıklayın. Ayarlar'daki "Windows açılınca başlat"
(Linux'ta "Oturum açılınca başlat") seçeneği programı her açılışta tepside başlatır.

## Kullanım

### Kütüphane

- Oyunlar açılışta ve sonra 10 dakikada bir taranır. `F5` hemen tarar, `Ctrl+F` arama kutusuna gider.
- Kutuya bir kez tıklamak oyunu seçer, çift tıklamak başlatır.
- Diskten kaldırdığınız mağaza oyunları silinmez, "Kurulu olmayanlar" listesine geçer. Yedekleri ve
  günlükleri kalır.
- Kapak bulunamazsa kutuda oyunun adı yazar. "Kapağı değiştir" ile kendi görselinizi seçebilirsiniz.

- Ubisoft ve EA oyununu Steam'den ya da Epic'ten aldıysanız oyun yalnızca o mağazanın altında görünür.
  Elle eklediğiniz bir oyun da ikinci kez eklenmez.
- GOG ve EA oyunları kendi dosyalarından, Ubisoft ve Riot oyunları istemcileri üzerinden başlatılır.

**Kendi launcher'ı olan oyunlar:** "Oyun ekle"ye basıp launcher'ın `.exe` dosyasını seçin. Oyun başka
bir klasörde kuruluysa "Oyunun klasörü"nü de seçin. Süre o zaman yalnızca oyun açıkken işler, açık
kalan launcher sayılmaz.

**Linux'ta:** Epic ve GOG oyunları [Heroic Games Launcher](https://heroicgameslauncher.com) ile
kurulduysa bulunur ve Heroic ile açılır. Ubisoft, EA ve Riot oyunları yalnızca Windows'ta aranır.
Elle eklediğiniz `.exe` dosyaları Wine ile çalıştırılır; Wine'ın kurulu olması gerekir. Proton
oyunlarının kayıtları da aranır.

### Kayıt yedekleri

1. Oyunda kayıt yapın, en az bir dakika oynayıp oyunu kapatın.
2. Oyun Merkezi o sırada değişen dosyalara bakıp olası kayıt klasörünü önerir. "Kayıtlar" bölümünden
   onaylayın ya da klasörü kendiniz seçin.
3. Bundan sonra oyun her kapandığında, yaklaşık 10 saniye içinde yedek alınır. Kayıt değişmediyse yeni
   yedek oluşmaz.

- Otomatik yedeklerin son 10'u tutulur. Elle aldıklarınız ve geri yükleme öncesi alınanlar siz
  silmedikçe kalır.
- Geri yükleme önce mevcut kaydınızı yedekler; bu yedek alınamazsa kayda dokunmaz. Kayıt klasörü
  seçtiğiniz yedekle aynı olur, yani yedekte olmayan dosyalar silinir.
- Steam Cloud kullanan bir oyunda geri yüklemeden sonra Steam hangi dosyaların kalacağını sorarsa bu
  bilgisayardakileri seçin.
- Yedekler oyunla aynı bilgisayarda durur. Disk bozulmasına karşı Ayarlar'daki "Yedeklerin ikinci
  kopyası" bölümünden harici diskte ya da OneDrive gibi eşitlenen bir yerde klasör seçin. Disk takılı
  değilse kopyalama takılınca sürer. Yedeği programdan silerseniz kopyası da silinir. Asıl yedek
  bozulursa geri yükleme kopyadan yapılır.
- Yalnızca internetten oynanan oyunlarda karakteriniz oyunun sunucusunda durur, yedeklenemez.

### Oyun günlüğü

- Bir dakikadan kısa açılışlar ve bilgisayarın uykuda geçirdiği süre sayılmaz.
- Steam'in önceden saydığı süre oyunun toplamında görünür. Steam bunu gün gün tutmadığı için günlükte ve
  haftalık, aylık grafiklerde yalnızca Oyun Merkezi'nin kaydettiği süre yer alır.
- Ekran görüntüsünü dosyadan seçebilir, pencereye sürükleyebilir ya da sistemin ekran görüntüsü aracıyla
  panoya alıp `Ctrl+V` ile yapıştırabilirsiniz. Program görüntünün kopyasını saklar.
- Gece yarısını geçen oturum, başladığı güne yazılır.

### İndirim takibi

- Steam fiyatları için bir şey yapmanız gerekmez. Diğer mağazaların fiyatlarını da görmek için Ayarlar'a
  bir [IsThereAnyDeal API anahtarı](https://isthereanydeal.com/apps/my/) girin. Site Ocak 2027
  itibarıyla yeni anahtar vermiyor; eskiden alınmış anahtarlar çalışır.
- Anahtar, girdikten sonra eklediğiniz oyunlar için kullanılır. Daha önce eklediklerinizi bütün
  mağazalarda izlemek için listeden çıkarıp yeniden ekleyin.
- Fiyatlar Türkiye için 6 saatte bir alınır. Steam Türkiye'de dolar kullanır. TL fiyatı olmayan
  oyun, mağazanın kendi para birimiyle gösterilir; kur çevrilmez. Hedef fiyat yalnızca aynı para
  birimiyle karşılaştırılır.
- Aynı fiyat için bir kez bildirim gelir. Fiyat daha da düşerse ya da indirim bitip yeniden başlarsa
  tekrar gelir.

### Güncelleme

Program açılışta ve 12 saatte bir yeni sürüme bakar, varsa sol altta gösterir. Ayarlar'da siz
onaylamadan hiçbir şey indirilmez. İnen dosya GitHub'dakiyle birebir aynı değilse kurulmaz.

## Verileriniz

Her şey bilgisayarınızda durur: Windows'ta `%LOCALAPPDATA%\OyunMerkezi`, Linux'ta
`~/.local/share/OyunMerkezi` klasöründe.

| Ad | İçinde ne var? |
|---|---|
| `oyunmerkezi.db` | Oyun listesi, notlar, süreler, istek listesi ve ayarlar |
| `yedekler` | Kayıt yedekleri |
| `ekran-goruntuleri` | Günlüğe eklediğiniz görüntüler |
| `kapaklar` | Seçtiğiniz ve indirilen kapaklar |

Program yalnızca şu yerlere bağlanır:

- **Steam ve Epic:** Kapaklar ve Steam fiyatları için. Steam dışındaki oyunların adı, kapağı başka
  yerde bulunamazsa Steam mağazasında aranır.
- **IsThereAnyDeal:** Anahtar girdiyseniz diğer mağazaların fiyatları için. Anahtarınız
  veritabanında şifrelenmeden saklanır ve yalnızca bu siteye gönderilir.
- **GitHub:** Yeni sürüm için.

## Geliştirme

Rust, egui/eframe ve SQLite ile yazılmıştır.

1. [Rust](https://rustup.rs)'ı kurun. Windows'ta kurulum sırasında istenen Visual Studio C++ Build
   Tools ve Windows SDK, Linux'ta bir C derleyicisi (`build-essential`) ve `cmake` gereklidir.
2. Proje klasöründe `cargo run --release` çalıştırın. Program `target/release` klasöründe oluşur.

Testler için `cargo test`, internet gerektirenler için `cargo test -- --ignored` kullanın. Linux'ta
AppImage'ı `linux/appimage.sh target/release/oyun-merkezi OyunMerkezi-x86_64.AppImage` oluşturur.
Windows sürümü Linux'ta `mingw-w64` ile de derlenebilir:
`cargo build --release --target x86_64-pc-windows-gnu`

İşletim sistemine özgü kod `src/platform` altındadır. Her sistemin klasörü aynı modülleri sunar.
Her gönderimde GitHub Actions programı Windows'ta ve Linux'ta test edip derler.

### Yeni sürüm yayımlama

1. `Cargo.toml` içindeki `version` değerini yükseltip `cargo check` çalıştırın (`Cargo.lock` da
   güncellenir). `SURUM_NOTLARI.md` dosyasına bu sürümde değişenleri yazıp gönderin.
2. GitHub'da "Draft a new release" sayfasını açın. Sürüm numarasıyla etiket oluşturun (örneğin
   `v0.7.1`), hedef olarak kodun bulunduğu dalı seçin, "Set as a pre-release" kutusunu işaretleyip
   yayımlayın.

GitHub Actions programı derleyip sürüme ekler ve ön sürümü asıl sürüme çevirir; kurulu kopyalar onu
bundan sonra görür. Etiketi `git push origin v0.7.1` ile göndermek de aynı işi yapar.

## Teşekkür

Fiyat verileri Steam mağazasından ve [IsThereAnyDeal](https://isthereanydeal.com)'den alınır.
Arayüzde SIL Open Font License ile dağıtılan Barlow yazı tipi kullanılır (`assets/fonts/OFL.txt`).
Bu proje adı geçen mağazalarla ve IsThereAnyDeal ile bağlantılı değildir. Oyun adları ve kapakları
sahiplerine aittir.
