//! Which AI to use, and which ones may take over. Settings are a small file;
//! API keys are kept only in Windows Credential Manager.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use ureq::http::Uri;
use windows::Win32::Foundation::ERROR_NOT_FOUND;
use windows::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredEnumerateW,
    CredFree, CredReadW, CredWriteW,
};
use windows::core::{HSTRING, PWSTR};

use crate::services::{SERVICES, Service};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    Anthropic,
    /// Ollama, LM Studio, or any other server that speaks the same format.
    OpenAiCompatible,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub provider: Provider,
    /// Empty means: choose one from what the provider offers.
    pub model: String,
    /// Used only by OpenAI-compatible servers.
    pub base_url: String,
    /// Which service the person picked. Only a hint, because the address
    /// decides; files from before there was a list of services have none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub service: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            provider: Provider::OpenAiCompatible,
            model: String::new(),
            base_url: SERVICES[0].base.into(),
            service: String::new(),
        }
    }
}

impl Config {
    /// What a service needs, with no model chosen.
    pub fn at(service: &Service) -> Self {
        let provider = match service.id {
            "anthropic" => Provider::Anthropic,
            _ => Provider::OpenAiCompatible,
        };
        Self {
            provider,
            model: String::new(),
            base_url: service.base.into(),
            service: service.id.into(),
        }
    }

    /// Names the one server these settings talk to. Keys, backups and what is
    /// known about keys are all filed under it.
    pub fn place(&self) -> Result<String> {
        match self.provider {
            Provider::Anthropic => Ok("Anthropic".into()),
            Provider::OpenAiCompatible => origin(&self.base_url),
        }
    }
}

/// Everything in the settings file. The AI in use comes first, at the top
/// level, as in the files of older versions.
#[derive(Clone, Default, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    #[serde(flatten)]
    pub ai: Config,
    /// Each service the person has set up, with the model chosen there.
    pub known: Vec<Config>,
    /// The places that may take over, in this order. Empty until the person
    /// adds one.
    pub backups: Vec<String>,
    /// The person allowed an online AI to take over from one on this PC.
    pub leave_pc: bool,
}

impl Settings {
    pub fn load() -> Result<Self> {
        Self::load_from(&file()?)
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&file()?)
    }

    /// Uses this AI from now on, and remembers it.
    pub fn choose(&mut self, ai: Config) {
        if !self.is_known(&self.ai) {
            self.remember(self.ai.clone());
        }
        self.remember(ai.clone());
        self.ai = ai;
    }

    pub fn is_known(&self, config: &Config) -> bool {
        self.find(config.place().ok().as_deref()).is_some()
    }

    pub fn find(&self, place: Option<&str>) -> Option<&Config> {
        let same = |c: &&Config| place.is_some() && c.place().ok().as_deref() == place;
        self.known.iter().find(same)
    }

    pub fn remember(&mut self, config: Config) {
        let Ok(place) = config.place() else { return };
        let same = |c: &Config| c.place().is_ok_and(|p| p == place);
        match self.known.iter_mut().find(|c| same(c)) {
            Some(known) => *known = config,
            None => self.known.push(config),
        }
    }

    /// The services that may take over, without the one in use.
    pub fn backups(&self) -> impl Iterator<Item = &Config> {
        let now = self.ai.place().ok();
        let others = self.backups.iter().filter(move |p| now.as_ref() != Some(p));
        others.filter_map(|place| self.find(Some(place)))
    }

    fn load_from(path: &Path) -> Result<Self> {
        match std::fs::read(path) {
            Ok(text) => serde_json::from_slice(&text)
                .context("AnyGuide's settings file is damaged; save the settings again"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).context("AnyGuide's settings could not be read"),
        }
    }

    fn save_to(&self, path: &Path) -> Result<()> {
        write_json(path, self).context("AnyGuide's settings could not be saved")
    }
}

pub fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    // Replacing a finished file never leaves a half-written one behind. The
    // window and the command line may both be writing.
    let new = path.with_extension(format!("{}.new", std::process::id()));
    std::fs::write(&new, serde_json::to_vec_pretty(value)?)?;
    Ok(std::fs::rename(&new, path)?)
}

fn file() -> Result<PathBuf> {
    Ok(folder()?.join("config.json"))
}

#[cfg(not(test))]
pub fn folder() -> Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA is not set")?;
    Ok(PathBuf::from(base).join("AnyGuide"))
}

