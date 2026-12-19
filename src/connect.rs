//! Adds AnyGuide to the settings of other AI apps, so one click lets them use
//! it over MCP.
//!
//! Those files belong to the person. Everything else in them stays, a copy from
//! before AnyGuide was added is kept beside the file, and a file that cannot be
//! read is never replaced.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow, bail};
use serde_json::{Map, Value, json};

use crate::act::Mode;

/// The name AnyGuide has in those files.
const NAME: &str = "anyguide";

/// How an app writes down its MCP servers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Format {
    /// JSON, with the servers under this name.
    Json(&'static str),
    /// TOML, with the servers under `mcp_servers`.
    Toml,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum App {
    Antigravity,
    ClaudeCode,
    ClaudeDesktop,
    Codex,
    Cursor,
    GeminiCli,
    LmStudio,
    VsCode,
    Windsurf,
}

pub const APPS: [App; 9] = [
    App::Antigravity,
    App::ClaudeCode,
    App::ClaudeDesktop,
    App::Codex,
    App::Cursor,
    App::GeminiCli,
    App::LmStudio,
    App::VsCode,
    App::Windsurf,
];

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Status {
    NotInstalled,
    NotConnected,
    Connected(Mode),
    /// Connected to an AnyGuide that is somewhere else, or no longer there.
    Elsewhere,
    /// The file cannot be read, so it is left alone.
    Unreadable,
}

/// Where the person's settings are. Tests use a folder of their own.
pub struct Places {
    home: PathBuf,
    roaming: PathBuf,
    local: PathBuf,
}

impl Places {
    pub fn of_this_person() -> Result<Self> {
        let folder = |name: &str| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .with_context(|| format!("Windows did not say where {name} is"))
        };
        Ok(Self {
            home: folder("USERPROFILE")?,
            roaming: folder("APPDATA")?,
            local: folder("LOCALAPPDATA")?,
        })
    }
}

impl App {
    pub fn name(self) -> &'static str {
        match self {
            Self::Antigravity => "Antigravity",
            Self::ClaudeCode => "Claude Code",
            Self::ClaudeDesktop => "Claude Desktop",
            Self::Codex => "Codex",
            Self::Cursor => "Cursor",
            Self::GeminiCli => "Gemini CLI",
            Self::LmStudio => "LM Studio",
            Self::VsCode => "VS Code",
            Self::Windsurf => "Windsurf",
        }
    }

    /// The settings file, and whether the app seems to be on this PC.
    fn file(self, at: &Places) -> (PathBuf, bool) {
        let beside = |file: PathBuf| {
            let there = file.parent().is_some_and(Path::is_dir);
            (file, there)
        };
        let home = &at.home;
        match self {
            Self::Antigravity => {
                let gemini = home.join(".gemini");
                // Older versions keep it in a folder of their own.
                let (new, old) = (gemini.join("config"), gemini.join("antigravity"));
                let folder = if new.is_dir() || !old.is_dir() {
                    new
                } else {
                    old
                };
                beside(folder.join("mcp_config.json"))
            }
            // Right in the person's folder, so only the file counts.
            Self::ClaudeCode => {
                let file = home.join(".claude.json");
                let there = file.is_file();
                (file, there)
            }
            Self::ClaudeDesktop => {
                let name = "Claude/claude_desktop_config.json";
                let usual = at.roaming.join(name);
                // Windows gives the Microsoft Store version a copy of its own,
                // which hides the usual file as soon as it exists.
                let packages = at.local.join("Packages");
                let store = packages.join("Claude_pzs8sxrjxfjjc/LocalCache/Roaming");
                let store = store.join(name);
                let only_store = !usual.is_file() && store.parent().is_some_and(Path::is_dir);
                beside(if store.is_file() || only_store {
                    store
                } else {
                    usual
                })
            }
            Self::Codex => beside(home.join(".codex/config.toml")),
            Self::Cursor => beside(home.join(".cursor/mcp.json")),
            // Its folder is shared with Antigravity, so only the file counts.
            Self::GeminiCli => {
                let file = home.join(".gemini/settings.json");
                let there = file.is_file();
                (file, there)
            }
            Self::LmStudio => beside(home.join(".lmstudio/mcp.json")),
            Self::VsCode => beside(at.roaming.join("Code/User/mcp.json")),
            Self::Windsurf => beside(home.join(".codeium/windsurf/mcp_config.json")),
        }
    }

    fn format(self) -> Format {
        match self {
            Self::Codex => Format::Toml,
            Self::VsCode => Format::Json("servers"),
            _ => Format::Json("mcpServers"),
        }
    }

    pub fn status(self, at: &Places, exe: &Path) -> Status {
        let (file, there) = self.file(at);
        if !there {
            return Status::NotInstalled;
        }
        let Ok(settings) = read(&file, self.format()) else {
            return Status::Unreadable;
        };
        let Some((command, args)) = settings.entry() else {
            return Status::NotConnected;
        };
        match mode_of(&args) {
            Some(mode) if same_file(&command, exe) => Status::Connected(mode),
            _ => Status::Elsewhere,
        }
    }

    pub fn connect(self, at: &Places, exe: &Path, mode: Mode) -> Result<()> {
        let (file, there) = self.file(at);
        if !there {
            bail!("{} was not found on this PC", self.name());
        }
        add_to(&file, self.format(), exe, mode)
    }

    pub fn disconnect(self, at: &Places) -> Result<()> {
        let (file, _) = self.file(at);
        let mut settings = read(&file, self.format())?;
        if settings.remove() {
            write(&file, &settings.text()?, false)?;
        }
        Ok(())
    }
}

