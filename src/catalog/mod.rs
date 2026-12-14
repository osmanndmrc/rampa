//! Finds installed applications and their icons off the main thread, and
//! keeps both up to date.
//!
//! One thread does all the work in order, so an old result can never replace
//! a newer one.

mod bundle_info;
mod icon_cache;
mod look;
mod scan;
mod watch;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use std::{mem, thread};

use block2::RcBlock;
use objc2::rc::autoreleasepool;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSNotification, NSString};

pub use icon_cache::Icon;
use icon_cache::IconCache;
use look::Look;
use watch::{Change, Debounce, FolderWatcher};

/// Icon rendering is mostly I/O and decoding; more threads stop helping.
const ICON_THREADS: usize = 4;
/// Installing an app changes thousands of files over several seconds.
const FILES_QUIET: Duration = Duration::from_secs(2);
const FILES_LIMIT: Duration = Duration::from_secs(30);
/// Dragging the slider of the tint colour changes the look many times.
const LOOK_QUIET: Duration = Duration::from_millis(500);
const LOOK_LIMIT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    pub bundle_id: String,
    /// Name as Finder shows it, in the user's language.
    pub name: String,
    pub path: PathBuf,
    /// Bundle modification time in Unix seconds, used to invalidate icons.
    pub modified: u64,
}

/// Delivered on background threads, in the order in which things happened.
pub enum Update {
    /// The complete, sorted list, and the icons that are ready. Those can be
    /// outdated, in which case new ones follow.
    Apps(Vec<App>, Vec<(PathBuf, Icon)>),
    Icon(PathBuf, Icon),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Message {
    Files(Change),
    LookChanged,
    Presented,
}

/// Runs until the process ends.
pub struct Catalog {
    messages: Sender<Message>,
}

impl Catalog {
    pub fn start(on_update: impl Fn(Update) + Send + Sync + 'static) -> Self {
        let (messages, receiver) = mpsc::channel();
        observe_look(messages.clone());
        let changes = messages.clone();
        let spawned = thread::Builder::new()
            .name("catalog".into())
            .spawn(move || {
                let cache = IconCache::open(icon_cache::default_dir(), Look::current());
                Worker::new(scan::roots(), cache, changes, on_update).run(&receiver);
            });
        if let Err(err) = spawned {
            log::error!("cannot start the catalog thread: {err}");
        }
        Self { messages }
    }

    /// Cheap checks for changes that nothing else reports.
    pub fn presented(&self) {
        // Fails only without a catalog thread, which was logged already.
        let _ = self.messages.send(Message::Presented);
    }
}

/// Reports when the user picks another icon style.
fn observe_look(messages: Sender<Message>) {
    let changed = RcBlock::new(move |_: NonNull<NSNotification>| {
        let _ = messages.send(Message::LookChanged);
    });
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    // SAFETY: the block can run on any thread because `Sender` is `Sync`.
    let observer = unsafe {
        center.addObserverForName_object_queue_usingBlock(
            Some(&NSString::from_str(look::CHANGED_NOTIFICATION)),
            None,
            None,
            &changed,
        )
    };
    // Observes for as long as the process runs.
    mem::forget(observer);
}

struct Worker<F> {
    roots: Vec<PathBuf>,
    watcher: FolderWatcher,
    cache: IconCache,
    on_update: F,
    apps: Vec<App>,
    /// Decoded icons and the modification time they belong to. The grid shows
    /// the same images, so this takes no extra memory.
    icons: HashMap<PathBuf, (u64, Icon)>,
    files: Debounce,
    look: Debounce,
    /// The system reported a new look, so cached icons cannot be trusted.
    redraw: bool,
}

impl<F: Fn(Update) + Sync> Worker<F> {
    fn new(roots: Vec<PathBuf>, cache: IconCache, messages: Sender<Message>, on_update: F) -> Self {
        // Watching starts before the first scan, so nothing is missed.
        let watcher = FolderWatcher::new(roots.clone(), move |change| {
            let _ = messages.send(Message::Files(change));
        });
        Self {
            roots,
            watcher,
            cache,
            on_update,
            apps: Vec::new(),
            icons: HashMap::new(),
            files: Debounce::new(FILES_QUIET, FILES_LIMIT),
            look: Debounce::new(LOOK_QUIET, LOOK_LIMIT),
            redraw: false,
        }
    }