/// Tests never touch the person's own files.
#[cfg(test)]
pub fn folder() -> Result<PathBuf> {
    Ok(std::env::temp_dir().join(format!("anyguide-data-{}", std::process::id())))
}

/// Set only to try the window next to a copy that the person is using: it then
/// leaves their keys, shortcut and tray icon alone. Not in released builds.
pub fn is_preview() -> bool {
    cfg!(debug_assertions) && std::env::var_os("ANYGUIDE_PREVIEW_ALONE").is_some()
}

/// An older entry that did not say which server the key was for. Never read,
/// because there is no telling where that key may be sent.
const KEY_WITHOUT_SERVER: &str = "AnyGuide/OpenAI-compatible";

/// The entry for one key. It contains the server, so a key can only ever be
/// found again for the server it was saved for. Number 0 is the key that older
/// versions saved, when there could be only one.
fn entry(place: &str, id: u32) -> String {
    entry_in(vault(), place, id)
}

fn entry_in(vault: &str, place: &str, id: u32) -> String {
    match id {
        0 => format!("{vault}/{place}"),
        id => format!("{vault}/{place}#{id}"),
    }
}

/// Tests and previews never see the person's own keys.
fn vault() -> &'static str {
    match is_preview() {
        _ if cfg!(test) => "AnyGuide-test",
        true => "AnyGuide-preview",
        false => "AnyGuide",
    }
}

/// Every place that has a key.
pub fn key_places() -> Result<Vec<String>> {
    let start = format!("{}/", vault());
    let names = secret_names(&start)?;
    let places = names.iter().filter(|name| *name != KEY_WITHOUT_SERVER);
    let places = places.filter_map(|name| name.strip_prefix(&start));
    let places = places.map(|name| name.split('#').next().unwrap_or(name));
    let mut places: Vec<String> = places.map(str::to_owned).collect();
    places.sort_unstable();
    places.dedup();
    Ok(places)
}

/// Saves one key for one place. An empty key removes it.
pub fn write_key(place: &str, id: u32, key: &str) -> Result<()> {
    write_secret(&entry(place, id), key)?;
    if !is_preview() && !cfg!(test) {
        write_secret(KEY_WITHOUT_SERVER, "")?;
    }
    Ok(())
}

pub fn read_key(place: &str, id: u32) -> Result<Option<String>> {
    read_secret(&entry(place, id))
}

/// The numbers of all keys saved for a place, whatever else is known of them.
pub fn key_ids(place: &str) -> Result<Vec<u32>> {
    let first = entry(place, 0);
    let names = secret_names(&first)?;
    let id = |name: &String| match name.strip_prefix(&first)? {
        "" => Some(0),
        rest => rest.strip_prefix('#')?.parse().ok(),
    };
    let mut ids: Vec<u32> = names.iter().filter_map(id).collect();
    ids.sort_unstable();
    Ok(ids)
}

/// Scheme, host and port, such as "https://example.com:443".
fn origin(address: &str) -> Result<String> {
    let uri = address.trim().parse::<Uri>().ok();
    let parts = uri.as_ref().and_then(|uri| {
        let scheme = uri.scheme_str()?;
        let usual = match scheme {
            "https" => 443,
            "http" => 80,
            _ => return None,
        };
        Some((scheme, uri.host()?, uri.port_u16().unwrap_or(usual)))
    });
    let (scheme, host, port) =
        parts.context("the AI server address must look like https://example.com/v1")?;
    Ok(format!("{scheme}://{}:{port}", host.to_lowercase()))
}

/// Removes the keys of a test server when dropped.
#[cfg(test)]
pub struct TestPlace(pub String);

#[cfg(test)]
impl TestPlace {
    pub fn new(config: &Config) -> Self {
        let place = config.place().unwrap();
        assert!(place.contains("127.0.0.1"), "only for test servers");
        Self(place)
    }
}

#[cfg(test)]
impl Drop for TestPlace {
    fn drop(&mut self) {
        for id in key_ids(&self.0).unwrap_or_default() {
            let _ = write_secret(&entry(&self.0, id), "");
        }
    }
}

