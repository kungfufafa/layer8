use laravel::ai::{
    self, Agent, InsufficientCredits, InvalidOutput, Overloaded, PendingPrompt, ProviderError, ProviderOptions,
    RateLimited, ReasoningEffort, Response, Stream,
};
use laravel::config::ai::{Anthropic, Gemini, OpenAiCompatible, ProviderConfig};
use laravel::http::client::{self, PendingRequest};
use laravel::prelude::*;
use laravel::{Error, lang};
use serde::Serialize;
use serde_json::{Value, json};

use crate::ai::agents::Assistant;
use crate::models::{AiProvider, Conversation, User};

/// How long an AI may think before its first word, and between two words.
const THINKING_MINUTES: i64 = 10;

/// Room for the thoughts of Claude as well as its answer.
const CLAUDE_TOKENS: u32 = 32_000;

/// The models of Claude that can show a summary of what they think.
const THINKING_ALOUD: [&str; 5] = [
    "claude-fable-5",
    "claude-haiku-5",
    "claude-mythos-5",
    "claude-opus-5",
    "claude-sonnet-5",
];

/// How much of a chat an AI is reminded of. Cutting off the beginning would also mean that nothing of
/// it is read from the cache anymore.
const REMEMBERED_MESSAGES: usize = 1_000;

const CLAUDE_MODEL: &str = "claude-opus-5-6";
const ANTHROPIC_VERSION: &str = "2023-06-01";
const GEMINI_NAME: &str = "models/";

/// Everything it takes to ask an AI something.
pub struct AiAccess {
    pub provider: AiProvider,
    pub base_url: Option<String>,
    pub model: String,
    pub api_key: Option<String>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct AiModel {
    pub id: String,
    pub name: String,
}

/// Why an AI didn't answer.
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    Key,
    Address,
    Model,
    Credits,
    Busy,
    TooLong,
    Tools,
    Unreadable,
    Other(String),
}

impl AiAccess {
    /// Asks an agent something, and waits for as long as it keeps thinking.
    pub async fn ask<A>(&self, agent: A, question: &str) -> laravel::Result<Response<A::Output>>
    where
        A: Agent<Output: Clone> + Clone,
    {
        let answer = self.prepare(agent.clone().prompt(question)).stream().finish().await;

        match answer {
            // Not every service that speaks this language can be held to a schema...
            Err(error) if self.provider == AiProvider::OpenAiCompatible && is_status(&error, 400) => {
                let question = format!(
                    "{question}\n\nAnswer with only JSON that matches this schema:\n{}",
                    <A::Output as ai::Schema>::schema()
                );
                let options =
                    ProviderOptions::new().set("openai_compatible", "response_format", json!({ "type": "text" }));

                self.prepare(agent.prompt(question))
                    .provider_options(options)
                    .stream()
                    .finish()
                    .await
            }
            answer => answer,
        }
    }

    /// Goes on with a chat, and keeps what is said in it.
    pub fn converse(
        &self,
        assistant: Assistant,
        user: &User,
        conversation: &Conversation,
        connection_id: u64,
        text: &str,
    ) -> Stream<String> {
        let prompt = assistant
            .for_user(user)
            .resume(&conversation.id)
            .max_conversation_messages(REMEMBERED_MESSAGES)
            .meta(json!({ "ai_connection_id": connection_id }))
            .prompt(text);

        self.prepare(prompt).provider_options(self.chat_options()).stream()
    }

    /// Finds out whether the key and the model work, with the shortest question there is.
    pub async fn check(&self) -> Result<(), Refusal> {
        self.prepare(ai::prompt("Reply with OK."))
            .reasoning(match self.provider {
                AiProvider::Anthropic => ReasoningEffort::Low,
                _ => ReasoningEffort::ProviderDefault,
            })
            .timeout(1.minutes())
            .await
            .map(drop)
            .map_err(|error| Refusal::from(&error))
    }

