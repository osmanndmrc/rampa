//! Imports the arrangement of the Launchpad that macOS 26 removed.
//!
//! Its database is a tree: the root holds pages, pages hold apps and folders,
//! and folders hold pages of their own with the apps inside.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::Context;
use objc2_foundation::{NSString, NSTemporaryDirectory, NSURL};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row};

use crate::layout::{Entry, Layout};

/// Inside the folder that `getconf DARWIN_USER_DIR` prints.
const DATABASE: &str = "com.apple.dock.launchpad/db/db";

/// Values of `items.type`.
const FOLDER: i64 = 2;
const PAGE: i64 = 3;
const APP: i64 = 4;

/// Pages whose `uuid` starts like this are Launchpad's own and never shown.
const HOLDING_PAGE: &str = "HOLDINGPAGE";

/// A row of `items` with the details that belong to it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Item {
    id: i64,
    kind: i64,
    parent: i64,
    uuid: String,
    /// Only apps have one.
    bundle_id: Option<String>,
    /// Only folders have one.
    title: Option<String>,
}

pub fn is_available() -> bool {
    database().is_some_and(|path| path.is_file())
}

/// Reads the old arrangement. `None` means that there is no database, or no
/// app in it.
pub fn import() -> anyhow::Result<Option<Layout>> {
    let Some(path) = database() else {
        return Ok(None);
    };
    if !path.try_exists()? {
        return Ok(None);
    }
    let connection = open(&path).context("cannot open the Launchpad database")?;
    let Some((root, items)) = read(&connection).context("cannot read the Launchpad database")?
    else {
        return Ok(None);
    };
    let layout = to_layout(root, &items);
    log::info!("read {} pages from Launchpad", layout.sections.len());
    Ok((!layout.sections.is_empty()).then_some(layout))
}

fn database() -> Option<PathBuf> {
    // The user's folder is `…/0`, right next to the temporary one, `…/T`.
    let temporary = PathBuf::from(NSTemporaryDirectory().to_string());
    Some(temporary.parent()?.join("0").join(DATABASE))
}

/// Opens the file without ever writing to it or to the files next to it.
fn open(path: &Path) -> anyhow::Result<Connection> {
    let path = path.to_str().context("the path is not valid UTF-8")?;
    // Escapes characters that have a meaning in a URI.
    let url = NSURL::fileURLWithPath(&NSString::from_str(path))
        .absoluteString()
        .context("the path has no URL")?;
    Ok(Connection::open_with_flags(
        format!("{url}?mode=ro&immutable=1"),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )?)
}

/// Returns the root's identifier and all items in the order Launchpad shows
/// them, or `None` when there is no root.
fn read(connection: &Connection) -> rusqlite::Result<Option<(i64, Vec<Item>)>> {
    let root = connection
        .query_row(
            "SELECT CAST(value AS INTEGER) FROM dbinfo
             WHERE key = 'launchpad_root' AND value IS NOT NULL",
            [],
            |row| row.get(0),
        )
        .optional()?;
    let Some(root) = root else {
        return Ok(None);
    };

    let mut statement = connection.prepare(
        "SELECT items.rowid, items.type, items.parent_id, ifnull(items.uuid, ''),
                apps.bundleid, groups.title
         FROM items
         LEFT JOIN apps ON apps.item_id = items.rowid
         LEFT JOIN groups ON groups.item_id = items.rowid
         ORDER BY items.parent_id, items.ordering, items.rowid",
    )?;
    let mut rows = statement.query([])?;
    let mut items = Vec::new();
    while let Some(row) = rows.next()? {
        match read_item(row) {
            Ok(item) => items.push(item),
            Err(err) => log::warn!("skipping a damaged Launchpad item: {err}"),
        }
    }
    Ok(Some((root, items)))
}

fn read_item(row: &Row) -> rusqlite::Result<Item> {
    Ok(Item {
        id: row.get(0)?,
        kind: row.get(1)?,
        parent: row.get(2)?,
        uuid: row.get(3)?,
        bundle_id: row.get(4)?,
        title: row.get(5)?,
    })
}

