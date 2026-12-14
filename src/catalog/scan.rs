//! Walks the standard application folders.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use objc2_foundation::NSString;

use super::{App, bundle_info};

/// Deep enough for vendor folders such as `/Applications/Vendor/Suite/X.app`.
pub const MAX_DEPTH: usize = 3;

pub fn installed_apps(roots: &[PathBuf]) -> Vec<App> {
    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    for path in roots.iter().flat_map(|root| find_bundles(root)) {
        // The same app can be reachable twice, for example through a symlink.
        let canonical = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if !seen.insert(canonical) {
            continue;
        }
        match bundle_info::read(&path) {
            Ok(app) if app.bundle_id == crate::BUNDLE_ID => {}
            Ok(app) => apps.push(app),
            Err(err) => log::warn!("skipping {}: {err:#}", path.display()),
        }
    }
    sort_by_name(apps)
}

/// Some of these may not exist.
pub fn roots() -> Vec<PathBuf> {
    let mut roots = vec![
        PathBuf::from("/Applications"),
        PathBuf::from("/System/Applications"),
        // Safari lives here and is not listed in /Applications.
        PathBuf::from("/System/Cryptexes/App/System/Applications"),
    ];
    if let Some(home) = std::env::home_dir() {
        roots.push(home.join("Applications"));
    }
    roots
}

fn find_bundles(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    walk(root, MAX_DEPTH, &mut found);
    found
}

fn walk(dir: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) => {
            // Optional roots are often missing.
            log::debug!("cannot list {}: {err}", dir.display());
            return;
        }
    };
    for path in entries.flatten().map(|entry| entry.path()) {
        let hidden = path
            .file_name()
            .is_some_and(|name| name.as_encoded_bytes().starts_with(b"."));
        if hidden || !path.is_dir() {
            continue;
        }
        if path.extension().is_some_and(|ext| ext == "app") {
            found.push(path);
        } else if depth > 1 {
            walk(&path, depth - 1, found);
        }
    }
}

/// Sorts the way Finder does, so `Ç` follows `C` and `2` precedes `10`.
fn sort_by_name(apps: Vec<App>) -> Vec<App> {
    let mut keyed: Vec<_> = apps
        .into_iter()
        .map(|app| (NSString::from_str(&app.name), app))
        .collect();
    keyed.sort_by(|(a, app_a), (b, app_b)| {
        Ordering::from(a.localizedStandardCompare(b)).then_with(|| app_a.path.cmp(&app_b.path))
    });
    keyed.into_iter().map(|(_, app)| app).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str) -> App {
        App {
            bundle_id: name.into(),
            name: name.into(),
            path: PathBuf::from(name),
            modified: 0,
        }
    }

    #[test]
    fn finds_nested_bundles_but_not_helpers_inside_them() {
        let root = std::env::temp_dir().join(format!("rampa-scan-{}", std::process::id()));
        for dir in [
            "A.app/Contents/Helper.app",
            "Vendor/B.app",
            ".Hidden.app",
            "1/2/3/TooDeep.app",
        ] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        let mut found = find_bundles(&root);
        found.sort();
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(found, [root.join("A.app"), root.join("Vendor/B.app")]);
    }

    #[test]
    fn sorts_numbers_and_case_naturally() {
        let sorted = sort_by_name(vec![app("App 10"), app("zoom"), app("App 2"), app("Yap")]);
        let names: Vec<_> = sorted.iter().map(|app| app.name.as_str()).collect();
        assert_eq!(names, ["App 2", "App 10", "Yap", "zoom"]);
    }
}
