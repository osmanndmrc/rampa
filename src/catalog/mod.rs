//! Finds installed applications and their icons off the main thread.

mod bundle_info;
mod icon_cache;
mod scan;

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Instant;

use objc2::rc::autoreleasepool;

pub use icon_cache::Icon;
use icon_cache::IconCache;

/// Icon rendering is mostly I/O and decoding; more threads stop helping.
const ICON_THREADS: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    pub bundle_id: String,
    /// Name as Finder shows it, in the user's language.
    pub name: String,
    pub path: PathBuf,
    /// Bundle modification time in Unix seconds, used to invalidate icons.
    pub modified: u64,
}

/// Scans in the background. `on_apps` runs once with the sorted list, then
/// `on_icon` once per icon. Both run on background threads.
pub fn load(
    on_apps: impl FnOnce(Vec<App>) + Send + 'static,
    on_icon: impl Fn(PathBuf, Icon) + Send + Sync + 'static,
) {
    let spawned = thread::Builder::new()
        .name("catalog".into())
        .spawn(move || {
            let start = Instant::now();
            let apps = autoreleasepool(|_| scan::installed_apps());
            log::info!("found {} apps in {:?}", apps.len(), start.elapsed());
            on_apps(apps.clone());

            let cache = IconCache::open();
            load_icons(&apps, &cache, &on_icon);
            cache.prune(&apps);
            log::info!("icons ready after {:?}", start.elapsed());
        });
    if let Err(err) = spawned {
        log::error!("cannot start the catalog thread: {err}");
    }
}

fn load_icons(apps: &[App], cache: &IconCache, on_icon: &(impl Fn(PathBuf, Icon) + Sync)) {
    let next = AtomicUsize::new(0);
    thread::scope(|scope| {
        for _ in 0..ICON_THREADS {
            scope.spawn(|| {
                while let Some(app) = apps.get(next.fetch_add(1, Ordering::Relaxed)) {
                    autoreleasepool(|_| match cache.load(app) {
                        Ok(icon) => on_icon(app.path.clone(), icon),
                        Err(err) => log::warn!("no icon for {}: {err:#}", app.path.display()),
                    });
                }
            });
        }
    });
}
