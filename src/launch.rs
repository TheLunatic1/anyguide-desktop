//! Opens installed apps by the name shown in the Start menu.

use std::os::windows::process::CommandExt;
use std::process::Command;

use anyhow::{Context, Result};
use serde::Deserialize;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

use crate::search;

const LIST_APPS: &str = "[Console]::OutputEncoding = [Text.Encoding]::UTF8; \
                         ConvertTo-Json -Compress @(Get-StartApps)";

#[derive(Deserialize)]
pub struct StartApp {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "AppID")]
    id: String,
}

/// Finds the best match. Only apps already in the Start menu can be opened,
/// never an arbitrary path or command.
pub fn find(query: &str) -> Result<StartApp> {
    let (_, app) = installed()?
        .into_iter()
        .map(|app| (search::score(query, &app.name), app))
        .filter(|(score, _)| *score >= search::CONFIDENT)
        .max_by_key(|(score, _)| *score)
        .with_context(|| format!("no installed app matches \"{query}\""))?;
    Ok(app)
}

/// Opens the best match and returns its full name.
pub fn open(query: &str) -> Result<String> {
    let app = find(query)?;
    start(&app)?;
    Ok(app.name)
}

pub fn start(app: &StartApp) -> Result<()> {
    Command::new("explorer.exe")
        .arg(format!("shell:AppsFolder\\{}", app.id))
        .spawn()
        .context("could not start the app")?;
    Ok(())
}

fn installed() -> Result<Vec<StartApp>> {
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", LIST_APPS])
        .creation_flags(CREATE_NO_WINDOW.0)
        .output()
        .context("could not list installed apps")?;
    serde_json::from_slice(&output.stdout).context("could not read the list of installed apps")
}
