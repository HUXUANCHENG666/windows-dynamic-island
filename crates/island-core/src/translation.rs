use crate::settings::{AppSettings, TranslateProviderProfile};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TranslateDirection {
    #[default]
    Auto,
    ChineseToEnglish,
    EnglishToChinese,
    JapaneseToChinese,
}

impl TranslateDirection {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "zh-en" => Self::ChineseToEnglish,
            "en-zh" => Self::EnglishToChinese,
            "ja-zh" => Self::JapaneseToChinese,
            _ => Self::Auto,
        }
    }

    pub fn as_setting(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::ChineseToEnglish => "zh-en",
            Self::EnglishToChinese => "en-zh",
            Self::JapaneseToChinese => "ja-zh",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动",
            Self::ChineseToEnglish => "中→英",
            Self::EnglishToChinese => "英→中",
            Self::JapaneseToChinese => "日→中",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Auto => Self::EnglishToChinese,
            Self::EnglishToChinese => Self::JapaneseToChinese,
            Self::JapaneseToChinese => Self::ChineseToEnglish,
            Self::ChineseToEnglish => Self::Auto,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TranslateApiKind {
    #[default]
    Default,
    Custom,
    Libre,
    Azure,
    DeepL,
}

impl TranslateApiKind {
    pub const ALL: [Self; 5] = [
        Self::Default,
        Self::Custom,
        Self::Libre,
        Self::Azure,
        Self::DeepL,
    ];

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "custom" => Self::Custom,
            "libre" => Self::Libre,
            "azure" => Self::Azure,
            "deepl" => Self::DeepL,
            _ => Self::Default,
        }
    }

    pub fn as_setting(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Custom => "custom",
            Self::Libre => "libre",
            Self::Azure => "azure",
            Self::DeepL => "deepl",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "MyMemory",
            Self::Custom => "OpenAI 兼容",
            Self::Libre => "Libre",
            Self::Azure => "Azure F0",
            Self::DeepL => "DeepL",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TranslateApiOptions {
    pub kind: TranslateApiKind,
    pub base_url: Option<String>,
    pub model: Option<String>,
    pub api_key: Option<String>,
    pub region: Option<String>,
}

impl TranslateApiOptions {
    pub fn read_from(settings: &AppSettings, override_kind: Option<TranslateApiKind>) -> Self {
        let kind = override_kind.unwrap_or_else(|| TranslateApiKind::parse(&settings.translate_api));
        match kind {
            TranslateApiKind::Default | TranslateApiKind::Custom => Self {
                kind,
                base_url: clean_opt(settings.translate_api_url.as_deref()),
                model: clean_opt(settings.translate_api_model.as_deref()),
                api_key: clean_opt(settings.translate_api_key.as_deref()),
                region: None,
            },
            _ => {
                let key = kind.as_setting();
                let prof = settings.translate_providers.get(key);
                Self {
                    kind,
                    base_url: prof.and_then(|p| clean_opt(p.url.as_deref())),
                    model: None,
                    api_key: prof.and_then(|p| clean_opt(p.key.as_deref())),
                    region: prof.and_then(|p| clean_opt(p.region.as_deref())),
                }
            }
        }
    }

    pub fn save_to(&self, settings: &mut AppSettings) {
        settings.translate_api = self.kind.as_setting().to_string();
        match self.kind {
            TranslateApiKind::Default => {}
            TranslateApiKind::Custom => {
                settings.translate_api_url = clean_opt(self.base_url.as_deref());
                settings.translate_api_model = clean_opt(self.model.as_deref());
                settings.translate_api_key = clean_opt(self.api_key.as_deref());
            }
            _ => {
                settings.translate_providers.insert(
                    self.kind.as_setting().to_string(),
                    TranslateProviderProfile {
                        url: clean_opt(self.base_url.as_deref()),
                        key: clean_opt(self.api_key.as_deref()),
                        region: clean_opt(self.region.as_deref()),
                    },
                );
            }
        }
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        match self.kind {
            TranslateApiKind::Default => Ok(()),
            TranslateApiKind::Custom => {
                let url = self.base_url.as_deref().unwrap_or("");
                if url.is_empty() || self.model.as_deref().unwrap_or("").is_empty() || self.api_key.as_deref().unwrap_or("").is_empty() {
                    return Err("请先在菜单「翻译」页填写接口地址、模型和密钥");
                }
                normalize_openai_endpoint(url).map(|_| ())
            }
            TranslateApiKind::Libre => {
                let url = self.base_url.as_deref().unwrap_or("");
                if url.is_empty() {
                    return Err("请先填写 LibreTranslate 地址");
                }
                validate_https_or_loopback(url)
            }
            TranslateApiKind::Azure => {
                if self.api_key.as_deref().unwrap_or("").is_empty() {
                    return Err("请先填写 Azure Translator 密钥");
                }
                Ok(())
            }
            TranslateApiKind::DeepL => {
                if self.api_key.as_deref().unwrap_or("").is_empty() {
                    return Err("请先填写 DeepL 密钥");
                }
                Ok(())
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslateTurn {
    pub source: String,
    pub translation: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslateRequest {
    pub text: String,
    pub source: String,
    pub target: String,
    pub clipped: bool,
    pub history: Vec<TranslateTurn>,
}

pub struct TranslatePolicy;

impl TranslatePolicy {
    pub const MAX_INVITE_CHARS: usize = 2000;
    pub const MAX_SEND_CHARS: usize = 400;

    pub fn should_invite(clipboard_text: &str, previous_invite: Option<&str>) -> bool {
        let trimmed = clipboard_text.trim();
        let len = trimmed.chars().count();
        if len == 0 || len > Self::MAX_INVITE_CHARS {
            return false;
        }
        if !trimmed.chars().any(|c| c.is_alphabetic()) {
            return false;
        }
        if let Some(prev) = previous_invite {
            if prev.trim() == trimmed {
                return false;
            }
        }
        true
    }

    pub fn looks_chinese(text: &str) -> bool {
        let mut cjk = 0usize;
        let mut latin = 0usize;
        let mut kana = 0usize;
        for c in text.chars() {
            match c {
                '\u{4E00}'..='\u{9FFF}' => cjk += 1,
                'A'..='Z' | 'a'..='z' => latin += 1,
                '\u{3040}'..='\u{30FF}' | '\u{31F0}'..='\u{31FF}' => kana += 1,
                _ => {}
            }
        }
        cjk > 0 && kana == 0 && cjk * 2 >= latin
    }

    pub fn looks_japanese(text: &str) -> bool {
        text.chars()
            .any(|c| matches!(c, '\u{3040}'..='\u{30FF}' | '\u{31F0}'..='\u{31FF}'))
    }

    pub fn build_request(raw: &str, direction: TranslateDirection) -> Option<TranslateRequest> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        let char_count = trimmed.chars().count();
        let clipped = char_count > Self::MAX_SEND_CHARS;
        let text: String = if clipped {
            trimmed.chars().take(Self::MAX_SEND_CHARS).collect()
        } else {
            trimmed.to_string()
        };

        let (source, target) = match direction {
            TranslateDirection::ChineseToEnglish => ("zh-CN", "en"),
            TranslateDirection::EnglishToChinese => ("en", "zh-CN"),
            TranslateDirection::JapaneseToChinese => ("ja", "zh-CN"),
            TranslateDirection::Auto => {
                if Self::looks_japanese(&text) {
                    ("ja", "zh-CN")
                } else if Self::looks_chinese(&text) {
                    ("zh-CN", "en")
                } else {
                    ("en", "zh-CN")
                }
            }
        };

        Some(TranslateRequest {
            text,
            source: source.to_string(),
            target: target.to_string(),
            clipped,
            history: Vec::new(),
        })
    }
}

pub fn validate_https_or_loopback(url: &str) -> Result<(), &'static str> {
    let trimmed = url.trim();
    if trimmed.contains('@') {
        return Err("接口地址不允许包含用户信息");
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("https://") {
        return Ok(());
    }
    if let Some(rest) = lower.strip_prefix("http://") {
        let host = rest.split('/').next().unwrap_or("").split(':').next().unwrap_or("");
        if host == "localhost" || host == "127.0.0.1" || host == "[::1]" {
            return Ok(());
        }
    }
    Err("接口地址仅支持 https，或本机 http://127.0.0.1 / localhost")
}

pub fn normalize_openai_endpoint(url: &str) -> Result<String, &'static str> {
    validate_https_or_loopback(url)?;
    let trimmed = url.trim().trim_end_matches('/');
    let lower = trimmed.to_ascii_lowercase();
    if lower.ends_with("/chat/completions") {
        Ok(trimmed.to_string())
    } else if lower.ends_with("/v1") {
        Ok(format!("{trimmed}/chat/completions"))
    } else {
        Ok(format!("{trimmed}/v1/chat/completions"))
    }
}

#[derive(Serialize)]
struct ChatMsg<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Serialize)]
struct ThinkingOpt<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
}

#[derive(Serialize)]
struct ChatBody<'a> {
    model: &'a str,
    temperature: i32,
    max_tokens: usize,
    messages: Vec<ChatMsg<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    thinking: Option<ThinkingOpt<'a>>,
}

