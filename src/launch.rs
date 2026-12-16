//! Opens installed apps by the name shown in the Start menu.

use std::process::Command;

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::search;

const LIST_APPS: &str = "[Console]::OutputEncoding = [Text.Encoding]::UTF8; \
                         ConvertTo-Json -Compress @(Get-StartApps)";

#[derive(Deserialize)]
struct StartApp {
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "AppID")]
    id: String,
}

/// Opens the best match and returns its full name. Only apps already in the
/// Start menu can be opened, never an arbitrary path or command.
pub fn open(query: &str) -> Result<String> {
    let (_, app) = installed()?
        .into_iter()
        .map(|app| (search::score(query, &app.name), app))
        .filter(|(score, _)| *score >= search::CONFIDENT)
        .max_by_key(|(score, _)| *score)
        .with_context(|| format!("no installed app matches \"{query}\""))?;
    Command::new("explorer.exe")
        .arg(format!("shell:AppsFolder\\{}", app.id))
        .spawn()
        .context("could not start the app")?;
    Ok(app.name)
}

fn installed() -> Result<Vec<StartApp>> {
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", LIST_APPS])
        .output()
        .context("could not list installed apps")?;
    serde_json::from_slice(&output.stdout).context("could not read the list of installed apps")
}
