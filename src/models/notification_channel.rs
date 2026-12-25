use laravel::crypt;
use laravel::model::model;
use laravel::time::Timestamp;

use crate::models::AlertKind;
use crate::support::telegram::Chat;

/// A Telegram chat that is told when something goes down, and in which words.
#[model]
pub struct NotificationChannel {
    pub id: u64,
    pub name: String,
    /// The token of the bot. Encrypted, and only decrypted when it's used.
    #[serde(skip)]
    pub token: String,
    pub chat_id: String,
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
    pub sent_at: Option<Timestamp>,
    /// Why the latest message didn't arrive.
    pub failure: Option<String>,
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

    pub fn chat(&self) -> laravel::Result<Chat> {
        Ok(Chat {
            token: crypt::decrypt_string(&self.token)?,
            id: self.chat_id.clone(),
            topic_id: self.topic_id,
            is_silent: self.is_silent,
        })
    }
}
