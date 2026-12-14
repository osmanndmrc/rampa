//! Notices when apps are installed, updated or removed.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use notify::event::{CreateKind, Event, EventKind, MetadataKind, ModifyKind, RemoveKind};
use notify::{Config, RecommendedWatcher, RecursiveMode, Watcher};

use super::scan::MAX_DEPTH;

/// FSEvents collects events for this long before it wakes Rampa up.
const LATENCY: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// The list of apps may be different now.
    Relevant,
    /// Something is being written inside an app, so it may not be complete.
    InsideApp,
}

pub struct FolderWatcher {
    /// `None` when FSEvents is unavailable; the list is then read only once.
    watcher: Option<RecommendedWatcher>,
    /// Folders that did not exist so far.
    missing: Vec<PathBuf>,
}

impl FolderWatcher {
    /// `on_change` runs on a background thread, often thousands of times
    /// while an app is being installed.
    pub fn new(roots: Vec<PathBuf>, on_change: impl Fn(Change) + Send + 'static) -> Self {
        let watched = roots.clone();
        let handler = move |event: notify::Result<Event>| match event {
            Ok(event) => {
                if let Some(change) = classify(&event, &watched) {
                    on_change(change);
                }
            }
            Err(err) => log::warn!("problem while watching the app folders: {err}"),
        };
        let config = Config::default().with_fsevent_latency(LATENCY);
        let watcher = RecommendedWatcher::new(handler, config)
            .inspect_err(|err| log::error!("cannot watch the app folders: {err}"))
            .ok();
        let mut this = Self {
            watcher,
            missing: roots,
        };
        this.watch_missing();
        this
    }

    /// Starts watching folders that were created in the meantime and returns
    /// whether there were any.
    pub fn watch_missing(&mut self) -> bool {
        let Some(watcher) = &mut self.watcher else {
            return false;
        };
        let before = self.missing.len();
        self.missing.retain(|root| {
            if !root.is_dir() {
                return true;
            }
            watcher
                .watch(root, RecursiveMode::Recursive)
                .inspect_err(|err| log::warn!("cannot watch {}: {err}", root.display()))
                .is_err()
        });
        self.missing.len() < before
    }
}

fn classify(event: &Event, roots: &[PathBuf]) -> Option<Change> {
    // Events were dropped, so anything may have happened.
    if event.need_rescan() {
        return Some(Change::Relevant);
    }
    event
        .paths
        .iter()
        .filter_map(|path| roots.iter().find_map(|root| path.strip_prefix(root).ok()))
        .filter_map(|path| classify_path(path, event.kind))
        .min_by_key(|change| *change != Change::Relevant)
}

/// `path` is relative to the watched folder.
fn classify_path(path: &Path, kind: EventKind) -> Option<Change> {
    let ignored = match kind {
        EventKind::Access(_) => true,
        // Launching an app stores the date in an extended attribute.
        EventKind::Modify(ModifyKind::Metadata(MetadataKind::Extended)) => true,
        _ => false,
    };
    if ignored {
        return None;
    }
    let names: Vec<_> = path.iter().collect();
    let app = names
        .iter()
        .position(|name| Path::new(name).extension().is_some_and(|ext| ext == "app"));
    // Mirrors what the scan skips. Installers like to work in hidden folders.
    let folders = &names[..app.map_or(names.len(), |app| app + 1)];
    if folders
        .iter()
        .any(|name| name.as_encoded_bytes().starts_with(b"."))
    {
        return None;
    }

    let Some(app) = app else {
        let file = matches!(
            kind,
            EventKind::Create(CreateKind::File)
                | EventKind::Remove(RemoveKind::File)
                | EventKind::Modify(ModifyKind::Data(_) | ModifyKind::Metadata(_))
        );
        // A folder can bring or take apps. One at the maximum depth cannot.
        return (names.len() < MAX_DEPTH && !file).then_some(Change::Relevant);
    };
    if app >= MAX_DEPTH {
        return None;
    }
    let relevant = match &names[app + 1..] {
        // Also changes the modification time of the app itself.
        [] | [_] => true,
        [_, file] => *file == "Info.plist",
        // Translated names: Resources/tr.lproj/InfoPlist.strings and the like.
        [.., file] => Path::new(file)
            .file_stem()
            .is_some_and(|stem| stem == "InfoPlist"),
    };
    Some(if relevant {
        Change::Relevant
    } else {
        Change::InsideApp
    })
}

/// Delays work until things calm down, but not forever.
pub struct Debounce {
    quiet: Duration,
    limit: Duration,
    /// When the first and the latest change of the current burst happened.
    burst: Option<(Instant, Instant)>,
}

impl Debounce {
    pub const fn new(quiet: Duration, limit: Duration) -> Self {
        Self {
            quiet,
            limit,
            burst: None,
        }
    }

    /// Something happened that needs the work to be done.
    pub fn start(&mut self, now: Instant) {
        self.burst.get_or_insert((now, now)).1 = now;
    }

    /// Something happened that only matters if work is pending already.
    pub fn extend(&mut self, now: Instant) {
        if let Some((_, latest)) = &mut self.burst {
            *latest = now;
        }
    }