    /// The models that this key can use.
    pub async fn models(&self) -> Result<Vec<AiModel>, Refusal> {
        let key = self.api_key.as_deref().unwrap_or_default();
        let url = format!("{}/models", self.base_url());
        let request = match self.provider {
            AiProvider::Anthropic => client::get(url)
                .query([("limit", "100")])
                .header("x-api-key", key)
                .header("anthropic-version", ANTHROPIC_VERSION),
            AiProvider::Gemini => client::get(url)
                .query([("pageSize", "200")])
                .header("x-goog-api-key", key),
            AiProvider::OpenAiCompatible if key.is_empty() => client::get(url),
            AiProvider::OpenAiCompatible => client::get(url).token(key),
        };
        let answer: Value = match request.timeout(20.seconds()).ensure_successful().await {
            Ok(response) => response.json().map_err(|_| Refusal::Address)?,
            Err(error) => return Err(self.refusal_of(&error)),
        };

        Ok(["data", "models"]
            .iter()
            .filter_map(|list| answer[list].as_array())
            .flatten()
            .filter(|model| can_chat(model))
            .filter_map(AiModel::read)
            .collect())
    }

    fn base_url(&self) -> String {
        match self.provider {
            AiProvider::Anthropic => Anthropic::default().base_url,
            AiProvider::Gemini => Gemini::default().base_url,
            AiProvider::OpenAiCompatible => self.base_url.clone().unwrap_or_default(),
        }
    }

    fn target(&self) -> ProviderConfig {
        let key = self.api_key.clone().unwrap_or_default();

        match self.provider {
            AiProvider::Anthropic => ProviderConfig::Anthropic(Anthropic::with_api_key(key)),
            AiProvider::Gemini => ProviderConfig::Gemini(Gemini::with_api_key(key)),
            AiProvider::OpenAiCompatible => {
                ProviderConfig::OpenAiCompatible(OpenAiCompatible::new(self.base_url()).api_key(key))
            }
        }
    }

    fn prepare<A: Agent>(&self, prompt: PendingPrompt<A>) -> PendingPrompt<A> {
        let prompt = prompt.provider(self.target()).model(self.model.as_str());

        match self.provider {
            AiProvider::Anthropic => prompt.max_tokens(CLAUDE_TOKENS).reasoning(ReasoningEffort::Medium),
            AiProvider::Gemini | AiProvider::OpenAiCompatible => prompt,
        }
    }

    /// A chat sends everything that was said before again, which costs much less from the cache.
    fn chat_options(&self) -> ProviderOptions {
        let options = ProviderOptions::new().set("anthropic", "cache_control", json!({ "type": "ephemeral" }));

        if THINKING_ALOUD.iter().any(|name| self.model.starts_with(name)) {
            options.set(
                "anthropic",
                "thinking",
                json!({ "type": "adaptive", "display": "summarized" }),
            )
        } else {
            options
        }
    }

    fn refusal_of(&self, error: &client::Error) -> Refusal {
        let Some(status) = error.response().map(|response| response.status().as_u16()) else {
            return Refusal::Address;
        };

        match status {
            // Google answers a wrong key as if the question itself were wrong...
            400 | 401 | 403 => Refusal::Key,
            402 => Refusal::Credits,
            429 | 503 | 529 => Refusal::Busy,
            _ => Refusal::Address,
        }
    }
}

impl AiModel {
    fn read(model: &Value) -> Option<Self> {
        let id = model["id"]
            .as_str()
            .or_else(|| model["name"].as_str()?.strip_prefix(GEMINI_NAME))?;
        let name = ["display_name", "displayName"]
            .iter()
            .find_map(|field| model[field].as_str());

        Some(Self {
            id: id.to_owned(),
            name: name.unwrap_or(id).to_owned(),
        })
    }
}

/// Google lists models that only draw or listen too.
fn can_chat(model: &Value) -> bool {
    model["supportedGenerationMethods"]
        .as_array()
        .is_none_or(|methods| methods.iter().any(|method| method == "generateContent"))
}

