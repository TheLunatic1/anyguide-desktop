//! The settings screen's link to `config`: which AI, which model, which server.

use std::fmt;

use crate::brain::{self, Destination};
use crate::config::{self, Config, Provider};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ai {
    Local,
    Cloud,
}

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

#[derive(Clone)]
pub struct Choice {
    pub model: Model,
    /// Not used by Anthropic, which has only one.
    pub address: String,
    pub key_saved: bool,
}

impl Ai {
    fn provider(self) -> Provider {
        match self {
            Self::Local => Provider::OpenAiCompatible,
            Self::Cloud => Provider::Anthropic,
        }
    }
}

impl Choice {
    pub fn new(config: Config) -> Self {
        Self {
            key_saved: config::has_api_key(&config),
            model: Model(config.model),
            address: config.base_url,
        }
    }

    /// A key belongs to one server, so another address may not have one.
    pub fn set_address(&mut self, address: String) {
        self.address = address;
        self.key_saved = config::has_api_key(&self.config(Ai::Local));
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

    fn config(&self, ai: Ai) -> Config {
        Config {
            provider: ai.provider(),
            model: self.model.0.trim().into(),
            base_url: self.address.trim().into(),
        }
    }
}

/// The AI in use, and what is chosen for the local one and for the cloud.
pub fn load() -> (Ai, Choice, Choice) {
    let unsaved = |ai: Ai| Config {
        provider: ai.provider(),
        ..Config::default()
    };
    // Unreadable settings are treated like none: the person chooses again.
    let config = Config::load().unwrap_or_default();
    let (ai, local, cloud) = match config.provider {
        Provider::OpenAiCompatible => (Ai::Local, config, unsaved(Ai::Cloud)),
        Provider::Anthropic => (Ai::Cloud, unsaved(Ai::Local), config),
    };
    (ai, Choice::new(local), Choice::new(cloud))
}

pub fn save(ai: Ai, choice: &Choice) -> Result<(), String> {
    choice.config(ai).save().map_err(|e| format!("{e:#}"))
}

/// Saves the key for the chosen server only. An empty key removes it.
pub fn save_key(ai: Ai, choice: &Choice, key: &str) -> Result<(), String> {
    config::set_api_key(&choice.config(ai), key).map_err(|e| format!("{e:#}"))
}

/// Asks the server, which can be slow. Never call it on the window's thread.
pub fn destination(ai: Ai, choice: &Choice) -> Destination {
    brain::destination(&choice.config(ai))
}

/// Asks the server, which can be slow. Never call it on the window's thread.
pub fn models(ai: Ai, choice: &Choice) -> Result<Vec<String>, String> {
    brain::list_models(&choice.config(ai)).map_err(|e| format!("{e:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_which_servers_are_on_this_pc() {
        let here = |address: &str| {
            let choice = Choice {
                model: Model::default(),
                address: address.into(),
                key_saved: false,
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
}
