//! Which AI model to use. Settings are a small file; API keys are kept only in
//! Windows Credential Manager.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use ureq::http::Uri;
use windows::Win32::Foundation::ERROR_NOT_FOUND;
use windows::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
    CredWriteW,
};
use windows::core::{HSTRING, PWSTR};

/// Where Ollama listens. The number avoids a slow IPv6 attempt for "localhost".
const OLLAMA: &str = "http://127.0.0.1:11434/v1";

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
}

impl Default for Config {
    fn default() -> Self {
        Self {
            provider: Provider::OpenAiCompatible,
            model: String::new(),
            base_url: OLLAMA.into(),
        }
    }
}

impl Config {
    pub fn load() -> Result<Self> {
        Self::load_from(&file()?)
    }

    #[allow(dead_code)] // Used by the app window.
    pub fn save(&self) -> Result<()> {
        self.save_to(&file()?)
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
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        // Replacing a finished file never leaves a half-written one behind.
        let new = path.with_extension("json.new");
        std::fs::write(&new, serde_json::to_vec_pretty(self)?)
            .and_then(|()| std::fs::rename(&new, path))
            .context("AnyGuide's settings could not be saved")
    }
}

fn file() -> Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA is not set")?;
    Ok(PathBuf::from(base).join("AnyGuide").join("config.json"))
}

/// An older entry that did not say which server the key was for. Never read,
/// because there is no telling where that key may be sent.
const KEY_WITHOUT_SERVER: &str = "AnyGuide/OpenAI-compatible";

/// Saves the key for this config's server only. An empty key removes it.
pub fn set_api_key(config: &Config, key: &str) -> Result<()> {
    write_secret(&target(config)?, key)?;
    if config.provider == Provider::OpenAiCompatible {
        write_secret(KEY_WITHOUT_SERVER, "")?;
    }
    Ok(())
}

/// Whether a key is saved for exactly this config's server.
pub fn has_api_key(config: &Config) -> bool {
    matches!(api_key(config), Ok(Some(_)))
}

pub fn api_key(config: &Config) -> Result<Option<String>> {
    read_secret(&target(config)?)
}

/// The name a key is saved under. It contains the server, so a key can only
/// ever be found again for the server it was saved for.
fn target(config: &Config) -> Result<String> {
    Ok(match config.provider {
        Provider::Anthropic => "AnyGuide/Anthropic".into(),
        Provider::OpenAiCompatible => format!("AnyGuide/{}", origin(&config.base_url)?),
    })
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

/// Saves a key for a test server, and removes it when dropped.
#[cfg(test)]
pub struct TestKey(String);

#[cfg(test)]
impl TestKey {
    pub fn save(config: &Config, key: &str) -> Self {
        let target = target(config).unwrap();
        assert!(target.contains("127.0.0.1"), "only for test servers");
        write_secret(&target, key).unwrap();
        Self(target)
    }
}

#[cfg(test)]
impl Drop for TestKey {
    fn drop(&mut self) {
        let _ = write_secret(&self.0, "");
    }
}

fn write_secret(target: &str, secret: &str) -> Result<()> {
    let secret = secret.trim();
    let target = HSTRING::from(target);
    if secret.is_empty() {
        return match unsafe { CredDeleteW(&target, CRED_TYPE_GENERIC, None) } {
            Err(e) if e.code() != ERROR_NOT_FOUND.to_hresult() => {
                Err(e).context("the API key could not be removed")
            }
            _ => Ok(()),
        };
    }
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

fn read_secret(target: &str) -> Result<Option<String>> {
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

    #[test]
    fn starts_with_a_free_local_model() {
        let config = Config::load_from(&temp("missing")).unwrap();
        assert_eq!(config.provider, Provider::OpenAiCompatible);
        assert_eq!(config.base_url, OLLAMA);
    }

    #[test]
    fn settings_survive_saving() {
        let path = temp("saved");
        let config = Config {
            provider: Provider::Anthropic,
            model: "demo-model".into(),
            base_url: String::new(),
        };
        config.save_to(&path).unwrap();
        config.save_to(&path).unwrap();
        assert_eq!(Config::load_from(&path).unwrap(), config);

        std::fs::write(&path, "{ broken").unwrap();
        assert!(Config::load_from(&path).is_err());
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn each_server_has_its_own_key() {
        let name = |address: &str| {
            let config = Config {
                base_url: address.into(),
                ..Config::default()
            };
            target(&config).ok()
        };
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
        let target = format!("AnyGuide/test-{}", std::process::id());
        assert_eq!(read_secret(&target).unwrap(), None);
        write_secret(&target, " first \n").unwrap();
        write_secret(&target, "second").unwrap();
        let saved = read_secret(&target);
        write_secret(&target, "").unwrap();
        assert_eq!(saved.unwrap().as_deref(), Some("second"));
        assert_eq!(read_secret(&target).unwrap(), None);
        write_secret(&target, "").unwrap();
    }

    #[test]
    fn a_rejected_key_is_not_repeated_in_the_error() {
        let error = write_secret("AnyGuide/test-bad", "se cret").unwrap_err();
        assert!(!format!("{error:#}").contains("cret"));
    }
}
