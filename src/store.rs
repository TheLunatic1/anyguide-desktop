//! Saved maps: which controls each app has. Kept on this PC, in SQLite.

use std::path::PathBuf;

use anyhow::{Context, Result};
use rusqlite::{Connection, params};

use crate::ui::Control;

/// Kinds whose names are often someone's files, messages or tab titles.
/// They can be pointed at, but are never written to a map.
const PERSONAL: &[&str] = &[
    "DataItem",
    "Edit",
    "Hyperlink",
    "ListItem",
    "TabItem",
    "TreeItem",
];

const SCHEMA: &str = "
    PRAGMA foreign_keys = ON;
    CREATE TABLE IF NOT EXISTS apps (
        id INTEGER PRIMARY KEY,
        exe TEXT NOT NULL,
        version TEXT NOT NULL,
        language TEXT NOT NULL,
        UNIQUE (exe, version, language)
    );
    CREATE TABLE IF NOT EXISTS controls (
        app INTEGER NOT NULL REFERENCES apps(id) ON DELETE CASCADE,
        kind TEXT NOT NULL,
        name TEXT NOT NULL,
        automation_id TEXT NOT NULL,
        shortcut TEXT NOT NULL,
        help TEXT NOT NULL,
        PRIMARY KEY (app, kind, name, automation_id)
    ) WITHOUT ROWID;";

/// One version of one app in one language. Any of these can change the labels.
pub struct App {
    pub exe: String,
    pub version: String,
    pub language: String,
}

pub struct SavedMap {
    pub app: App,
    pub controls: u32,
}

pub struct Store {
    db: Connection,
}

impl Store {
    pub fn open() -> Result<Self> {
        let base = std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA is not set")?;
        let folder = PathBuf::from(base).join("AnyGuide");
        std::fs::create_dir_all(&folder)?;
        Self::with(Connection::open(folder.join("maps.db"))?)
    }

    fn with(db: Connection) -> Result<Self> {
        db.execute_batch(SCHEMA)?;
        Ok(Self { db })
    }

    /// Adds what was seen to the app's map and returns how many were saved.
    /// Controls that are not visible right now stay, so maps grow with use.
    pub fn save(&mut self, app: &App, controls: &[Control]) -> Result<usize> {
        let key = params![app.exe, app.version, app.language];
        let tx = self.db.transaction()?;
        tx.execute(
            "INSERT OR IGNORE INTO apps (exe, version, language) VALUES (?1, ?2, ?3)",
            key,
        )?;
        let id: i64 = tx.query_row(
            "SELECT id FROM apps WHERE exe = ?1 AND version = ?2 AND language = ?3",
            key,
            |row| row.get(0),
        )?;
        let mut saved = 0;
        for c in controls {
            if PERSONAL.contains(&c.kind.as_str()) {
                continue;
            }
            tx.execute(
                "INSERT OR REPLACE INTO controls (app, kind, name, automation_id, shortcut, help)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![id, c.kind, c.name, c.automation_id, c.shortcut, c.help],
            )?;
            saved += 1;
        }
        tx.commit()?;
        Ok(saved)
    }

    pub fn apps(&self) -> Result<Vec<SavedMap>> {
        let mut query = self.db.prepare(
            "SELECT exe, version, language, (SELECT COUNT(*) FROM controls WHERE app = apps.id)
             FROM apps ORDER BY exe, version",
        )?;
        let rows = query.query_map([], |row| {
            Ok(SavedMap {
                app: App {
                    exe: row.get(0)?,
                    version: row.get(1)?,
                    language: row.get(2)?,
                },
                controls: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        Store::with(Connection::open_in_memory().unwrap()).unwrap()
    }

    fn app(version: &str) -> App {
        App {
            exe: "demo.exe".into(),
            version: version.into(),
            language: "en-US".into(),
        }
    }

    fn control(kind: &str, name: &str) -> Control {
        Control {
            kind: kind.into(),
            name: name.into(),
            automation_id: String::new(),
            shortcut: String::new(),
            help: String::new(),
            enabled: true,
        }
    }

    #[test]
    fn maps_grow_without_duplicates() {
        let mut store = store();
        let (save, open) = (control("Button", "Save"), control("Button", "Open"));
        store.save(&app("1"), std::slice::from_ref(&save)).unwrap();
        store.save(&app("1"), &[save, open]).unwrap();
        let apps = store.apps().unwrap();
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].controls, 2);
    }

    #[test]
    fn each_version_has_its_own_map() {
        let mut store = store();
        store.save(&app("1"), &[control("Button", "Save")]).unwrap();
        store.save(&app("2"), &[control("Button", "Save")]).unwrap();
        assert_eq!(store.apps().unwrap().len(), 2);
    }

    #[test]
    fn personal_content_is_never_saved() {
        let mut store = store();
        let personal = [
            control("ListItem", "salary.xlsx"),
            control("TabItem", "Inbox"),
        ];
        assert_eq!(store.save(&app("1"), &personal).unwrap(), 0);
        assert_eq!(store.apps().unwrap()[0].controls, 0);
    }
}