impl Refusal {
    /// The field of the form that it's about.
    pub fn field(&self) -> &'static str {
        match self {
            Self::Address => "base_url",
            Self::Model | Self::TooLong | Self::Tools | Self::Unreadable => "model",
            Self::Key | Self::Credits | Self::Busy | Self::Other(_) => "api_key",
        }
    }

    pub fn explain(&self) -> String {
        match self {
            Self::Key => lang::get!("The AI service refused this API key. Check that it was copied completely."),
            Self::Address => lang::get!("The AI service couldn't be reached at this address."),
            Self::Model => lang::get!("The AI service doesn't know this model, or this key may not use it."),
            Self::Credits => lang::get!("The balance at the AI service has run out."),
            Self::Busy => lang::get!("The AI service is busy, or its usage limit was reached. Try again later."),
            Self::TooLong => {
                lang::get!("The inventory is too large for this model. Choose one that can read more at once.")
            }
            Self::Tools => {
                lang::get!("This model can't look things up in the inventory. Choose one that supports tools.")
            }
            Self::Unreadable => {
                lang::get!("This model's answer couldn't be read. Try again, or choose a more capable model.")
            }
            Self::Other(message) => lang::get!("The AI service answered: :message", message = message),
        }
    }

    fn of(error: &ProviderError) -> Self {
        let message = error.message.to_lowercase();
        let mentions = |parts: &[&str]| parts.iter().any(|part| message.contains(part));

        match error.status {
            Some(401 | 403) => Self::Key,
            Some(400) if mentions(&["api key", "api_key"]) => Self::Key,
            Some(413) => Self::TooLong,
            _ if mentions(&[
                "too long",
                "context length",
                "context window",
                "maximum number of tokens",
            ]) =>
            {
                Self::TooLong
            }
            Some(400 | 404) if mentions(&["support tool", "tool use", "tool calling", "function calling"]) => {
                Self::Tools
            }
            Some(400 | 404) if message.contains("model") => Self::Model,
            Some(404 | 405) => Self::Address,
            None => Self::Address,
            Some(_) => Self::Other(error.message.chars().take(300).collect()),
        }
    }
}

impl From<&Error> for Refusal {
    fn from(error: &Error) -> Self {
        if error.is::<InsufficientCredits>() {
            return Self::Credits;
        }
        if error.is::<RateLimited>() || error.is::<Overloaded>() {
            return Self::Busy;
        }
        if error.is::<InvalidOutput>() {
            return Self::Unreadable;
        }

        match error.downcast_ref::<ProviderError>() {
            Some(error) => Self::of(error),
            None if is_connection_error(error) => Self::Address,
            None => Self::Other(error.to_string()),
        }
    }
}

/// The model to begin with, for a provider whose models are known.
pub fn default_model(provider: AiProvider) -> Option<String> {
    match provider {
        AiProvider::Anthropic => Some(CLAUDE_MODEL.to_owned()),
        AiProvider::Gemini => Some(Gemini::default().default_model),
        AiProvider::OpenAiCompatible => None,
    }
}

/// The time that a request may take is too short for an AI, which can think for minutes without
/// writing anything.
pub fn wait_for_thinking(request: PendingRequest) -> PendingRequest {
    let is_question = request.url().is_ok_and(|url| {
        ["/messages", "/interactions", "/chat/completions"]
            .iter()
            .any(|path| url.path().ends_with(path))
    });

    if is_question {
        request.timeout(THINKING_MINUTES.minutes())
    } else {
        request
    }
}

fn is_status(error: &Error, status: u16) -> bool {
    error
        .downcast_ref::<ProviderError>()
        .is_some_and(|error| error.status == Some(status))
}

fn is_connection_error(error: &Error) -> bool {
    error.chain().any(|cause| cause.is::<client::Error>())
}
