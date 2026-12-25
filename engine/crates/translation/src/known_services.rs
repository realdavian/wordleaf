//! The list of services that the app knows, as data. To add one, add an entry: what it is called, where it speaks the
//! common chat format, and where its users get a key. A service that is not here works too, by its address.
//!
//! Every address and every page for keys was called on 2026-12-25.

use network_access::ServiceAddress;
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy)]
pub struct KnownService {
    pub name: &'static str,
    /// What the user would otherwise have to look up.
    pub address: &'static str,
    /// Where else it answers. One that begins with a dot stands for all that end with it.
    also_at: &'static [&'static str],
    /// The page where the user gets a key. `None` when it needs none.
    pub key_page: Option<&'static str>,
    /// Where it says which models it has.
    pub(crate) models_at: &'static str,
    /// What it asks for its models, where that was looked up.
    prices: &'static [(&'static str, Price)],
    /// What else to send with every request.
    extra_setting: Option<fn() -> (&'static str, Value)>,
}

/// Dollars for a million tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Price {
    pub(crate) sent: f64,
    pub(crate) received: f64,
}

const USUAL: KnownService = KnownService {
    name: "",
    address: "",
    also_at: &[],
    key_page: None,
    models_at: "models",
    prices: &[],
    extra_setting: None,
};

/// By their names, and those on this computer last.
pub const KNOWN_SERVICES: &[KnownService] = &[
    KnownService {
        name: "Anthropic",
        address: "https://api.anthropic.com/v1",
        key_page: Some("https://platform.claude.com/keys/api-keys"),
        // It names only 20 unless it is asked for more.
        models_at: "models?limit=1000",
        ..USUAL
    },
    KnownService {
        name: "Cerebras",
        address: "https://api.cerebras.ai/v1",
        key_page: Some("https://cloud.cerebras.ai"),
        ..USUAL
    },
    KnownService {
        name: "DeepSeek",
        address: "https://api.deepseek.com",
        key_page: Some("https://platform.deepseek.com/api_keys"),
        prices: DEEPSEEK_PRICES,
        extra_setting: Some(without_thinking),
        ..USUAL
    },
    KnownService {
        name: "Fireworks AI",
        address: "https://api.fireworks.ai/inference/v1",
        key_page: Some("https://app.fireworks.ai/settings/users/api-keys"),
        ..USUAL
    },
    KnownService {
        name: "Google Gemini",
        address: "https://generativelanguage.googleapis.com/v1beta/openai",
        key_page: Some("https://aistudio.google.com/apikey"),
        ..USUAL
    },
    KnownService {
        name: "Groq",
        address: "https://api.groq.com/openai/v1",
        key_page: Some("https://console.groq.com/keys"),
        ..USUAL
    },
    KnownService {
        name: "Hugging Face",
        address: "https://router.huggingface.co/v1",
        key_page: Some("https://huggingface.co/settings/tokens"),
        ..USUAL
    },
    KnownService {
        name: "MiniMax",
        address: "https://api.minimax.io/v1",
        key_page: Some("https://platform.minimax.io/console/keys"),
        ..USUAL
    },
    KnownService {
        name: "MiniMax (China)",
        address: "https://api.minimaxi.com/v1",
        key_page: Some("https://platform.minimaxi.com/console/keys"),
        ..USUAL
    },
    KnownService {
        name: "Mistral",
        address: "https://api.mistral.ai/v1",
        key_page: Some("https://console.mistral.ai/api-keys"),
        ..USUAL
    },
    KnownService {
        name: "Moonshot (Kimi)",
        address: "https://api.moonshot.ai/v1",
        key_page: Some("https://platform.kimi.ai/console/api-keys"),
        ..USUAL
    },
    KnownService {
        name: "Moonshot (Kimi, China)",
        address: "https://api.moonshot.cn/v1",
        key_page: Some("https://platform.kimi.com/console/api-keys"),
        ..USUAL
    },
    KnownService {
        name: "OpenAI",
        address: "https://api.openai.com/v1",
        key_page: Some("https://platform.openai.com/api-keys"),
        ..USUAL
    },
    KnownService {
        name: "OpenRouter",
        address: "https://openrouter.ai/api/v1",
        key_page: Some("https://openrouter.ai/settings/keys"),
        ..USUAL
    },
    KnownService {
        name: "Qwen (Alibaba Cloud)",
        address: "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
        // Newer accounts have an address of their own in one of its regions.
        also_at: &[
            "dashscope-us.aliyuncs.com",
            ".ap-southeast-1.maas.aliyuncs.com",
            ".ap-northeast-1.maas.aliyuncs.com",
            ".cn-hongkong.maas.aliyuncs.com",
            ".eu-central-1.maas.aliyuncs.com",
            ".us-east-1.maas.aliyuncs.com",
        ],
        key_page: Some("https://modelstudio.console.alibabacloud.com/?tab=playground#/api-key"),
        ..USUAL
    },
    KnownService {
        name: "Qwen (Alibaba Cloud, China)",
        address: "https://dashscope.aliyuncs.com/compatible-mode/v1",
        also_at: &[".cn-beijing.maas.aliyuncs.com"],
        key_page: Some("https://bailian.console.aliyun.com/?tab=model#/api-key"),
        ..USUAL
    },
    KnownService {
        name: "SiliconFlow",
        address: "https://api.siliconflow.com/v1",
        key_page: Some("https://cloud.siliconflow.com/account/ak"),
        ..USUAL
    },
    KnownService {
        name: "SiliconFlow (China)",
        address: "https://api.siliconflow.cn/v1",
        key_page: Some("https://cloud.siliconflow.cn/account/ak"),
        ..USUAL
    },
    KnownService {
        name: "Together AI",
        address: "https://api.together.ai/v1",
        also_at: &["api.together.xyz"],
        key_page: Some("https://api.together.ai/settings/api-keys"),
        ..USUAL
    },
    KnownService {
        name: "xAI",
        address: "https://api.x.ai/v1",
        key_page: Some("https://console.x.ai"),
        ..USUAL
    },
    KnownService {
        name: "Z.ai (GLM)",
        address: "https://api.z.ai/api/paas/v4",
        key_page: Some("https://z.ai/manage-apikey/apikey-list"),
        ..USUAL
    },
    KnownService {
        name: "Zhipu (GLM, China)",
        address: "https://open.bigmodel.cn/api/paas/v4",
        key_page: Some("https://bigmodel.cn/usercenter/proj-mgmt/apikeys"),
        ..USUAL
    },
    KnownService {
        name: "LM Studio",
        address: "http://localhost:1234/v1",
        also_at: &["127.0.0.1:1234"],
        ..USUAL
    },
    KnownService {
        name: "Ollama",
        address: "http://localhost:11434/v1",
        also_at: &["127.0.0.1:11434"],
        ..USUAL
    },
];

