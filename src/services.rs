//! The AI services that AnyGuide knows: where they are, where a key for them
//! comes from, and what is special about them.
//!
//! The addresses and quirks were first taken from FreeLLMAPI (MIT licence, see
//! THIRD-PARTY-NOTICES.md), and each address was then asked without a key.

use crate::config::{Config, Provider};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Group {
    ThisPc,
    FreeTier,
    Paid,
    Other,
}

impl Group {
    pub const ALL: [Self; 4] = [Self::ThisPc, Self::FreeTier, Self::Paid, Self::Other];

    pub fn title(self) -> &'static str {
        match self {
            Self::ThisPc => "On this PC",
            Self::FreeTier => "Online, can be tried for free",
            Self::Paid => "Online, paid",
            Self::Other => "Something else",
        }
    }
}

/// How a key can be checked without using any of the person's credit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyCheck {
    /// The list of models needs a key that works.
    Models,
    /// Another address that only answers with a key that works.
    Path(&'static str),
    /// The list of models is public, or nobody knows whether it is.
    Compare,
    /// There is no free way to ask.
    Never,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    /// On this PC, and it never asks for one.
    Unused,
    /// Only some servers want one.
    Maybe,
    Needed,
}

#[derive(PartialEq, Eq, Debug)]
pub struct Service {
    /// Written to the settings file, so it never changes.
    pub id: &'static str,
    pub name: &'static str,
    pub group: Group,
    /// Empty if the person types it.
    pub base: &'static str,
    /// Where the person gets a key. Opened only when they ask for it.
    pub key_page: &'static str,
    pub key: Key,
    pub check: KeyCheck,
    /// One plain sentence for the settings.
    pub about: &'static str,
    /// It refuses requests that allow several tool calls at once.
    pub one_call: bool,
}

impl Service {
    /// Whether the person may change the address. A server on this PC can use
    /// another port, but the address of a company is always the same.
    pub fn has_address(&self) -> bool {
        matches!(self.group, Group::ThisPc | Group::Other)
    }

    pub fn takes_key(&self) -> bool {
        self.key != Key::Unused
    }

    /// It listens on this PC, but passes everything on over the internet.
    pub fn passes_on(&self) -> bool {
        self.id == FREELLMAPI
    }
}

const FREELLMAPI: &str = "freellmapi";

const ONLINE: Service = Service {
    id: "",
    name: "",
    group: Group::Paid,
    base: "",
    key_page: "",
    key: Key::Needed,
    check: KeyCheck::Models,
    about: "Needs a key from your account there. Use costs money.",
    one_call: false,
};

const FREE: Service = Service {
    group: Group::FreeTier,
    about: "Needs a key from your account there. It can be used for free, with limits that the \
            service sets and may change.",
    ..ONLINE
};

const LOCAL: Service = Service {
    group: Group::ThisPc,
    key: Key::Unused,
    ..ONLINE
};