/// Turns every page into a section. `items` are in display order.
///
/// The tree is only followed down to the levels that Launchpad uses, so items
/// that contain each other cannot cause a loop.
fn to_layout(root: i64, items: &[Item]) -> Layout {
    let mut children: HashMap<i64, Vec<&Item>> = HashMap::new();
    for item in items {
        children.entry(item.parent).or_default().push(item);
    }
    let children = |parent: i64| children.get(&parent).into_iter().flatten().copied();
    let pages = |parent: i64| children(parent).filter(|item| is_page(item));

    let folder = |item: &Item| {
        let apps: Vec<_> = pages(item.id)
            .flat_map(|page| children(page.id))
            .filter_map(app)
            .collect();
        (!apps.is_empty()).then(|| Entry::Folder {
            name: item.title.clone().unwrap_or_default(),
            apps,
        })
    };
    let entry = |item: &Item| match item.kind {
        FOLDER => folder(item),
        _ => app(item).map(Entry::App),
    };
    Layout {
        sections: pages(root)
            .map(|page| children(page.id).filter_map(entry).collect())
            .filter(|section: &Vec<_>| !section.is_empty())
            .collect(),
    }
}

fn is_page(item: &Item) -> bool {
    if item.kind != PAGE {
        log::warn!("skipping Launchpad item {}: not a page", item.id);
        return false;
    }
    !item.uuid.starts_with(HOLDING_PAGE)
}

