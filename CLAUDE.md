# CLAUDE.md — Rampa

> İsim kesinleşti: **Rampa**.

## Proje nedir?
Rampa, macOS 26 Tahoe'da kaldırılan klasik **Launchpad**'in yerine geçen, **tamamen native Rust** ile yazılmış, açık kaynak (MIT) bir uygulama başlatıcı.
Tam ekran, bulanık arka planlı, sayfalı ikon ızgarası; arama, klasörler, sürükle-bırak düzenleme.

Diğer alternatiflerin (LaunchNext, LaunchOS, Launchy, LaunchBack…) hepsi Swift. Rampa'nın farkı: **saf Rust, küçük binary, hızlı açılış.**

## Kesin kurallar
- **Swift / Objective-C dosyası yok, Electron/Tauri/webview yok.** macOS API'lerine yalnızca `objc2` ailesi crate'leri üzerinden erişilir.
- Hedef: **macOS 13+** (Tahoe öncelikli), **Apple Silicon + Intel** (universal binary).
- UI tek thread'de (main thread). Ağır işler (tarama, ikon çıkarma) arka thread'de; sonuç main thread'e `dispatch` ile döner.
- `unsafe` blokları küçük tutulur, her birinin üstünde `// SAFETY:` açıklaması olur.
- Kod, yorumlar, commit mesajları **İngilizce**. Kullanıcıya görünen metinler TR + EN yerelleştirilir.
- Panik yerine `Result` + `anyhow`/`thiserror`. Uygulama hiçbir durumda çökmemeli; bozuk bir ikon ya da bundle atlanır ve loglanır.
- Yeni bağımlılık eklemeden önce gerçekten gerekli mi diye düşün; binary küçük kalmalı.

## Teknoloji seçimleri
| İhtiyaç | Crate / API |
|---|---|
| AppKit / Foundation | `objc2`, `objc2-foundation`, `objc2-app-kit` |
| Core Animation | `objc2-quartz-core` (her ikon bir `CALayer`) |
| Bloklar | `block2` |
| Bulanık arka plan | `NSVisualEffectView`, material `.fullScreenUI`, blending `.behindWindow` |
| Global kısayol | `global-hotkey` |
| 3–5 parmak kıstırma | Özel `MultitouchSupport` framework'ü, `CFBundle` (`objc2-core-foundation`) ile çalışma anında yüklenir; herkese açık API'si yok |
| Klasör izleme | `notify` (FSEvents) |
| Bulanık arama | `nucleo-matcher` |
| Kayıt | `serde`, `serde_json` |
| Eski Launchpad DB | `rusqlite` (bundled) |
| Log | `log` + `oslog` (Console.app'te görünsün) |

## Klasör yapısı (hedef)
```
rampa/
├── Cargo.toml
├── CLAUDE.md
├── PLAN.md
├── README.md
├── LICENSE                  # MIT
├── assets/
│   ├── Info.plist           # LSUIElement=true, CFBundleIdentifier=dev.papership.rampa
│   └── AppIcon.icns
├── scripts/
│   ├── bundle.sh            # target/ → Rampa.app
│   └── dmg.sh
├── src/
│   ├── main.rs              # NSApplication kurulumu, run loop
│   ├── app_delegate.rs
│   ├── window.rs            # tam ekran kenarsız pencere + blur
│   ├── grid/
│   │   ├── mod.rs           # ızgara yerleşimi, sayfa hesabı
│   │   ├── icon_layer.rs    # tek ikon CALayer + etiket
│   │   └── paging.rs        # yatay kaydırma, sayfa noktaları
│   ├── catalog/
│   │   ├── scan.rs          # uygulama klasörlerini tarama
│   │   ├── bundle_info.rs   # Info.plist okuma, yerelleştirilmiş ad
│   │   └── icon_cache.rs    # NSWorkspace ikon → PNG önbellek
│   ├── search.rs
│   ├── layout.rs            # kullanıcı düzeni (sayfalar, klasörler) + JSON kayıt
│   ├── edit_mode.rs         # sallanma, sürükle-bırak, klasör oluşturma
│   ├── hotkey.rs
│   ├── launch.rs            # NSWorkspace.openApplication
│   ├── migrate.rs           # eski Launchpad SQLite içe aktarma
│   ├── settings.rs
│   └── i18n.rs
└── .github/workflows/
    ├── ci.yml               # fmt, clippy, test, build
    └── release.yml          # universal binary, DMG, GitHub Release
```

## Komutlar
```bash
cargo build                      # debug
cargo run                        # doğrudan çalıştır (bundle olmadan)
cargo clippy -- -D warnings      # commit öncesi zorunlu
cargo fmt
cargo test
./scripts/bundle.sh              # target/release/Rampa.app üretir
open target/release/Rampa.app
```

## Veri konumları
- Düzen: `~/Library/Application Support/Rampa/layout.json`
- Ayarlar: `~/Library/Application Support/Rampa/settings.json`
- İkon önbelleği: `~/Library/Caches/Rampa/icons/<bundle-id>-<mtime>-<look>.png` (`look`: sistemin ikon görünümü ayarları + macOS sürümünün özeti)
- Eski Launchpad DB (yalnızca okunur): `$(getconf DARWIN_USER_DIR)com.apple.dock.launchpad/db/db`

## Çalışma şekli
- `PLAN.md`'deki fazları **sırayla** uygula. Bir fazı bitirince ilgili kutucukları işaretle.
- Her fazın sonunda: `cargo clippy -- -D warnings` ve `cargo fmt` temiz olmalı, uygulama açılıp test edilmiş olmalı.
- Küçük, anlamlı commit'ler at (Conventional Commits: `feat:`, `fix:`, `chore:`…).
- Bir API'nin `objc2` karşılığından emin değilsen docs.rs'te `objc2-app-kit` belgelerine bak; tahminle kod yazma.
- Performans hedefleri: kısayola basıştan görünür pencereye **< 150 ms**; 200+ uygulamada kaydırma **60 fps**.
