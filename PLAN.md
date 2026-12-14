# PLAN.md — Rampa

> `CLAUDE.md`'den çıkarılmış taslaktır. Fazlar sırayla uygulanır; biten iş işaretlenir.
> Her faz sonunda `cargo fmt`, `cargo clippy -- -D warnings`, `cargo test` temiz olmalı ve uygulama açılıp denenmelidir.

## Faz 0 — İskelet
- [x] Cargo projesi, lisans, `Info.plist`, `scripts/bundle.sh`
- [x] Tam ekran, kenarsız, bulanık pencere (farenin bulunduğu ekranda)
- [x] Odak kaybında gizlenme, yeniden açınca geri gelme
- [x] `oslog` ile log

## Faz 1 — Uygulama kataloğu
- [x] Uygulama klasörlerini arka thread'de tarama
- [x] Yerelleştirilmiş ad, bundle kimliği; bozuk bundle'ı atlayıp loglama
- [x] İkonları PNG olarak önbelleğe alma, eskiyenleri silme

## Faz 2 — Izgara
- [x] Sayfalı yerleşim (varsayılan 7×5), her ikon bir `CALayer`
- [x] Trackpad, fare tekerleği ve ok tuşlarıyla sayfalama; sayfa noktaları
- [x] Tıklayınca uygulamayı açma, boş alana tıklayınca kapanma

## Faz 3 — Arama ve klavye
- [x] Üstte arama çubuğu; açılınca odak onda, yazınca ızgara süzülür
- [x] `nucleo-matcher` ile bulanık eşleşme, Türkçe karakter duyarsız; özgün (İngilizce) adla da bulma
- [x] Ok tuşlarıyla seçim, Enter ile açma, Esc ile önce aramayı temizleme

## Faz 4 — Ayarlar ve yerelleştirme
- [x] `settings.json`: sütun, satır, ikon boyutu, ad gösterimi
- [x] Ayarlar penceresi (⌘, ve dişli düğmesi), ızgarada canlı önizleme
- [x] TR + EN metinler

## Faz 5 — Global kısayol
- [x] `global-hotkey` ile aç/kapa; kısayolu ayarlardan değiştirme
- [x] Girişte başlatma
- [x] Kısayoldan görünür pencereye süreyi ölçme (< 150 ms)
- [x] Açılış/kapanış animasyonu ("Hareketi Azalt" ayarına uyarak)

## Faz 5b — Trackpad hareketi
- [x] Üç, dört ya da beş parmakla kıstırınca açma, parmakları açınca kapama (ayarlardan kapatılabilir)
- [x] Uyku sonrası trackpad'i yeniden dinleme
- [x] Sonradan bağlanan harici trackpad'i beklemeden tanıma

## Faz 6 — Düzen ve klasörler
- [x] `layout.json`: sayfalar, atomik yazma, bozuk dosyada varsayılana dönme
- [x] Basılı tutunca düzenleme modu, sürükle-bırak, sayfalar arası taşıma
- [x] Klasör oluşturma, açma, adlandırma, dışarı sürükleme
- [x] Ayarlardan düzeni alfabetik sıfırlama

## Faz 7 — Canlı güncelleme
- [x] `notify` ile klasör izleme; eklenen ve silinen uygulamaları düzene yansıtma
- [x] Sistem ikon görünümü (açık/koyu/renkli) değişince önbelleği yenileme

## Faz 8 — Eski Launchpad'den geçiş
- [x] SQLite veritabanını salt okunur açıp sayfa ve klasörleri içe aktarma

## Faz 9 — Yayın
- [x] VoiceOver erişilebilirliği
- [x] Uygulama ikonu, README
- [x] CI ve yayın iş akışları, universal binary, DMG
- [ ] GitHub'da depo açma ve ilk Release (kullanıcı onayı bekliyor)
- [ ] Developer ID ile imzalama ve notarize (Apple Developer hesabı gerekiyor)
