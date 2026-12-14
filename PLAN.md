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
- [ ] Üstte arama çubuğu; açılınca odak onda, yazınca ızgara süzülür
- [ ] `nucleo-matcher` ile bulanık eşleşme, Türkçe karakter duyarsız; özgün (İngilizce) adla da bulma
- [ ] Ok tuşlarıyla seçim, Enter ile açma, Esc ile önce aramayı temizleme

## Faz 4 — Ayarlar ve yerelleştirme
- [ ] `settings.json`: sütun, satır, ikon boyutu, ad gösterimi
- [ ] Ayarlar penceresi (⌘, ve dişli düğmesi), ızgarada canlı önizleme
- [ ] TR + EN metinler

## Faz 5 — Global kısayol
- [ ] `global-hotkey` ile aç/kapa; kısayolu ayarlardan değiştirme
- [ ] Girişte başlatma
- [ ] Kısayoldan görünür pencereye süreyi ölçme (< 150 ms)
- [ ] Açılış/kapanış animasyonu ("Hareketi Azalt" ayarına uyarak)

## Faz 6 — Düzen ve klasörler
- [ ] `layout.json`: sayfalar, klasörler, atomik yazma, bozuk dosyada varsayılana dönme
- [ ] Basılı tutunca düzenleme modu, sürükle-bırak, sayfalar arası taşıma
- [ ] Klasör oluşturma, açma, adlandırma
- [ ] Ayarlardan düzeni alfabetik sıfırlama

## Faz 7 — Canlı güncelleme
- [ ] `notify` ile klasör izleme; eklenen ve silinen uygulamaları düzene yansıtma
- [ ] Sistem ikon görünümü (açık/koyu/renkli) değişince önbelleği yenileme

## Faz 8 — Eski Launchpad'den geçiş
- [ ] SQLite veritabanını salt okunur açıp sayfa ve klasörleri içe aktarma

## Faz 9 — Yayın
- [ ] VoiceOver erişilebilirliği
- [ ] Uygulama ikonu, README
- [ ] CI, universal binary, DMG, GitHub Release
