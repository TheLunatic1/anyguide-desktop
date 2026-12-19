//! The window's link to the settings, the keys and the AI services.

use std::fmt;

use crate::brain::{self, Destination};
use crate::config::{self, Config, Settings};
use crate::keys::{self, Saved, Verdict};
use crate::services::{self, Group, Service};

/// The name of a model. Empty lets AnyGuide choose one.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Model(pub String);

impl fmt::Display for Model {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self.0.as_str() {
            "" => "Choose for me",
            name => name,
        })
    }
}

/// A service with a model, as it is filled in on the settings screen.
#[derive(Clone)]
pub struct Choice {
    pub service: &'static Service,
    pub model: Model,
    /// Only used if the service `has_address`.
    pub address: String,
}

impl Choice {
    pub fn new(config: &Config) -> Self {
        Self {
            service: services::of(config),
            model: Model(config.model.clone()),
            address: config.base_url.clone(),
        }
    }

    /// Whether the server is on this PC. The model may still run elsewhere.
    pub fn stays_here(&self) -> bool {
        let address = self.address.trim().to_lowercase();
        let rest = address
            .split_once("://")
            .map_or(address.as_str(), |(_, rest)| rest);
        let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
        // "localhost@example.com" goes to example.com.
        let host = host.rsplit('@').next().unwrap_or_default();
        if host.starts_with("[::1]") {
            return true;
        }
        let name = host.split(':').next().unwrap_or_default();
        matches!(name, "localhost" | "127.0.0.1")
    }

    /// Whether the person thinks of it as an AI on this PC.
    pub fn is_on_this_pc(&self) -> bool {
        self.service.has_address() && !self.service.passes_on() && self.stays_here()
    }

    /// Whether AnyGuide can pick a model that surely costs nothing extra.
    pub fn may_choose(&self) -> bool {
        match self.service.group {
            Group::ThisPc => !self.service.passes_on(),
            Group::Other => true,
            _ => self.service.id == "anthropic",
        }
    }

    pub fn config(&self) -> Config {
        let mut config = Config::at(self.service);
        config.model = self.model.0.trim().into();
        if self.service.has_address() {
            config.base_url = self.address.trim().into();
        }
        config
    }

    pub fn place(&self) -> Option<String> {
        self.config().place().ok()
    }
}

/// Unreadable settings are treated like none: the person chooses again.
pub fn load() -> Settings {
    let mut settings = Settings::load().unwrap_or_default();
    if settings.known.is_empty() {
        // From an older version, which knew only one service at a time.
        settings.remember(settings.ai.clone());
    }
    settings
}

pub fn save(settings: &Settings) -> Result<(), String> {
    settings.save().map_err(|e| format!("{e:#}"))
}

/// What the person calls the service that these settings use.
pub fn name_of(config: &Config) -> String {
    brain::name_of(config)
}

pub fn keys(choice: &Choice) -> Vec<Saved> {
    let saved = choice.place().and_then(|place| keys::list(&place).ok());
    saved.unwrap_or_default()
}

/// The keys of one service.
#[derive(Clone)]
pub struct Shelf {
    pub config: Config,
    pub place: String,
    pub service: &'static Service,
    pub name: String,
    pub keys: Vec<Saved>,
}

impl Shelf {
    fn new(config: Config) -> Option<Self> {
        let place = config.place().ok()?;
        Some(Self {
            service: services::of(&config),
            name: name_of(&config),
            keys: keys::list(&place).unwrap_or_default(),
            place,
            config,
        })
    }
}

/// Every service with a key, the one in use first.
pub fn shelves(settings: &Settings) -> Vec<Shelf> {
    let mut shelves: Vec<Shelf> = Vec::new();
    // Keys can be there for a service that was never used.
    let left = config::key_places().unwrap_or_default();
    let left = left.into_iter().map(|place| {
        let place_is = |s: &&Service| Config::at(s).place().ok().as_ref() == Some(&place);
        match services::SERVICES.iter().find(place_is) {
            Some(service) => Config::at(service),
            None => Config {
                base_url: place,
                ..Config::default()
            },
        }
    });
    let known = settings.known.iter().cloned();
    for config in [settings.ai.clone()].into_iter().chain(known).chain(left) {
        let Some(shelf) = Shelf::new(config) else {
            continue;
        };
        if !shelf.keys.is_empty() && shelves.iter().all(|s| s.place != shelf.place) {
            shelves.push(shelf);
        }
    }
    shelves
}

/// Saves a key that was just checked.
pub fn add_key(config: &Config, key: &str, verdict: Verdict) -> Result<(), String> {
    let add = || {
        let place = config.place()?;
        let id = keys::add(&place, key)?;
        keys::note(&place, id, verdict);
        anyhow::Ok(())
    };
    add().map_err(|e| format!("{e:#}"))
}

/// Whether this key is saved already, so that it need not be checked.
pub fn has_key(config: &Config, key: &str) -> bool {
    let Ok(place) = config.place() else {
        return false;
    };
    let ids = config::key_ids(&place).unwrap_or_default();
    ids.iter()
        .any(|id| config::read_key(&place, *id).ok().flatten().as_deref() == Some(key))
}

/// Asks the server, which can be slow. Never call it on the window's thread.
pub fn destination(choice: &Choice) -> Destination {
    brain::destination(&choice.config())
}

/// Asks the server, which can be slow. Never call it on the window's thread.
pub fn models(choice: &Choice) -> Result<Vec<String>, String> {
    brain::list_models(&choice.config()).map_err(|e| format!("{e:#}"))
}

/// Asks the AI, which can be very slow. Never call it on the window's thread.
pub fn test(choice: &Choice) -> Result<String, String> {
    brain::test(&choice.config()).map_err(|e| format!("{e:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_which_servers_are_on_this_pc() {
        let here = |address: &str| {
            let choice = Choice {
                address: address.into(),
                ..Choice::new(&Config::default())
            };
            choice.stays_here()
        };
        assert!(here("http://localhost:11434/v1"));
        assert!(here("127.0.0.1:8080"));
        assert!(here("http://[::1]:11434"));
        assert!(!here("http://localhost.example.com/v1"));
        assert!(!here("https://localhost@example.com"));
        assert!(!here("http://192.168.1.5:11434"));
    }

    #[test]
    fn the_address_of_a_company_cannot_be_changed() {
        let mut choice = Choice::new(&Config::at(services::by_id("groq").unwrap()));
        choice.address = "https://example.com".into();
        assert!(choice.config().base_url.contains("groq.com"));
        let mut choice = Choice::new(&Config::at(services::by_id("other").unwrap()));
        assert_eq!(choice.place(), None);
        choice.address = " https://example.com/v1 ".into();
        assert_eq!(choice.place().unwrap(), "https://example.com:443");
    }
}
