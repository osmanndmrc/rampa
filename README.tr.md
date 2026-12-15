<p align="center">
  <img src="docs/images/hero-tr.jpg" alt="Dizüstü ekranında Rampa: tam ekran uygulama ve klasör ızgarası">
</p>

<p align="center">
  <a href="README.md">English</a> · <b>Türkçe</b>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/macOS-13%2B-1c2b78?logo=apple" alt="macOS 13 ve sonrası">
  <img src="https://img.shields.io/badge/Apple%20Silicon%20%2B%20Intel-universal-1c2b78" alt="Universal: Apple Silicon ve Intel">
  <img src="https://img.shields.io/badge/Rust-%25100-f97427?logo=rust" alt="Rust ile yazıldı">
  <a href="LICENSE"><img src="https://img.shields.io/badge/lisans-MIT-1c2b78" alt="MIT lisansı"></a>
  <a href="https://buymeacoffee.com/osmanndmrc"><img src="https://img.shields.io/badge/Kahve%20%C4%B1smarla-FFDD00?logo=buymeacoffee&logoColor=black" alt="Bana bir kahve ısmarla"></a>
</p>

# Rampa

Rampa, macOS 26 Tahoe ile kaldırılan klasik Launchpad'i geri getirir: uygulamaların tam ekranda, bulanık arka plan üzerinde; sayfalar, klasörler ve aramayla birlikte.

Tamamen Rust ile yazıldı; AppKit ve Core Animation'ı doğrudan kullanır. Swift, Electron ya da web görünümü içermez. Uygulama, mimari başına yaklaşık 3 MB'tır; hem Apple Silicon hem Intel sürümünü içeren disk görüntüsü 2,6 MB'tır (sürüm 0.1.0).

| Klasörler | Arama | Ayarlar |
|:---:|:---:|:---:|
| <img src="docs/images/folder-tr.jpg" alt="On iki uygulamalı açık bir klasör"> | <img src="docs/images/search-tr.jpg" alt="“ma” için arama sonuçları"> | <img src="docs/images/settings-tr.jpg" alt="Ayarlar penceresi"> |

<sub>Arayüzü Rampa'nın kendisi çizdi; arkadaki duvar kâğıdı temsilidir.</sub>

## Özellikler

- Trackpad'de kaydırarak, fare tekerleğiyle ya da ok tuşlarıyla çevrilen uygulama sayfaları
- Türkçe karakterlere takılmayan, uygulamaları özgün İngilizce adlarıyla da bulan bulanık arama
- Sürükleyerek düzenleme: ikonlar sallanana kadar birini basılı tut, sonra istediğin yere, istersen başka bir sayfaya taşı
- Klasörler: oluşturmak için bir uygulamayı başka birinin üzerine bırak
- Değiştirilebilen genel kısayolla ya da 3-5 parmakla kıstırarak açma
- Çalışırken yüklenen ve silinen uygulamaları fark etme
- Veritabanı hâlâ Mac'indeyse eski Launchpad'deki sayfaları ve klasörleri ilk açılışta ya da sonradan ayarlardan içe aktarma
- Sütun, satır, ikon boyutu, uygulama adları ve girişte başlatma ayarları
- Günde bir kez denetlenen, projenin imzasını taşıyan tek tıkla güncelleme
- Mac'inin diline göre Türkçe ya da İngilizce arayüz

## Kurulum

Rampa, Apple Silicon ya da Intel işlemcili bir Mac'te macOS 13 Ventura veya sonrasını gerektirir.

