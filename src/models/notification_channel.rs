use laravel::crypt;
use laravel::model::model;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::models::AlertKind;
use crate::support::telegram::Chat;
use crate::support::webhook::Webhook;

/// Where people are told when something goes down, and in which words: a Telegram chat, a webhook, or email.
#[model]
pub struct NotificationChannel {
    pub id: u64,
    pub name: String,
    #[default]
    pub kind: ChannelKind,
    /// The token of a Telegram bot. Encrypted, and only decrypted when it's used.
    #[serde(skip)]
    pub token: String,
    pub chat_id: String,
    /// Where messages go, in words: the name of the chat, the address of a webhook without its path, or the
    /// email addresses.
    pub chat_name: String,
    /// The topic within a group.
    pub topic_id: Option<i64>,
    #[default]
    pub is_silent: bool,
    #[default]
    pub is_paused: bool,
    /// For the times in messages.
    pub timezone: String,
    pub down_message: String,
    pub up_message: String,
    pub certificate_message: String,
    pub problem_message: String,
    /// What a webhook or an email channel needs, encrypted as a whole, because the address of a webhook often
    /// holds a key and its secret signs what Layer8 sends.
    #[serde(skip)]
    pub settings: Option<String>,
    pub sent_at: Option<Timestamp>,
    /// Why the latest message didn't arrive.
    pub failure: Option<String>,
    pub failed_at: Option<Timestamp>,
    /// The first of the failures since something last arrived.
    pub failing_since: Option<Timestamp>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    #[default]
    Telegram,
    Webhook,
    Email,
}

/// Where a channel sends to, with what it takes to get there.
pub enum Destination {
    Telegram(Chat),
    Webhook(Webhook),
    Email(Mailbox),
}

/// The addresses that an email channel writes to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mailbox {
    pub addresses: Vec<String>,
}

impl NotificationChannel {
    pub fn message(&self, kind: AlertKind) -> &str {
        match kind {
            AlertKind::Down => &self.down_message,
            AlertKind::Up => &self.up_message,
            AlertKind::Certificate => &self.certificate_message,
            AlertKind::Problem => &self.problem_message,
        }
    }

    pub fn destination(&self) -> laravel::Result<Destination> {
        Ok(match self.kind {
            ChannelKind::Telegram => Destination::Telegram(self.chat()?),
            ChannelKind::Webhook => Destination::Webhook(self.read_settings()?),
            ChannelKind::Email => Destination::Email(self.read_settings()?),
        })
    }

    pub fn chat(&self) -> laravel::Result<Chat> {
        Ok(Chat {
            token: crypt::decrypt_string(&self.token)?,
            id: self.chat_id.clone(),
            topic_id: self.topic_id,
            is_silent: self.is_silent,
        })
    }

    pub fn read_settings<T: DeserializeOwned>(&self) -> laravel::Result<T> {
        let settings = self
            .settings
            .as_deref()
            .ok_or_else(|| laravel::Error::msg("the channel has no settings"))?;

        Ok(serde_json::from_str(&crypt::decrypt_string(settings)?)?)
    }
}
