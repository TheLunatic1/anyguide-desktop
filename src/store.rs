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
    // Read from a picture, so it can be anything.
    crate::ui::TEXT,
    "TreeItem",
];

/// The Windows process that draws the frame around Store apps.
pub const STORE_APP_FRAME: &str = "applicationframehost.exe";

/// Programs with nothing to save. Windows itself shows open documents, folders,
/// notifications and the account name on ordinary buttons. The frame is here
/// for when the app inside is not known, so that maps do not mix.
const NEVER_SAVED: &[&str] = &[
    "explorer.exe",
    "lockapp.exe",
    "searchhost.exe",
    "shellexperiencehost.exe",
    "shellhost.exe",
    "startmenuexperiencehost.exe",
    "unknown",
    STORE_APP_FRAME,
];

/// Raised when older maps may hold something that would not be saved today.
const RULES_VERSION: i64 = 1;

const FORGET: &str = "
    PRAGMA secure_delete = ON;
    DELETE FROM controls;
    DELETE FROM apps;";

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
        let rules: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if rules < RULES_VERSION {
            db.execute_batch(FORGET)?;
            db.pragma_update(None, "user_version", RULES_VERSION)?;
        }
        Ok(Self { db })
    }

    /// Adds what was seen to the app's map and returns how many were saved.
    /// Controls that are not visible right now stay, so maps grow with use.
    pub fn save(&mut self, app: &App, controls: &[Control]) -> Result<usize> {
        if NEVER_SAVED.contains(&app.exe.as_str()) {
            return Ok(0);
        }
        let user = std::env::var("USERNAME").unwrap_or_default();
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
            if !belongs_to_app(c, &user) {
                continue;
            }
            // Tooltips can hold content even when the name does not.
            let help = if is_label(&c.help, &user) {
                &c.help
            } else {
                ""
            };
            tx.execute(
                "INSERT OR REPLACE INTO controls (app, kind, name, automation_id, shortcut, help)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![id, c.kind, c.name, c.automation_id, c.shortcut, help],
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

/// Whether a control looks like part of the app, the same for everyone. Losing
/// a few real ones is better than saving something personal.
fn belongs_to_app(c: &Control, user: &str) -> bool {
    // Controls written by a developer nearly always have an id. Ones made from
    // content, such as a contact or a bookmark, usually do not.
    !c.automation_id.is_empty()
        && !c.automation_id.contains(['@', '\\', '/'])
        && !names_user(&c.automation_id, user)
        && !PERSONAL.contains(&c.kind.as_str())
        && is_label(&c.name, user)
}

/// Whether a text reads like a fixed label rather than someone's content.
fn is_label(text: &str, user: &str) -> bool {
    let quotes = ['"', '“', '”', '„', '«', '»', '‘'];
    let file_name = text
        .split('.')
        .skip(1)
        .any(|rest| rest.starts_with(char::is_alphanumeric));
    // Numbers are counts, dates, amounts and phone numbers.
    !text.contains(char::is_numeric)
        && !text.contains(['@', '\\', '\n'])
        && !text.contains(quotes)
        && !file_name
        && text.chars().count() <= 80
        && !names_user(text, user)
}

fn names_user(text: &str, user: &str) -> bool {
    let text = text.to_lowercase();
    user.to_lowercase()
        .split([' ', '.', '_', '-'])
        .filter(|part| part.chars().count() > 2)
        .any(|part| text.contains(part))
}

/// Whether a control repeats part of the window's title, which is often a
/// document, a page or a person: "Close Trip plan".
pub fn shares_title(c: &Control, title: &str) -> bool {
    let long = |s: &str| s.chars().count() > 2;
    let title = title.to_lowercase();
    [&c.name, &c.help].into_iter().any(|text| {
        let text = text.to_lowercase();
        (long(&text) && title.contains(&text))
            || title
                .split(['-', '–', '—', '|'])
                .any(|part| long(part.trim()) && text.contains(part.trim()))
    })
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
            automation_id: "id".into(),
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
            control("Text", "Save"),
        ];
        assert_eq!(store.save(&app("1"), &personal).unwrap(), 0);
        assert_eq!(store.apps().unwrap()[0].controls, 0);
    }

    #[test]
    fn content_on_ordinary_controls_is_not_saved() {
        for (kind, name) in [
            ("MenuItem", "salary.xlsx"),
            ("MenuItem", "Undo typing \"dear diary\""),
            ("Button", "Inbox (3 unread)"),
            ("Button", "Sam Doe, account"),
            ("ComboBox", "me@example.com"),
            ("CheckBox", r"C:\Letters"),
            ("Button", "Call ০১৭"),
        ] {
            let saved = belongs_to_app(&control(kind, name), "sam.doe");
            assert!(!saved, "{name} was saved");
        }
        for name in ["Save as...", "Don't save", "সংরক্ষণ করুন", ""] {
            let saved = belongs_to_app(&control("Button", name), "sam.doe");
            assert!(saved, "{name} was lost");
        }
    }

    #[test]
    fn a_button_made_from_content_is_not_saved() {
        let mut contact = control("Button", "Grandma");
        contact.automation_id.clear();
        assert!(!belongs_to_app(&contact, ""));
    }

    #[test]
    fn title_text_is_personal() {
        let title = "Trip plan - Word";
        assert!(shares_title(&control("Button", "Close Trip plan"), title));
        assert!(shares_title(&control("Button", "Trip plan"), title));
        assert!(!shares_title(&control("Button", "Bold"), title));
        assert!(!shares_title(&control("Button", ""), title));
    }

    #[test]
    fn windows_itself_gets_no_map() {
        let mut store = store();
        let taskbar = App {
            exe: "explorer.exe".into(),
            ..app("1")
        };
        let saved = store.save(&taskbar, &[control("Button", "Start")]);
        assert_eq!(saved.unwrap(), 0);
        assert!(store.apps().unwrap().is_empty());
    }

    #[test]
    fn personal_tooltips_are_left_out() {
        let mut store = store();
        let mut button = control("Button", "Profile");
        button.help = "me@example.com".into();
        store.save(&app("1"), &[button]).unwrap();
        let help = store
            .db
            .query_row("SELECT help FROM controls", [], |r| r.get::<_, String>(0));
        assert_eq!(help.unwrap(), "");
    }

    #[test]
    fn maps_from_older_rules_are_forgotten_once() {
        let mut old = store();
        old.save(&app("1"), &[control("Button", "Save")]).unwrap();
        old.db.pragma_update(None, "user_version", 0).unwrap();
        let mut new = Store::with(old.db).unwrap();
        assert!(new.apps().unwrap().is_empty());
        new.save(&app("1"), &[control("Button", "Save")]).unwrap();
        assert_eq!(Store::with(new.db).unwrap().apps().unwrap().len(), 1);
    }
}