1. `Rampa-<sürüm>.dmg` dosyasını [Releases sayfasından](https://github.com/osmanndmrc/rampa/releases/latest) indir ya da [kendin derle](#derleme).
2. Dosyayı aç ve Rampa'yı Applications (Uygulamalar) klasörüne sürükle.
3. Rampa'yı aç.

### İlk açılış

Apple tarafından onaylanmamış (notarize edilmemiş) sürümler ilk açılışta engellenir. Rampa'ya izin vermek için:

1. Rampa'yı bir kez aç ve uyarıyı, uygulamayı Çöp Sepeti'ne taşımadan kapat.
2. **Sistem Ayarları > Gizlilik ve Güvenlik** bölümünü aç ve **Güvenlik** başlığına in.
3. Rampa ile ilgili iletinin yanındaki **Yine de Aç** düğmesini tıkla ve onayla. Düğme, açma denemesinden sonra yalnızca yaklaşık bir saat görünür.

macOS bunu indirilen her sürüm için bir kez sorar. Her sürümün yanında, indirdiğin dosyayı doğrulaman için bir `.sha256` dosyası bulunur. İki dosya aynı klasördeyken:

```bash
shasum -a 256 -c Rampa-<sürüm>.dmg.sha256
```

## Kullanım

| Ne için | Ne yapmalı |
|---|---|
| Rampa'yı göstermek ya da gizlemek | Control + Option + L ya da Rampa'yı yeniden aç |
| Trackpad ile açmak | 3-5 parmakla kıstır; kapatmak için parmaklarını aç |
| Aramak | Yazmaya başla |
| Uygulama açmak | Tıkla ya da ok tuşlarıyla seçip Return'e bas |
| Düzenlemek | Bir ikonu basılı tut, sonra sürükle |
| Düzenlemeden çıkmak, aramayı temizlemek ya da kapatmak | Esc |
| Ayarları açmak | Command + virgül ya da dişli düğmesi |
| Çıkmak | Command + Q |

Rampa çalışırken Dock'ta görünmez. Kısayolun her zaman hazır olması için ayarlarından **Girişte başlat** seçeneğini aç.

### Kıstırma hareketi

macOS'in de bir kıstırma hareketi vardır; Uygulamalar'ı (macOS 26 öncesinde Launchpad'i) açar. Bu hareket açıksa tek kıstırma ikisini birden tetikler. Kıstırmayı Rampa'ya bırakmak için **Sistem Ayarları > İzleme Dörtgeni > Daha Fazla Hareket** bölümünde **Uygulamalar** ya da **Launchpad** seçeneğini kapat. Rampa'nın ayarlarındaki **Trackpad Ayarları…** düğmesi seni oraya götürür.

Sistemin hareketini kullanmayı sürdürmek istersen Rampa'nın ayarlarından kıstırmayı kapat.

## Gizlilik

- Rampa kullanım verisi toplamaz. Tek bağlantısı güncelleme denetimidir: günde bir kez, bu deponun son sürümünden küçük bir dosya indirip yeni sürüm olup olmadığına bakar. Seninle ilgili hiçbir şey göndermez, ama her indirmede olduğu gibi GitHub IP adresini görür. Durdurmak için ayarlardan **Günde bir kez güncelleme ara** seçeneğini kapat.
- Güncelleme yalnızca **Güncelle**'ye bastığında ve yalnızca bu projenin imzasını taşıyorsa kurulur.
- Erişilebilirlik ya da Giriş İzleme gibi hiçbir izne ihtiyaç duymaz.
- macOS'te sistem genelinde kıstırmayı algılayan herkese açık bir API yoktur. Bu yüzden Rampa, trackpad'i Apple'ın özel MultitouchSupport framework'ü üzerinden okur. Framework yalnızca bu hareket için kullanılır, hareket kapalıyken trackpad okunmaz. Apple framework'ü kaldırırsa yalnızca bu hareket çalışmaz olur.

## Veriler nerede saklanır?

| Ne | Nerede |
|---|---|
| Sayfalar ve klasörler | `~/Library/Application Support/Rampa/layout.json` |
| Ayarlar | `~/Library/Application Support/Rampa/settings.json` |
| Son güncelleme denetimi | `~/Library/Application Support/Rampa/updates.json` |
| İkon önbelleği | `~/Library/Caches/Rampa/icons` |

Kaldırmak için **Girişte başlat** seçeneğini kapat, Rampa'dan çık, uygulamayı ve bu iki `Rampa` klasörünü sil.

## Derleme

Güncel bir kararlı [Rust](https://rustup.rs) sürümü ve Apple'ın Command Line Tools paketi (`xcode-select --install`) gerekir. Bu deponun bir kopyasında:

```bash
cargo run                          # paketlemeden çalıştır
./scripts/bundle.sh                # bu Mac için target/release/Rampa.app
./scripts/bundle.sh --universal    # Apple Silicon ve Intel için
./scripts/dmg.sh                   # target/release/Rampa-<sürüm>.dmg
./scripts/app-icon.py              # assets/AppIcon.icns dosyasını yeniden çiz
```

Universal derleme iki hedefi de gerektirir: `rustup target add aarch64-apple-darwin x86_64-apple-darwin`.

Derlemeler ad hoc imzalanır. Developer ID ile imzalama ve notarize etme adımları `bundle.sh`, `dmg.sh` ve `.github/workflows/release.yml` dosyalarının başında açıklanır.

Bir değişiklik göndermeden önce şunları çalıştır:

```bash
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

## Destek

Rampa ücretsiz ve açık kaynaklıdır. Beğendiysen [bana bir kahve ısmarlayabilirsin](https://buymeacoffee.com/osmanndmrc).

## Teşekkür

Rampa, Anthropic'in yapay zekâ asistanı [Claude](https://claude.com/claude-code)'un yardımıyla geliştirildi.

## Lisans

[MIT](LICENSE). Arama, MPL 2.0 lisanslı [nucleo-matcher](https://crates.io/crates/nucleo-matcher) kütüphanesini değiştirmeden kullanır; kaynak kodu bu bağlantıdadır.

Rampa'nın Apple ile bir bağı yoktur. Launchpad ve macOS, Apple Inc.'in ticari markalarıdır.
