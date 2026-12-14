//! Fuzzy matching of app names, ignoring case and diacritics.

use std::cmp::Reverse;

use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32String, chars};

use crate::catalog::App;

/// Searchable names of one app, prepared once.
pub struct Haystack(Vec<Utf32String>);

impl Haystack {
    pub fn new(app: &App) -> Self {
        let mut names = vec![fold(&app.name)];
        // The file name is usually English, so "calculator" also finds
        // "Hesap Makinesi".
        if let Some(stem) = app.path.file_stem().and_then(|stem| stem.to_str()) {
            let stem = fold(stem);
            if stem != names[0] {
                names.push(stem);
            }
        }
        Self(names.into_iter().map(Utf32String::from).collect())
    }
}

pub struct Searcher(Matcher);

impl Searcher {
    pub fn new() -> Self {
        let mut config = Config::DEFAULT;
        config.prefer_prefix = true;
        Self(Matcher::new(config))
    }

    /// Indices of matching items, best first. Ties keep their original order.
    pub fn search<'a>(
        &mut self,
        query: &str,
        items: impl Iterator<Item = &'a Haystack>,
    ) -> Vec<usize> {
        let pattern = Pattern::new(
            &fold(query),
            CaseMatching::Respect,
            Normalization::Never,
            AtomKind::Fuzzy,
        );
        let mut matches: Vec<_> = items
            .enumerate()
            .filter_map(|(index, item)| {
                let names = item.0.iter().enumerate();
                names
                    .filter_map(|(rank, name)| {
                        let score = pattern.score(name.slice(..), &mut self.0)?;
                        // On a tie the visible name beats the file name.
                        Some((score, Reverse(rank)))
                    })
                    .max()
                    .map(|score| (score, index))
            })
            .collect();
        // Scattered letters match almost anything. Hide those results when
        // something clearly better exists.
        let best = matches.iter().map(|((score, _), _)| *score).max();
        matches.retain(|((score, _), _)| best.is_some_and(|best| score * 3 >= best * 2));
        matches.sort_by_key(|&(score, index)| (Reverse(score), index));
        matches.into_iter().map(|(_, index)| index).collect()
    }
}

/// Lowercases and strips diacritics, treating all four Turkish i's as one.
fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        // Drops combining marks: file names are often stored decomposed.
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(|c| if c == 'ı' { 'i' } else { chars::normalize(c) })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search(query: &str, names: &[(&str, &str)]) -> Vec<String> {
        let items: Vec<_> = names
            .iter()
            .map(|(name, file)| {
                Haystack::new(&App {
                    bundle_id: String::new(),
                    name: (*name).into(),
                    path: format!("/Applications/{file}.app").into(),
                    modified: 0,
                })
            })
            .collect();
        Searcher::new()
            .search(query, items.iter())
            .into_iter()
            .map(|index| names[index].0.to_owned())
            .collect()
    }

    #[test]
    fn folds_turkish_letters() {
        assert_eq!(fold("IŞIK İĞNE ıiçöü"), "isik igne iicou");
        assert_eq!(fold("Fotog\u{306}raflar"), "fotograflar");
    }

    #[test]
    fn ignores_diacritics_both_ways() {
        let names = [("Fotoğraflar", "Photos"), ("Takvim", "Calendar")];
        assert_eq!(search("fotograf", &names), ["Fotoğraflar"]);
        assert_eq!(search("tâkvım", &names), ["Takvim"]);
    }

    #[test]
    fn finds_by_original_name() {
        let names = [("Hesap Makinesi", "Calculator"), ("Notlar", "Notes")];
        assert_eq!(search("calc", &names), ["Hesap Makinesi"]);
    }

    #[test]
    fn ranks_prefixes_first() {
        let names = [("App Store", "App Store"), ("Steam", "Steam")];
        assert_eq!(search("st", &names), ["Steam", "App Store"]);
    }

    #[test]
    fn hides_scattered_matches_behind_real_ones() {
        let names = [
            ("Terminal", "Terminal"),
            ("Harita", "Maps"),
            ("Mail", "Mail"),
            ("QuickTime Player", "QuickTime Player"),
        ];
        assert_eq!(search("ma", &names), ["Mail", "Harita"]);
        assert_eq!(search("tmnl", &names), ["Terminal"]);
    }

    #[test]
    fn finds_by_initials() {
        let names = [("Visual Studio Code", "VSC"), ("Vysor", "Vysor")];
        assert_eq!(search("vsc", &names), ["Visual Studio Code"]);
    }

    #[test]
    fn reports_no_match() {
        assert!(search("xyz", &[("Notlar", "Notes")]).is_empty());
    }
}