fn app(item: &Item) -> Option<String> {
    let bundle_id = item.bundle_id.clone().filter(|id| !id.is_empty());
    if item.kind != APP || bundle_id.is_none() {
        log::warn!("skipping Launchpad item {}: not an app", item.id);
        return None;
    }
    bundle_id
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tables and columns that matter, as Launchpad creates them.
    const SCHEMA: &str = "
        CREATE TABLE dbinfo (key VARCHAR, value VARCHAR);
        CREATE TABLE items (rowid INTEGER PRIMARY KEY ASC, uuid VARCHAR, flags INTEGER,
            type INTEGER, parent_id INTEGER NOT NULL, ordering INTEGER);
        CREATE TABLE apps (item_id INTEGER PRIMARY KEY, title VARCHAR, bundleid VARCHAR);
        CREATE TABLE groups (item_id INTEGER PRIMARY KEY, category_id INTEGER, title VARCHAR);
        INSERT INTO dbinfo VALUES ('launchpad_root', '1');
        INSERT INTO items VALUES (1, 'ROOTPAGE', NULL, 1, 0, 0);";

    fn database_with(rows: &str) -> Connection {
        let connection = Connection::open_in_memory().unwrap();
        connection.execute_batch(SCHEMA).unwrap();
        connection.execute_batch(rows).unwrap();
        connection
    }

    fn import_from(rows: &str) -> Layout {
        let (root, items) = read(&database_with(rows)).unwrap().unwrap();
        to_layout(root, &items)
    }

    fn item(id: i64, kind: i64, parent: i64) -> Item {
        Item {
            id,
            kind,
            parent,
            bundle_id: (kind == APP).then(|| format!("app.{id}")),
            ..Item::default()
        }
    }

    fn apps(ids: &[i64]) -> Vec<Entry> {
        let key = |id| Entry::App(format!("app.{id}"));
        ids.iter().map(key).collect()
    }

    #[test]
    fn reads_pages_and_folders_in_order() {
        // Folder 20 has two pages, and everything is stored out of order.
        let layout = import_from(
            "INSERT INTO items VALUES
                (2, 'HOLDINGPAGE', NULL, 3, 1, 0), (11, 'B', 0, 3, 1, 2), (10, 'A', 0, 3, 1, 1),
                (20, 'F', 0, 2, 10, 1), (22, 'F2', 0, 3, 20, 1), (21, 'F1', 0, 3, 20, 0),
                (30, 'a', 0, 4, 10, 2), (31, 'b', 0, 4, 10, 0), (32, 'c', 0, 4, 22, 0),
                (33, 'd', 0, 4, 21, 1), (34, 'e', 0, 4, 21, 0), (35, 'f', 0, 4, 11, 0),
                (36, 'g', 0, 4, 2, 0);
             INSERT INTO groups VALUES (10, NULL, NULL), (20, NULL, 'Tools');
             INSERT INTO apps SELECT rowid, 'Title', 'app.' || rowid FROM items WHERE type = 4;",
        );
        let folder = Entry::Folder {
            name: "Tools".into(),
            apps: vec!["app.34".into(), "app.33".into(), "app.32".into()],
        };
        let mut first = apps(&[31, 30]);
        first.insert(1, folder);
        assert_eq!(layout.sections, [first, apps(&[35])]);
    }

    #[test]
    fn skips_damaged_rows() {
        // A type that is text, an app without details and one without an identifier.
        let layout = import_from(
            "INSERT INTO items VALUES (10, 'A', 0, 3, 1, 1), (30, 'a', 0, 'oops', 10, 0),
                (31, 'b', 0, 4, 10, 1), (32, NULL, 0, 4, 10, 2), (33, 'd', 0, 4, 10, 3);
             INSERT INTO apps VALUES (30, 'a', 'app.30'), (32, 'c', 'app.32'), (33, 'd', '');",
        );
        assert_eq!(layout.sections, [apps(&[32])]);
    }

    #[test]
    fn needs_a_root_and_the_tables() {
        let connection = database_with("DELETE FROM dbinfo;");
        assert_eq!(read(&connection).unwrap(), None);
        assert!(read(&Connection::open_in_memory().unwrap()).is_err());
    }

    #[test]
    fn drops_empty_pages_and_folders() {
        let items = [
            item(10, PAGE, 1),
            item(11, PAGE, 1),
            item(20, FOLDER, 11),
            item(21, PAGE, 20),
            item(12, PAGE, 1),
            item(30, APP, 12),
        ];
        assert_eq!(to_layout(1, &items).sections, [apps(&[30])]);
        assert_eq!(to_layout(1, &[]), Layout::default());
    }

    #[test]
    fn survives_items_that_contain_each_other() {
        let items = [
            // The root sits inside its own page.
            item(1, 1, 10),
            item(10, PAGE, 1),
            item(30, APP, 10),
            // A folder inside a folder, which is also its parent.
            item(20, FOLDER, 21),
            item(21, PAGE, 20),
            // A page that contains itself.
            item(22, PAGE, 22),
            // An app directly in the root.
            item(31, APP, 1),
        ];
        assert_eq!(to_layout(1, &items).sections, [apps(&[30])]);
    }

    #[test]
    fn opens_files_read_only() {
        let path = std::env::temp_dir().join(format!("rampa ?#%-{}", std::process::id()));
        Connection::open(&path)
            .unwrap()
            .execute_batch(SCHEMA)
            .unwrap();
        let connection = open(&path).unwrap();
        let items = read(&connection).unwrap();
        let written = connection.execute("DELETE FROM items", []);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(items.unwrap().1.len(), 1);
        assert!(written.is_err());
    }

    /// Run with `cargo test real_database -- --ignored --nocapture`. Prints
    /// only counts, since the content is private.
    #[test]
    #[ignore = "needs this Mac's own Launchpad database"]
    fn real_database() {
        let output = std::process::Command::new("getconf")
            .arg("DARWIN_USER_DIR")
            .output()
            .unwrap();
        let folder = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
        assert_eq!(database(), Some(folder.join(DATABASE)));

        let start = std::time::Instant::now();
        let layout = import().unwrap().unwrap();
        println!("imported in {:?}", start.elapsed());
        for section in &layout.sections {
            let folders: Vec<_> = section
                .iter()
                .filter_map(|entry| match entry {
                    Entry::Folder { apps, .. } => Some(apps.len()),
                    Entry::App(_) => None,
                })
                .collect();
            println!("page: {} items, folders of {folders:?}", section.len());
        }
    }
}