/// Adds AnyGuide to the settings file of an app that is not in the list.
pub fn connect_file(file: &Path, exe: &Path, mode: Mode) -> Result<()> {
    let is_json = file
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("json"));
    if !is_json {
        bail!("choose the app's MCP settings file; its name ends in .json");
    }
    // VS Code and its relatives say "servers", nearly all others "mcpServers".
    let format = match read(file, Format::Json("servers"))? {
        Settings::Json(root, _) if root.get("servers").is_some_and(Value::is_object) => {
            Format::Json("servers")
        }
        _ => Format::Json("mcpServers"),
    };
    add_to(file, format, exe, mode)
}

/// The same settings as text, to add by hand. Without an app, in the form that
/// most apps use.
pub fn as_text(app: Option<App>, exe: &Path, mode: Mode) -> Result<String> {
    let mut settings = match app.map_or(Format::Json("mcpServers"), App::format) {
        Format::Json(key) => Settings::Json(Map::new(), key),
        Format::Toml => Settings::Toml(Box::default()),
    };
    settings.add(&exe.to_string_lossy(), &arguments(mode, false))?;
    settings.text()
}

fn arguments(mode: Mode, ask: bool) -> Vec<String> {
    let mode = match mode {
        Mode::Teach => "teach",
        Mode::Help => "help",
        Mode::Do => "do",
    };
    let mut args = vec!["mcp".to_string(), "--mode".into(), mode.into()];
    if ask {
        args.push("--ask".into());
    }
    args
}

/// Nothing if these arguments do not start the MCP server.
fn mode_of(args: &[String]) -> Option<Mode> {
    if args.first().is_none_or(|a| a != "mcp") {
        return None;
    }
    let mut mode = Some("teach");
    for (i, arg) in args.iter().enumerate() {
        if arg == "--mode" {
            mode = args.get(i + 1).map(String::as_str);
        } else if let Some(value) = arg.strip_prefix("--mode=") {
            mode = Some(value);
        }
    }
    match mode? {
        "teach" => Some(Mode::Teach),
        "help" => Some(Mode::Help),
        "do" => Some(Mode::Do),
        _ => None,
    }
}

fn same_file(command: &str, exe: &Path) -> bool {
    let plain = |path: &str| path.trim().replace('/', "\\").to_lowercase();
    plain(command) == plain(&exe.to_string_lossy())
}