/// Entries whose name starts like this. The secrets are not looked at.
fn secret_names(start: &str) -> Result<Vec<String>> {
    let _held = VAULT.lock().unwrap_or_else(PoisonError::into_inner);
    let (mut count, mut found) = (0, std::ptr::null_mut());
    let filter = HSTRING::from(format!("{start}*"));
    match unsafe { CredEnumerateW(&filter, None, &mut count, &mut found) } {
        Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => return Ok(Vec::new()),
        result => result.context("Windows could not list the saved API keys")?,
    }
    unsafe {
        let entries = std::slice::from_raw_parts(found, count as usize);
        let names = entries.iter().filter(|e| (***e).Type == CRED_TYPE_GENERIC);
        let names = names.filter_map(|e| (**e).TargetName.to_string().ok());
        let names = names.collect();
        CredFree(found.cast());
        Ok(names)
    }
}

/// Held during every request to Windows Credential Manager. When it gets
/// several at once, even only to read, a key that was just saved can be lost
/// and one that was just removed can come back.
static VAULT: Mutex<()> = Mutex::new(());

fn write_secret(target: &str, secret: &str) -> Result<()> {
    let _held = VAULT.lock().unwrap_or_else(PoisonError::into_inner);
    let secret = secret.trim();
    if secret.is_empty() {
        return remove_secret(target);
    }
    let target = HSTRING::from(target);
    // Keys travel in an HTTP header, so anything else is a copying mistake.
    if !secret.bytes().all(|b| b.is_ascii_graphic()) {
        bail!("that does not look like an API key; copy it again");
    }
    let user = HSTRING::from("AnyGuide");
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(target.as_ptr().cast_mut()),
        UserName: PWSTR(user.as_ptr().cast_mut()),
        CredentialBlobSize: secret.len() as u32,
        CredentialBlob: secret.as_ptr().cast_mut(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    unsafe { CredWriteW(&credential, 0) }.context("Windows could not save the API key")
}

/// Another program may be saving something at the same moment, so this looks
/// again before it says that the key is gone.
fn remove_secret(target: &str) -> Result<()> {
    let name = HSTRING::from(target);
    for _ in 0..5 {
        match unsafe { CredDeleteW(&name, CRED_TYPE_GENERIC, None) } {
            Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => return Ok(()),
            result => result.context("the API key could not be removed")?,
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    bail!("Windows keeps bringing this API key back; try to remove it again")
}

fn read_secret(target: &str) -> Result<Option<String>> {
    let _held = VAULT.lock().unwrap_or_else(PoisonError::into_inner);
    let mut found: *mut CREDENTIALW = std::ptr::null_mut();
    let target = HSTRING::from(target);
    match unsafe { CredReadW(&target, CRED_TYPE_GENERIC, None, &mut found) } {
        Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => return Ok(None),
        result => result.context("Windows could not read the API key")?,
    }
    let secret = unsafe {
        let (data, size) = ((*found).CredentialBlob, (*found).CredentialBlobSize);
        let bytes = match size {
            0 => Vec::new(),
            _ => std::slice::from_raw_parts(data, size as usize).to_vec(),
        };
        CredFree(found.cast());
        bytes
    };
    let secret = String::from_utf8(secret)
        .ok()
        .context("the saved API key is damaged; enter it again")?;
    Ok(Some(secret).filter(|s| !s.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("anyguide-{name}-{}", std::process::id()));
        folder.join("config.json")
    }

    fn at(address: &str) -> Config {
        Config {
            base_url: address.into(),
            ..Config::default()
        }
    }

    #[test]
    fn starts_with_a_free_local_model() {
        let settings = Settings::load_from(&temp("missing")).unwrap();
        assert_eq!(settings.ai.provider, Provider::OpenAiCompatible);
        assert_eq!(settings.ai.base_url, "http://127.0.0.1:11434/v1");
        assert!(settings.backups.is_empty() && !settings.leave_pc);
    }

    #[test]
    fn settings_survive_saving() {
        let path = temp("saved");
        let mut settings = Settings::default();
        settings.choose(Config {
            model: "demo-model".into(),
            ..at("https://example.com/v1")
        });
        settings.choose(Config {
            provider: Provider::Anthropic,
            ..Config::default()
        });
        settings.backups = vec!["https://example.com:443".into()];
        settings.save_to(&path).unwrap();
        settings.save_to(&path).unwrap();
        assert_eq!(Settings::load_from(&path).unwrap(), settings);
        assert_eq!(settings.known.len(), 3);
        let backups: Vec<_> = settings.backups().collect();
        assert_eq!(backups[0].model, "demo-model");

        std::fs::write(&path, "{ broken").unwrap();
        assert!(Settings::load_from(&path).is_err());
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn files_from_older_versions_still_work() {
        let path = temp("old");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let old = r#"{ "provider": "open_ai_compatible", "model": "demo",
                       "base_url": "https://api.groq.com/openai/v1" }"#;
        std::fs::write(&path, old).unwrap();
        let settings = Settings::load_from(&path).unwrap();
        assert_eq!(settings.ai.model, "demo");
        assert_eq!(crate::services::of(&settings.ai).id, "groq");
        // The key is looked for where the older version put it.
        let place = settings.ai.place().unwrap();
        assert_eq!(
            entry_in("AnyGuide", &place, 0),
            "AnyGuide/https://api.groq.com:443"
        );

        std::fs::write(&path, r#"{ "provider": "anthropic", "model": "" }"#).unwrap();
        let settings = Settings::load_from(&path).unwrap();
        assert_eq!(settings.ai.provider, Provider::Anthropic);
        let place = settings.ai.place().unwrap();
        assert_eq!(entry_in("AnyGuide", &place, 0), "AnyGuide/Anthropic");
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn only_services_that_were_added_may_take_over() {
        let mut settings = Settings::default();
        settings.choose(at("https://one.example.com"));
        settings.choose(at("https://two.example.com"));
        assert_eq!(settings.backups().count(), 0);
        settings.backups = vec![
            "https://two.example.com:443".into(),
            "https://one.example.com:443".into(),
            "https://never-set-up.example.com:443".into(),
        ];
        // Not the one in use, and not one that nothing is known about.
        let backups: Vec<_> = settings.backups().map(|c| c.place().unwrap()).collect();
        assert_eq!(backups, ["https://one.example.com:443"]);
    }

    #[test]
    fn each_server_has_its_own_key() {
        let name = |address: &str| at(address).place().ok().map(|p| entry(&p, 0));
        let saved = name("https://example.com/v1").unwrap();
        for same in [
            " https://example.com ",
            "https://EXAMPLE.com:443/other",
            "https://someone@example.com/v1",
        ] {
            assert_eq!(name(same).as_ref(), Some(&saved), "{same}");
        }
        for other in [
            "http://example.com/v1",
            "https://example.com:8443/v1",
            "https://api.example.com/v1",
            "https://example.com.evil.test/v1",
            "https://example.com@evil.test/v1",
        ] {
            assert_ne!(name(other).unwrap(), saved, "{other}");
            assert_ne!(name(other).unwrap(), KEY_WITHOUT_SERVER);
        }
        for invalid in ["", "example.com", "ftp://example.com", "https://"] {
            assert_eq!(name(invalid), None, "{invalid}");
        }
    }

    #[test]
    fn keys_are_stored_replaced_and_removed() {
        // Its own entry, so the person's real keys are never touched.
        let place = format!("test-{}", std::process::id());
        let target = entry(&place, 0);
        assert_eq!(read_secret(&target).unwrap(), None);
        write_secret(&target, " first \n").unwrap();
        write_secret(&target, "second").unwrap();
        write_secret(&entry(&place, 12), "third").unwrap();
        // Another server whose name only starts the same.
        let other = entry(&format!("{place}0"), 0);
        write_secret(&other, "fourth").unwrap();
        let (saved, ids) = (read_secret(&target), key_ids(&place));
        for target in [&target, &entry(&place, 12), &other] {
            write_secret(target, "").unwrap();
        }
        assert_eq!(saved.unwrap().as_deref(), Some("second"));
        assert_eq!(ids.unwrap(), [0, 12]);
        assert_eq!(read_secret(&target).unwrap(), None);
        assert!(key_ids(&place).unwrap().is_empty());
        write_secret(&target, "").unwrap();
    }

    #[test]
    fn a_rejected_key_is_not_repeated_in_the_error() {
        let error = write_secret("AnyGuide/test-bad", "se cret").unwrap_err();
        assert!(!format!("{error:#}").contains("cret"));
    }

    /// Fails now and then if Windows gets several requests at once.
    #[test]
    fn keys_are_neither_lost_nor_brought_back_while_others_change() {
        let name = |n: u32| format!("AnyGuide-test/busy-{n}");
        std::thread::scope(|scope| {
            for n in 0..6 {
                scope.spawn(move || {
                    for _ in 0..15 + n * 2 {
                        write_secret(&name(n), "demo").unwrap();
                        let saved = read_secret(&name(n)).unwrap();
                        assert_eq!(saved.as_deref(), Some("demo"));
                        write_secret(&name(n), "").unwrap();
                    }
                });
            }
        });
        assert_eq!(secret_names("AnyGuide-test/busy-").unwrap(), [""; 0]);
    }
}