    pub fn due(&self) -> Option<Instant> {
        let (first, latest) = self.burst?;
        Some((latest + self.quiet).min(first + self.limit))
    }

    /// Returns `true` once when the work is due.
    pub fn take(&mut self, now: Instant) -> bool {
        let due = self.due().is_some_and(|due| due <= now);
        if due {
            self.burst = None;
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{AccessKind, DataChange, Flag, RenameMode};

    const FOLDER: EventKind = EventKind::Create(CreateKind::Folder);
    const FILE: EventKind = EventKind::Create(CreateKind::File);
    const RENAME: EventKind = EventKind::Modify(ModifyKind::Name(RenameMode::Any));
    const WRITE: EventKind = EventKind::Modify(ModifyKind::Data(DataChange::Content));
    const TOUCH: EventKind = EventKind::Modify(ModifyKind::Metadata(MetadataKind::Any));
    const LAUNCH: EventKind = EventKind::Modify(ModifyKind::Metadata(MetadataKind::Extended));

    fn check(path: &str, kind: EventKind) -> Option<Change> {
        classify_path(Path::new(path), kind)
    }

    #[test]
    fn changes_to_apps_and_folders_are_relevant() {
        for (path, kind) in [
            ("", EventKind::Remove(RemoveKind::Folder)),
            ("A.app", FOLDER),
            ("A.app", RENAME),
            ("A.app", TOUCH),
            ("A.app", EventKind::Any),
            ("A.app/Contents", RENAME),
            ("A.app/Contents/Info.plist", WRITE),
            ("A.app/Contents/Resources/tr.lproj/InfoPlist.strings", FILE),
            ("A.app/Contents/Resources/InfoPlist.loctable", FILE),
            ("Vendor", RENAME),
            ("Vendor/Suite/A.app", FOLDER),
        ] {
            assert_eq!(check(path, kind), Some(Change::Relevant), "{path} {kind:?}");
        }
    }

    #[test]
    fn writing_inside_an_app_only_prolongs_the_wait() {
        for path in [
            "A.app/Contents/MacOS/a",
            "A.app/Contents/Frameworks/Helper.app/Contents/Info.plist",
            "Vendor/A.app/Contents/Resources/a.png",
        ] {
            let change = check(path, FILE);
            assert_eq!(change, Some(Change::InsideApp), "{path}");
        }
    }

    #[test]
    fn events_without_effect_are_ignored() {
        for (path, kind) in [
            ("A.app", LAUNCH),
            ("A.app", EventKind::Access(AccessKind::Any)),
            (".DS_Store", WRITE),
            (".installer/A.app", FOLDER),
            (".A.app/Contents/Info.plist", FILE),
            ("notes.txt", FILE),
            ("Vendor", TOUCH),
            ("1/2/3", FOLDER),
            ("1/2/3/A.app", FOLDER),
        ] {
            assert_eq!(check(path, kind), None, "{path} {kind:?}");
        }
    }

    #[test]
    fn events_are_matched_to_their_root() {
        let roots = [
            PathBuf::from("/Applications"),
            PathBuf::from("/Users/a/Applications"),
        ];
        let event = |path: &str| Event::new(FOLDER).add_path(path.into());
        assert_eq!(
            classify(&event("/Users/a/Applications/A.app"), &roots),
            Some(Change::Relevant)
        );
        assert_eq!(classify(&event("/Users/a/A.app"), &roots), None);
        let dropped = Event::new(EventKind::Other).set_flag(Flag::Rescan);
        assert_eq!(classify(&dropped, &roots), Some(Change::Relevant));
    }

    fn seconds(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    #[test]
    fn work_waits_for_quiet_and_runs_once() {
        let start = Instant::now();
        let mut debounce = Debounce::new(seconds(2), seconds(30));
        assert_eq!(debounce.due(), None);
        assert!(!debounce.take(start));

        debounce.start(start);
        debounce.start(start + seconds(1));
        assert!(!debounce.take(start + seconds(2)));
        assert_eq!(debounce.due(), Some(start + seconds(3)));
        assert!(debounce.take(start + seconds(3)));
        assert!(!debounce.take(start + seconds(60)));
    }

    #[test]
    fn constant_changes_do_not_block_the_work() {
        let start = Instant::now();
        let mut debounce = Debounce::new(seconds(2), seconds(30));
        let runs = (0..=90)
            .map(|second| start + seconds(second))
            .filter(|now| {
                debounce.start(*now);
                debounce.take(*now)
            })
            .count();
        // At 30 s and, counted from the next change, at 61 s.
        assert_eq!(runs, 2);
    }

    #[test]
    fn minor_changes_extend_a_burst_but_never_start_one() {
        let start = Instant::now();
        let mut debounce = Debounce::new(seconds(2), seconds(30));
        debounce.extend(start);
        assert_eq!(debounce.due(), None);

        debounce.start(start);
        debounce.extend(start + seconds(1));
        assert_eq!(debounce.due(), Some(start + seconds(3)));
        debounce.extend(start + seconds(29));
        assert_eq!(debounce.due(), Some(start + seconds(30)));
    }
}