enum Settings {
    Json(Map<String, Value>, &'static str),
    Toml(Box<toml_edit::DocumentMut>),
}

impl Settings {
    /// AnyGuide's command and its arguments.
    fn entry(&self) -> Option<(String, Vec<String>)> {
        let (command, args): (_, Vec<String>) = match self {
            Self::Json(root, key) => {
                let entry = root.get(*key)?.get(NAME)?;
                let args = entry.get("args").and_then(Value::as_array);
                let args = args.into_iter().flatten().filter_map(Value::as_str);
                (
                    entry.get("command").and_then(Value::as_str),
                    args.map(Into::into).collect(),
                )
            }
            Self::Toml(root) => {
                let entry = root.get("mcp_servers")?.get(NAME)?;
                let args = entry.get("args").and_then(|a| a.as_array());
                let args = args.into_iter().flatten().filter_map(|a| a.as_str());
                (
                    entry.get("command").and_then(|c| c.as_str()),
                    args.map(Into::into).collect(),
                )
            }
        };
        Some((command.unwrap_or_default().into(), args))
    }

    fn add(&mut self, exe: &str, args: &[String]) -> Result<()> {
        match self {
            Self::Json(root, key) => {
                let mut entry = json!({ "command": exe, "args": args });
                if *key == "servers" {
                    entry["type"] = "stdio".into();
                }
                root.entry(*key)
                    .or_insert_with(|| json!({}))
                    .as_object_mut()
                    .with_context(|| format!("\"{key}\" in this file is not a list of servers"))?
                    .insert(NAME.into(), entry);
            }
            Self::Toml(root) => {
                let servers = root.entry("mcp_servers").or_insert_with(|| {
                    let mut table = toml_edit::Table::new();
                    // Only the servers get a heading, not the list.
                    table.set_implicit(true);
                    toml_edit::Item::Table(table)
                });
                let servers = servers
                    .as_table_like_mut()
                    .context("\"mcp_servers\" in this file is not a list of servers")?;
                let mut entry = toml_edit::Table::new();
                entry.insert("command", toml_edit::value(exe));
                let args: toml_edit::Array = args.iter().map(String::as_str).collect();
                entry.insert("args", toml_edit::value(args));
                servers.insert(NAME, toml_edit::Item::Table(entry));
            }
        }
        Ok(())
    }

    /// Whether there was something to remove.
    fn remove(&mut self) -> bool {
        match self {
            Self::Json(root, key) => root
                .get_mut(*key)
                .and_then(Value::as_object_mut)
                .is_some_and(|servers| servers.shift_remove(NAME).is_some()),
            Self::Toml(root) => root
                .get_mut("mcp_servers")
                .and_then(|s| s.as_table_like_mut())
                .is_some_and(|servers| servers.remove(NAME).is_some()),
        }
    }

    fn text(&self) -> Result<String> {
        Ok(match self {
            Self::Json(root, _) => serde_json::to_string_pretty(root)? + "\n",
            Self::Toml(root) => root.to_string(),
        })
    }
}

/// A file that is missing or empty has no settings yet. Anything else that
/// cannot be read is an error, because writing it again would lose it.
fn read(file: &Path, format: Format) -> Result<Settings> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| format!("{} cannot be read", file.display())),
    };
    let text = text.trim_start_matches('\u{feff}');
    let unclear = || {
        anyhow!(
            "{} has comments or a mistake in it, so AnyGuide left it alone. Use \"Copy setup\" \
             and add it there yourself",
            file.display()
        )
    };
    Ok(match format {
        Format::Json(key) if text.trim().is_empty() => Settings::Json(Map::new(), key),
        Format::Json(key) => {
            Settings::Json(serde_json::from_str(text).map_err(|_| unclear())?, key)
        }
        Format::Toml => Settings::Toml(Box::new(text.parse().map_err(|_| unclear())?)),
    })
}