    fn run(mut self, messages: &Receiver<Message>) {
        autoreleasepool(|_| {
            let apps = scan::installed_apps(&self.roots);
            self.show(apps);
        });
        loop {
            let due = self.files.due().into_iter().chain(self.look.due()).min();
            let message = match due {
                Some(due) => messages.recv_timeout(due.saturating_duration_since(Instant::now())),
                None => messages.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            if message == Err(RecvTimeoutError::Disconnected) {
                return;
            }
            autoreleasepool(|_| {
                if let Ok(message) = message {
                    self.receive(message);
                }
                self.catch_up();
            });
        }
    }

    fn receive(&mut self, message: Message) {
        let now = Instant::now();
        match message {
            Message::Files(Change::Relevant) => self.files.start(now),
            Message::Files(Change::InsideApp) => self.files.extend(now),
            Message::LookChanged => {
                self.redraw = true;
                self.look.start(now);
            }
            Message::Presented => {
                if self.watcher.watch_missing() {
                    self.files.start(now);
                }
                if Look::current() != self.cache.look() {
                    self.look.start(now);
                }
            }
        }
    }

    fn catch_up(&mut self) {
        if self.look.take(Instant::now()) {
            self.refresh_look();
        }
        if self.files.take(Instant::now()) {
            let apps = scan::installed_apps(&self.roots);
            if apps != self.apps {
                self.show(apps);
            }
        }
    }

    fn show(&mut self, apps: Vec<App>) {
        log::info!("showing {} apps", apps.len());
        self.apps = apps;
        let paths: HashSet<_> = self.apps.iter().map(|app| app.path.as_path()).collect();
        self.icons.retain(|path, _| paths.contains(path.as_path()));
        let ready = self.icons.iter();
        let ready = ready.map(|(path, (_, icon))| (path.clone(), icon.clone()));
        (self.on_update)(Update::Apps(self.apps.clone(), ready.collect()));

        let is_ready = |app: &&App| {
            let icon = self.icons.get(&app.path);
            icon.is_some_and(|(modified, _)| *modified == app.modified)
        };
        let outdated: Vec<_> = self.apps.iter().filter(|app| !is_ready(app)).collect();
        let icons = self.load_icons(&outdated, false);
        self.icons.extend(icons);
        self.cache.prune(&self.apps);
    }

    fn refresh_look(&mut self) {
        let look = Look::current();
        let redraw = mem::take(&mut self.redraw);
        if look == self.cache.look() && !redraw {
            return;
        }
        log::info!("the system draws icons differently, loading them again");
        self.cache.set_look(look);
        let icons = self.load_icons(&self.apps.iter().collect::<Vec<_>>(), redraw);
        self.icons.extend(icons);
        self.cache.prune(&self.apps);
    }

    fn load_icons(&self, apps: &[&App], redraw: bool) -> Vec<(PathBuf, (u64, Icon))> {
        let start = Instant::now();
        let next = AtomicUsize::new(0);
        let icons = Mutex::new(Vec::with_capacity(apps.len()));
        let (cache, on_update) = (&self.cache, &self.on_update);
        thread::scope(|scope| {
            for _ in 0..ICON_THREADS.min(apps.len()) {
                scope.spawn(|| {
                    while let Some(app) = apps.get(next.fetch_add(1, Ordering::Relaxed)) {
                        autoreleasepool(|_| match cache.load(app, redraw) {
                            Ok(icon) => {
                                on_update(Update::Icon(app.path.clone(), icon.clone()));
                                icons
                                    .lock()
                                    .unwrap_or_else(PoisonError::into_inner)
                                    .push((app.path.clone(), (app.modified, icon)));
                            }
                            Err(err) => log::warn!("no icon for {}: {err:#}", app.path.display()),
                        });
                    }
                });
            }
        });
        log::info!("loaded {} icons in {:?}", apps.len(), start.elapsed());
        icons.into_inner().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::*;

    /// Runs a catalog on temporary folders, with shorter delays.
    struct Fixture {
        dir: PathBuf,
        messages: Sender<Message>,
        updates: Receiver<Update>,
    }

    impl Fixture {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("rampa-{name}-{}", std::process::id()));
            let roots = vec![dir.join("Applications"), dir.join("Later")];
            fs::create_dir_all(&roots[0]).unwrap();
            let cache = IconCache::open(Some(dir.join("icons")), Look::current());
            let (messages, receiver) = mpsc::channel();
            let (sender, updates) = mpsc::channel();
            let changes = messages.clone();
            thread::spawn(move || {
                let mut worker = Worker::new(roots, cache, changes, move |update| {
                    let _ = sender.send(update);
                });
                worker.files = Debounce::new(Duration::from_millis(700), Duration::from_secs(5));
                worker.run(&receiver);
            });
            Self {
                dir,
                messages,
                updates,
            }
        }

        fn install(&self, path: &str) {
            let app = self.dir.join(path);
            let id = app.file_stem().unwrap().to_str().unwrap();
            fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
            let plist = format!(
                "<plist version=\"1.0\"><dict><key>CFBundleIdentifier</key>\
                 <string>test.{id}</string></dict></plist>"
            );
            fs::write(app.join("Contents/Info.plist"), plist).unwrap();
        }

        fn remove(&self, path: &str) {
            fs::remove_dir_all(self.dir.join(path)).unwrap();
        }

        /// Names in the next list, and how many icons came with it.
        fn next_apps(&self) -> (Vec<String>, usize) {
            loop {
                match self.updates.recv_timeout(Duration::from_secs(15)).unwrap() {
                    Update::Apps(apps, icons) => {
                        return (apps.into_iter().map(|app| app.name).collect(), icons.len());
                    }
                    Update::Icon(..) => {}
                }
            }
        }

        fn next_icon(&self) -> PathBuf {
            match self.updates.recv_timeout(Duration::from_secs(15)).unwrap() {
                Update::Icon(path, _) => path,
                Update::Apps(..) => panic!("expected an icon"),
            }
        }

        fn expect_nothing(&self) {
            let update = self.updates.recv_timeout(Duration::from_secs(3));
            assert!(update.is_err(), "unexpected update");
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().copied().map(String::from).collect()
    }

    #[test]
    fn follows_installed_and_removed_apps() {
        let fixture = Fixture::new("follow");
        assert_eq!(fixture.next_apps(), (vec![], 0));

        fixture.install("Applications/One.app");
        assert_eq!(fixture.next_apps(), (names(&["One"]), 0));
        let one = fixture.dir.join("Applications/One.app");
        assert_eq!(fixture.next_icon(), one);

        // Neither changes the list.
        fs::write(one.join("Contents/MacOS/one"), "x").unwrap();
        fs::write(fixture.dir.join("Applications/.DS_Store"), "x").unwrap();
        fixture.expect_nothing();

        // The icon of an unchanged app comes along and is not loaded again.
        fixture.install("Applications/Vendor/Two.app");
        assert_eq!(fixture.next_apps(), (names(&["One", "Two"]), 1));
        assert!(fixture.next_icon().ends_with("Vendor/Two.app"));

        fixture.remove("Applications/One.app");
        assert_eq!(fixture.next_apps(), (names(&["Two"]), 1));
        fixture.expect_nothing();
    }

    #[test]
    fn shows_an_app_that_was_incomplete_at_first() {
        let fixture = Fixture::new("partial");
        fixture.next_apps();
        fs::create_dir_all(fixture.dir.join("Applications/One.app/Contents")).unwrap();
        // The list is read without a result in the meantime.
        fixture.expect_nothing();
        fixture.install("Applications/One.app");
        assert_eq!(fixture.next_apps().0, names(&["One"]));
    }

    #[test]
    fn notices_a_folder_that_is_created_later() {
        let fixture = Fixture::new("later");
        fixture.next_apps();
        fixture.install("Later/One.app");
        fixture.messages.send(Message::Presented).unwrap();
        assert_eq!(fixture.next_apps().0, names(&["One"]));
        fixture.install("Later/Two.app");
        assert_eq!(fixture.next_apps().0, names(&["One", "Two"]));

        // Deleting and creating it again does not end the watch.
        fixture.remove("Later");
        assert_eq!(fixture.next_apps().0, names(&[]));
        fixture.install("Later/Three.app");
        assert_eq!(fixture.next_apps().0, names(&["Three"]));
    }

    #[test]
    fn redraws_icons_when_the_look_changes() {
        let fixture = Fixture::new("look");
        fixture.install("Applications/One.app");
        while fixture.next_apps().0.is_empty() {}
        let one = fixture.dir.join("Applications/One.app");
        assert_eq!(fixture.next_icon(), one);

        // Nothing changed, so this has no effect.
        fixture.messages.send(Message::Presented).unwrap();
        fixture.expect_nothing();
        fixture.messages.send(Message::LookChanged).unwrap();
        fixture.messages.send(Message::LookChanged).unwrap();
        assert_eq!(fixture.next_icon(), one);
        fixture.expect_nothing();
        assert_eq!(cached_icons(&fixture.dir.join("icons")), 1);
    }

    fn cached_icons(dir: &Path) -> usize {
        fs::read_dir(dir).unwrap().count()
    }
}