pub fn build_chat_completions_body(
    model: &str,
    text: &str,
    target: &str,
    disable_thinking: bool,
    history: &[TranslateTurn],
) -> String {
    let system = if target.to_ascii_lowercase().starts_with("en") {
        "You are a translation engine. Translate the user text into English. Return only the translation: no explanation, no original text, no quotes, no notes."
    } else {
        "You are a translation engine. Translate the user text into Simplified Chinese. Return only the translation: no explanation, no original text, no quotes, no notes."
    };
    let mut messages = Vec::with_capacity(history.len() * 2 + 2);
    messages.push(ChatMsg { role: "system", content: system });
    for turn in history {
        if !turn.source.trim().is_empty() && !turn.translation.trim().is_empty() {
            messages.push(ChatMsg { role: "user", content: &turn.source });
            messages.push(ChatMsg { role: "assistant", content: &turn.translation });
        }
    }
    messages.push(ChatMsg { role: "user", content: text });
    let max_tokens = (text.chars().count() * 2 + 64).clamp(128, 2048);
    let body = ChatBody {
        model: model.trim(),
        temperature: 0,
        max_tokens,
        messages,
        thinking: if disable_thinking {
            Some(ThinkingOpt { kind: "disabled" })
        } else {
            None
        },
    };
    serde_json::to_string(&body).unwrap_or_else(|_| "{}".to_string())
}