pub static SERVICES: [Service; 23] = [
    Service {
        id: "ollama",
        name: "Ollama",
        // The number avoids a slow IPv6 attempt for "localhost".
        base: "http://127.0.0.1:11434/v1",
        key_page: "https://ollama.com",
        about: "A free program that runs AI models on this PC. No account is needed.",
        ..LOCAL
    },
    Service {
        id: "lmstudio",
        name: "LM Studio",
        base: "http://127.0.0.1:1234/v1",
        key_page: "https://lmstudio.ai",
        about: "A free program that runs AI models on this PC. Start its local server first.",
        ..LOCAL
    },
    Service {
        id: FREELLMAPI,
        name: "FreeLLMAPI",
        base: "http://127.0.0.1:31415/v1",
        key_page: "https://github.com/tashfeenahmed/freellmapi",
        key: Key::Needed,
        about: "A program on this PC that passes your text on to online services. Copy the key \
                from its own window.",
        ..LOCAL
    },
    Service {
        id: "gemini",
        name: "Google Gemini",
        base: "https://generativelanguage.googleapis.com/v1beta/openai",
        key_page: "https://aistudio.google.com/apikey",
        ..FREE
    },
    Service {
        id: "groq",
        name: "Groq",
        base: "https://api.groq.com/openai/v1",
        key_page: "https://console.groq.com/keys",
        ..FREE
    },
    Service {
        id: "cerebras",
        name: "Cerebras",
        base: "https://api.cerebras.ai/v1",
        key_page: "https://cloud.cerebras.ai",
        ..FREE
    },
    Service {
        id: "mistral",
        name: "Mistral",
        base: "https://api.mistral.ai/v1",
        key_page: "https://console.mistral.ai/api-keys",
        ..FREE
    },
    Service {
        id: "openrouter",
        name: "OpenRouter",
        base: "https://openrouter.ai/api/v1",
        key_page: "https://openrouter.ai/settings/keys",
        // Its list of models is public.
        check: KeyCheck::Path("/key"),
        about: "One account for models from many companies. Some models are free, with limits.",
        ..FREE
    },
    Service {
        id: "nvidia",
        name: "NVIDIA",
        base: "https://integrate.api.nvidia.com/v1",
        key_page: "https://build.nvidia.com/settings/api-keys",
        check: KeyCheck::Never,
        one_call: true,
        ..FREE
    },
    Service {
        id: "cohere",
        name: "Cohere",
        base: "https://api.cohere.ai/compatibility/v1",
        key_page: "https://dashboard.cohere.com/api-keys",
        ..FREE
    },
    Service {
        id: "huggingface",
        name: "Hugging Face",
        base: "https://router.huggingface.co/v1",
        key_page: "https://huggingface.co/settings/tokens",
        check: KeyCheck::Never,
        ..FREE
    },
    Service {
        id: "zai",
        name: "Z.ai",
        base: "https://api.z.ai/api/paas/v4",
        key_page: "https://z.ai/manage-apikey/apikey-list",
        ..FREE
    },
    Service {
        id: "ollama-cloud",
        name: "Ollama Cloud",
        base: "https://ollama.com/v1",
        key_page: "https://ollama.com/settings/keys",
        check: KeyCheck::Never,
        ..FREE
    },
    Service {
        id: "openai",
        name: "OpenAI",
        base: "https://api.openai.com/v1",
        key_page: "https://platform.openai.com/api-keys",
        ..ONLINE
    },
    Service {
        id: ANTHROPIC,
        name: "Anthropic",
        base: crate::brain::ANTHROPIC_URL,
        key_page: "https://console.anthropic.com/settings/keys",
        ..ONLINE
    },
    Service {
        id: "deepseek",
        name: "DeepSeek",
        base: "https://api.deepseek.com/v1",
        key_page: "https://platform.deepseek.com/api_keys",
        ..ONLINE
    },
    Service {
        id: "xai",
        name: "xAI",
        base: "https://api.x.ai/v1",
        key_page: "https://console.x.ai",
        ..ONLINE
    },
    Service {
        id: "together",
        name: "Together",
        base: "https://api.together.ai/v1",
        key_page: "https://api.together.ai/settings/api-keys",
        ..ONLINE
    },
    Service {
        id: "fireworks",
        name: "Fireworks",
        base: "https://api.fireworks.ai/inference/v1",
        key_page: "https://app.fireworks.ai/settings/users/api-keys",
        ..ONLINE
    },
    Service {
        id: "moonshot",
        name: "Moonshot (Kimi)",
        base: "https://api.moonshot.ai/v1",
        key_page: "https://platform.moonshot.ai/console/api-keys",
        ..ONLINE
    },
    Service {
        id: "qwen",
        name: "Qwen (Alibaba Cloud)",
        base: "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
        key_page: "https://modelstudio.console.alibabacloud.com",
        ..ONLINE
    },
    Service {
        id: "siliconflow",
        name: "SiliconFlow",
        base: "https://api.siliconflow.com/v1",
        key_page: "https://cloud.siliconflow.com/account/ak",
        ..ONLINE
    },
    Service {
        id: OTHER,
        name: "Another server",
        group: Group::Other,
        key: Key::Maybe,
        check: KeyCheck::Compare,
        about: "Any server that works like OpenAI's. Type its address.",
        ..ONLINE
    },
];

const ANTHROPIC: &str = "anthropic";
const OTHER: &str = "other";

pub fn by_id(id: &str) -> Option<&'static Service> {
    SERVICES.iter().find(|s| s.id == id)
}

/// The service that these settings use. Goes by the address, because that is
/// where the text and the key really go.
pub fn of(config: &Config) -> &'static Service {
    if config.provider == Provider::Anthropic {
        return by_id(ANTHROPIC).expect("in the list");
    }
    let place = config.place().ok();
    // Two spellings of this PC.
    let place = place.map(|p| p.replace("//localhost:", "//127.0.0.1:"));
    let same = |service: &&Service| {
        let theirs = Config::at(service).place().ok();
        theirs.is_some() && theirs == place
    };
    // A server on this PC may have been moved to another port.
    let named = by_id(&config.service).filter(|s| s.group == Group::ThisPc);
    let same = SERVICES
        .iter()
        .filter(|s| s.id != ANTHROPIC)
        .find(same)
        .or(named);
    same.unwrap_or_else(|| by_id(OTHER).expect("in the list"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_service_is_complete_and_listed_once() {
        for (i, service) in SERVICES.iter().enumerate() {
            let before = &SERVICES[..i];
            assert!(before.iter().all(|s| s.id != service.id));
            assert!(before.iter().all(|s| s.name != service.name));
            assert_eq!(of(&Config::at(service)), service, "{}", service.id);
            if service.group != Group::Other {
                assert!(service.key_page.starts_with("https://"));
                assert!(Config::at(service).place().is_ok());
            }
            if matches!(service.group, Group::FreeTier | Group::Paid) {
                assert!(service.base.starts_with("https://"), "{}", service.id);
                assert_eq!(service.key, Key::Needed);
            }
            assert!(!service.about.is_empty());
        }
    }

    #[test]
    fn the_address_decides_and_not_the_name() {
        let groq = by_id("groq").unwrap();
        let moved = Config {
            base_url: "https://example.com/v1".into(),
            ..Config::at(groq)
        };
        assert_eq!(of(&moved).id, OTHER);
        // A program on this PC can listen somewhere else and is still itself,
        // so it is still known to pass text on.
        let moved = Config {
            base_url: "http://127.0.0.1:3001/v1".into(),
            ..Config::at(by_id(FREELLMAPI).unwrap())
        };
        assert!(of(&moved).passes_on());
        let spelled = Config {
            base_url: "http://localhost:31415/v1".into(),
            ..Config::default()
        };
        assert!(of(&spelled).passes_on());
    }
}