/// The most that DeepSeek asks, on workdays at busy hours; at other times it is half. From its price list of
/// 2026-12-24.
const DEEPSEEK_PRICES: &[(&str, Price)] = &[
    (
        "deepseek-flash",
        Price {
            sent: 0.30,
            received: 1.20,
        },
    ),
    (
        "deepseek-v4-pro",
        Price {
            sent: 1.32,
            received: 3.96,
        },
    ),
];

/// DeepSeek's models think before they answer unless they are told not to; that takes longer, costs more, and a
/// translation does not need it.
fn without_thinking() -> (&'static str, Value) {
    ("thinking", json!({"type": "disabled"}))
}

impl KnownService {
    /// The places it is known by, as [`ServiceAddress::place`] says them. One that begins with a dot stands for all
    /// that end with it.
    pub fn places(&self) -> Vec<String> {
        let own = ServiceAddress::new(self.address).map(|address| address.place());
        let others = self.also_at.iter().map(|place| (*place).to_owned());
        own.into_iter().chain(others).collect()
    }

    /// The service that answers at this address, if it is on the list.
    pub fn at(address: &ServiceAddress) -> Option<&'static Self> {
        let place = address.place();
        KNOWN_SERVICES.iter().find(|service| {
            service.places().iter().any(|known| {
                *known == place || (known.starts_with('.') && place.ends_with(known.as_str()))
            })
        })
    }
}

pub(crate) fn price_of(address: &ServiceAddress, model: &str) -> Option<Price> {
    let mut prices = KnownService::at(address)?.prices.iter();
    prices
        .find(|(known, _)| *known == model)
        .map(|(_, price)| *price)
}

/// What else to send to a service.
pub(crate) fn extra_setting(address: &ServiceAddress) -> Option<(&'static str, Value)> {
    KnownService::at(address)?.extra_setting.map(|make| make())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn name_at(address: &str) -> Option<&'static str> {
        KnownService::at(&ServiceAddress::new(address).unwrap()).map(|service| service.name)
    }

    #[test]
    fn every_service_is_found_by_its_own_address_and_no_other_is() {
        for service in KNOWN_SERVICES {
            assert_eq!(name_at(service.address), Some(service.name));
            let address = ServiceAddress::new(service.address).unwrap();
            assert_eq!(
                service.key_page.is_none(),
                address.is_on_this_computer(),
                "{}",
                service.name
            );
            let same_name = |other: &&KnownService| other.name == service.name;
            assert_eq!(KNOWN_SERVICES.iter().filter(same_name).count(), 1);
        }
    }

    #[test]
    fn a_service_is_known_however_its_address_was_written() {
        for (address, name) in [
            ("https://API.deepseek.com/v1/chat/completions", "DeepSeek"),
            ("http://127.0.0.1:11434/v1", "Ollama"),
            (
                "https://ws-1.cn-beijing.maas.aliyuncs.com/compatible-mode/v1",
                "Qwen (Alibaba Cloud, China)",
            ),
            (
                "https://ws-1.eu-central-1.maas.aliyuncs.com/compatible-mode/v1",
                "Qwen (Alibaba Cloud)",
            ),
        ] {
            assert_eq!(name_at(address), Some(name), "{address}");
        }
        for address in [
            "https://api.example.com/v1",
            "https://api.deepseek.com.example.com",
            "http://localhost:8080/v1",
        ] {
            assert_eq!(name_at(address), None, "{address}");
        }
    }
}