#[derive(Deserialize)]
struct ChatChoice {
    message: Option<ChatMessageOut>,
}

#[derive(Deserialize)]
struct ChatMessageOut {
    content: Option<String>,
}

#[derive(Deserialize)]
struct ChatResponse {
    choices: Option<Vec<ChatChoice>>,
}

pub fn parse_chat_completion(json: &str) -> Option<String> {
    let resp: ChatResponse = serde_json::from_str(json).ok()?;
    let text = resp.choices?.into_iter().next()?.message?.content?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Bounded 256-entry LRU cache to avoid redundant translation API calls.
#[derive(Debug, Default)]
pub struct TranslationCache {
    entries: VecDeque<(String, String)>,
}

impl TranslationCache {
    pub const LIMIT: usize = 256;

    pub fn get(&mut self, key: &str) -> Option<String> {
        let pos = self.entries.iter().position(|(k, _)| k == key)?;
        let (k, v) = self.entries.remove(pos)?;
        let out = v.clone();
        self.entries.push_front((k, v));
        Some(out)
    }

    pub fn put(&mut self, key: String, value: String) {
        if let Some(pos) = self.entries.iter().position(|(k, _)| k == &key) {
            self.entries.remove(pos);
        }
        self.entries.push_front((key, value));
        while self.entries.len() > Self::LIMIT {
            self.entries.pop_back();
        }
    }
}

fn clean_opt(s: Option<&str>) -> Option<String> {
    s.map(str::trim).filter(|v| !v.is_empty()).map(str::to_string)
}
