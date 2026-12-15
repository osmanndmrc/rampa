//! User-visible strings in English and Turkish.

use std::sync::LazyLock;

use objc2::rc::Retained;
use objc2_foundation::{NSLocale, NSString};

static TURKISH: LazyLock<bool> = LazyLock::new(|| {
    NSLocale::preferredLanguages()
        .firstObject()
        .is_some_and(|language| is_turkish(&language.to_string()))
});

#[derive(Debug, Clone, Copy)]
pub enum Text {
    Search,
    NoResults,
    Folder,
    Applications,
    Page,
    Settings,
    SettingsMenu,
    Columns,
    Rows,
    IconSize,
    ShowNames,
    Shortcut,
    PressKeys,
    Space,
    OpenAtLogin,
    Pinch,
    TrackpadSettings,
    Reset,
    SortByName,
    SortQuestion,
    Sort,
    ImportLaunchpad,
    ImportQuestion,
    Import,
    ImportEmpty,
    ImportFailed,
    ArrangementLost,
    CheckUpdates,
    CheckNow,
    Checking,
    UpToDate,
    UpdateAvailable,
    Update,
    Updating,
    CheckFailed,
    UpdateFailed,
    UpdateByHand,
    OpenDownloadPage,
    Ok,
    Cancel,
    Quit,
    Edit,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

impl Text {
    pub fn get(self) -> Retained<NSString> {
        let (english, turkish) = self.translations();
        NSString::from_str(if *TURKISH { turkish } else { english })
    }

    fn translations(self) -> (&'static str, &'static str) {
        match self {
            Self::Search => ("Search", "Ara"),
            Self::NoResults => ("No Results", "Sonuç Yok"),
            Self::Folder => ("Folder", "Klasör"),
            Self::Applications => ("Applications", "Uygulamalar"),
            Self::Page => ("Page", "Sayfa"),
            Self::Settings => ("Rampa Settings", "Rampa Ayarları"),
            Self::SettingsMenu => ("Settings…", "Ayarlar…"),
            Self::Columns => ("Columns", "Sütun"),
            Self::Rows => ("Rows", "Satır"),
            Self::IconSize => ("Icon size", "İkon boyutu"),
            Self::ShowNames => ("Show app names", "Uygulama adlarını göster"),
            Self::Shortcut => ("Shortcut", "Kısayol"),
            Self::PressKeys => ("Press keys…", "Tuşlara bas…"),
            Self::Space => ("Space", "Boşluk"),
            Self::OpenAtLogin => ("Open at login", "Girişte başlat"),
            Self::Pinch => (
                "Pinch with 3 to 5 fingers to open",
                "3-5 parmakla kıstırınca aç",
            ),
            Self::TrackpadSettings => ("Trackpad Settings…", "Trackpad Ayarları…"),
            Self::Reset => ("Restore Defaults", "Varsayılana Dön"),
            Self::SortByName => ("Sort Apps by Name…", "Uygulamaları Alfabetik Sırala…"),
            Self::SortQuestion => (
                "Sort all apps by name?",
                "Tüm uygulamalar alfabetik sıralansın mı?",
            ),
            Self::Sort => ("Sort", "Sırala"),
            Self::ImportLaunchpad => ("Import from Launchpad…", "Launchpad’den Aktar…"),
            Self::ImportQuestion => (
                "Import your old Launchpad arrangement?",
                "Eski Launchpad düzenin aktarılsın mı?",
            ),
            Self::Import => ("Import", "Aktar"),
            Self::ImportEmpty => (
                "No Launchpad arrangement was found.",
                "Launchpad düzeni bulunamadı.",
            ),
            Self::ImportFailed => (
                "The Launchpad arrangement could not be imported.",
                "Launchpad düzeni aktarılamadı.",
            ),
            Self::ArrangementLost => (
                "Your own arrangement will be lost.",
                "Kendi yaptığın düzen silinir.",
            ),
            Self::CheckUpdates => (
                "Check for updates once a day",
                "Günde bir kez güncelleme ara",
            ),
            Self::CheckNow => ("Check Now", "Şimdi Denetle"),
            Self::Checking => ("Checking…", "Denetleniyor…"),
            Self::UpToDate => ("up to date", "güncel"),
            Self::UpdateAvailable => ("is available", "hazır"),
            Self::Update => ("Update", "Güncelle"),
            Self::Updating => ("Updating…", "Güncelleniyor…"),
            Self::CheckFailed => (
                "Could not check for updates. Try again later.",
                "Güncelleme denetlenemedi. Daha sonra tekrar dene.",
            ),
            Self::UpdateFailed => (
                "The update could not be installed.",
                "Güncelleme kurulamadı.",
            ),
            Self::UpdateByHand => (
                "Rampa has to be in the Applications folder to update itself. You can also download the new version and replace the app by hand.",
                "Rampa’nın kendini güncelleyebilmesi için Uygulamalar klasöründe olması gerekir. Yeni sürümü indirip uygulamayı elle de değiştirebilirsin.",
            ),
            Self::OpenDownloadPage => ("Open Download Page", "İndirme Sayfasını Aç"),
            Self::Ok => ("OK", "Tamam"),
            Self::Cancel => ("Cancel", "Vazgeç"),
            Self::Quit => ("Quit Rampa", "Rampa’dan Çık"),
            Self::Edit => ("Edit", "Düzen"),
            Self::Cut => ("Cut", "Kes"),
            Self::Copy => ("Copy", "Kopyala"),
            Self::Paste => ("Paste", "Yapıştır"),
            Self::SelectAll => ("Select All", "Tümünü Seç"),
        }
    }
}

fn is_turkish(language: &str) -> bool {
    language.split('-').next() == Some("tr")
}

#[cfg(test)]
mod tests {
    use super::is_turkish;

    #[test]
    fn detects_turkish_with_and_without_a_region() {
        assert!(is_turkish("tr"));
        assert!(is_turkish("tr-TR"));
        assert!(!is_turkish("en-TR"));
    }
}
