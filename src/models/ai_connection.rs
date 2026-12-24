use laravel::crypt;
use laravel::model::model;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::ai::AiAccess;

/// An AI service that the inventory may be sent to.
#[model]
pub struct AiConnection {
    pub id: u64,
    pub name: String,
    pub provider: AiProvider,
    /// Where a service that speaks the language of OpenAI listens.
    pub base_url: Option<String>,
    pub model: String,
    /// Encrypted, and only decrypted when it's used. A service on the own network may need none.
    #[serde(skip)]
    pub api_key: Option<String>,
    #[default]
    pub runs_weekly: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum AiProvider {
    Anthropic,
    Gemini,
    #[serde(rename = "openai_compatible")]
    OpenAiCompatible,
}

impl AiConnection {
    pub fn access(&self) -> laravel::Result<AiAccess> {
        Ok(AiAccess {
            provider: self.provider,
            base_url: self.base_url.clone(),
            model: self.model.clone(),
            api_key: self.api_key.as_deref().map(crypt::decrypt_string).transpose()?,
        })
    }
}