fn add_to(file: &Path, format: Format, exe: &Path, mode: Mode) -> Result<()> {
    let mut settings = read(file, format)?;
    // Someone who asked for AnyGuide's own questions keeps them.
    let before = settings.entry();
    let ask = before
        .as_ref()
        .is_some_and(|(_, args)| args.iter().any(|a| a == "--ask"));
    let exe = exe
        .to_str()
        .context("AnyGuide is in a folder whose name cannot be written down")?;
    settings.add(exe, &arguments(mode, ask))?;
    write(file, &settings.text()?, before.is_none())
}

/// Swaps in the new file whole, so a crash cannot leave half of one behind.
fn write(file: &Path, text: &str, keep_copy: bool) -> Result<()> {
    // Follows a link, so the link itself is not replaced.
    let file = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    let beside = |ending: &str| {
        let mut name = OsString::from(file.as_os_str());
        name.push(ending);
        PathBuf::from(name)
    };
    let failed = || format!("{} could not be changed", file.display());
    if keep_copy && file.exists() {
        fs::copy(&file, beside(".before-anyguide")).with_context(failed)?;
    }
    let new = beside(".anyguide-new");
    let swapped = fs::write(&new, text).and_then(|()| fs::rename(&new, &file));
    if swapped.is_err() {
        let _ = fs::remove_file(&new);
    }
    swapped.with_context(failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("anyguide-connect-{}-{n}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn places(&self) -> Places {
            Places {
                home: self.0.join("home"),
                roaming: self.0.join("roaming"),
                local: self.0.join("local"),
            }
        }

        /// Puts the app on this pretend PC, with these settings.
        fn install(&self, app: App, text: &str) -> PathBuf {
            let (file, _) = app.file(&self.places());
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, text).unwrap();
            file
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn exe() -> &'static Path {
        Path::new(r"C:\My Tools\নাম\anyguide.exe")
    }

    #[test]
    fn every_app_can_be_connected_changed_and_disconnected() {
        for app in APPS {
            let pc = Folder::new();
            let at = pc.places();
            assert_eq!(app.status(&at, exe()), Status::NotInstalled, "{app:?}");
            assert!(app.connect(&at, exe(), Mode::Teach).is_err());

            pc.install(app, "");
            assert_eq!(app.status(&at, exe()), Status::NotConnected, "{app:?}");
            for mode in [Mode::Teach, Mode::Do] {
                app.connect(&at, exe(), mode).unwrap();
                assert_eq!(app.status(&at, exe()), Status::Connected(mode), "{app:?}");
            }
            let moved = Path::new(r"D:\anyguide.exe");
            assert_eq!(app.status(&at, moved), Status::Elsewhere);

            app.disconnect(&at).unwrap();
            assert_eq!(app.status(&at, exe()), Status::NotConnected, "{app:?}");
        }
    }

    #[test]
    fn everything_else_in_the_file_stays() {
        let pc = Folder::new();
        let old = r#"{"z":1,"mcpServers":{"other":{"command":"foo","env":{"KEY":"x"}}},"a":[2]}"#;
        let file = pc.install(App::Cursor, old);
        let at = pc.places();
        App::Cursor.connect(&at, exe(), Mode::Teach).unwrap();
        App::Cursor.connect(&at, exe(), Mode::Do).unwrap();
        let backup = file.with_file_name("mcp.json.before-anyguide");
        assert_eq!(fs::read_to_string(backup).unwrap(), old);
        App::Cursor.disconnect(&at).unwrap();
        let now: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        // The order too.
        assert_eq!(now.to_string(), old);
    }

    #[test]
    fn the_store_version_gets_the_file_that_it_reads() {
        let pc = Folder::new();
        let at = pc.places();
        let file = || App::ClaudeDesktop.file(&at).0;
        let usual = pc.install(App::ClaudeDesktop, "{}");
        let store = at
            .local
            .join("Packages/Claude_pzs8sxrjxfjjc/LocalCache/Roaming/Claude");
        fs::create_dir_all(&store).unwrap();
        // A new file there would hide the settings in the usual one.
        assert_eq!(file(), usual);
        let store = store.join("claude_desktop_config.json");
        fs::write(&store, "{}").unwrap();
        assert_eq!(file(), store);
        fs::remove_file(&store).unwrap();
        fs::remove_file(&usual).unwrap();
        assert_eq!(file(), store);
    }

    #[test]
    fn numbers_stay_exactly_the_same() {
        let pc = Folder::new();
        let old = r#"{"cost":0.30000000000000004,"tiny":5e-324,"id":18446744073709551615}"#;
        let file = pc.install(App::ClaudeCode, old);
        App::ClaudeCode
            .connect(&pc.places(), exe(), Mode::Teach)
            .unwrap();
        let now: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        assert!(
            now.to_string().starts_with(old.trim_end_matches('}')),
            "{now}"
        );
    }

    #[test]
    fn toml_keeps_its_comments() {
        let pc = Folder::new();
        let old = "# mine\nmodel = \"x\"\n\n[mcp_servers.other]\ncommand = \"foo\" # why\n";
        let file = pc.install(App::Codex, old);
        App::Codex.connect(&pc.places(), exe(), Mode::Do).unwrap();
        let now = fs::read_to_string(&file).unwrap();
        assert!(now.starts_with(old), "{now}");
        assert!(now.contains("[mcp_servers.anyguide]"), "{now}");
        App::Codex.disconnect(&pc.places()).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), old);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_never_replaced() {
        for (app, text) in [
            (App::VsCode, "{ // a comment\n \"servers\": {} }"),
            (App::Cursor, "{\"mcpServers\": {"),
            (App::Cursor, "[1, 2]"),
            (App::Cursor, "{\"mcpServers\": 5}"),
            (App::Codex, "model = "),
        ] {
            let pc = Folder::new();
            let file = pc.install(app, text);
            assert!(app.connect(&pc.places(), exe(), Mode::Teach).is_err());
            assert_eq!(fs::read_to_string(&file).unwrap(), text);
        }
    }

    #[test]
    fn the_wish_to_be_asked_is_kept() {
        let pc = Folder::new();
        let old = r#"{"mcpServers":{"anyguide":{"command":"x","args":["mcp","--ask"]}}}"#;
        let file = pc.install(App::Cursor, old);
        App::Cursor.connect(&pc.places(), exe(), Mode::Do).unwrap();
        assert!(fs::read_to_string(&file).unwrap().contains("--ask"));
    }

    #[test]
    fn another_app_is_connected_the_way_its_file_is_written() {
        let pc = Folder::new();
        for (text, key) in [
            ("{\"servers\":{}}", "servers"),
            ("{}", "mcpServers"),
            ("\u{feff}{\"mcpServers\":{}}", "mcpServers"),
        ] {
            let file = pc.0.join("other.json");
            fs::write(&file, text).unwrap();
            connect_file(&file, exe(), Mode::Teach).unwrap();
            let now: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
            let command = now[key][NAME]["command"].as_str();
            assert_eq!(command, exe().to_str(), "{text}");
        }
        assert!(connect_file(&pc.0.join("notes.txt"), exe(), Mode::Teach).is_err());
    }

    #[test]
    fn the_copied_setup_is_what_the_program_accepts() {
        let text = as_text(None, exe(), Mode::Do).unwrap();
        let text: Value = serde_json::from_str(&text).unwrap();
        let args = &text["mcpServers"][NAME]["args"];
        assert_eq!(args, &json!(["mcp", "--mode", "do"]));
        // Pasted into an app's empty file, it counts as connected.
        for app in APPS {
            let pc = Folder::new();
            pc.install(app, &as_text(Some(app), exe(), Mode::Do).unwrap());
            let status = app.status(&pc.places(), exe());
            assert_eq!(status, Status::Connected(Mode::Do), "{app:?}");
        }
    }
}
