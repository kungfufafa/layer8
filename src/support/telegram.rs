//! Talks to Telegram's bots, which send messages for whoever has their token.

use laravel::http::client::{self, Error, Response};
use laravel::lang;
use laravel::prelude::*;
use serde::Deserialize;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// Where messages go, and through which bot.
#[derive(Clone, Debug)]
pub struct Chat {
    pub token: String,
    pub id: String,
    pub topic_id: Option<i64>,
    pub is_silent: bool,
}

/// A chat that a bot knows, because someone wrote there.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct KnownChat {
    pub id: i64,
    pub name: String,
    pub topic_id: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum TelegramError {
    #[error("the token isn't valid")]
    Token,
    /// The bot can't write there.
    #[error("the chat doesn't let the bot in: {0}")]
    Chat(String),
    #[error("the topic doesn't exist")]
    Topic,
    #[error("the message can't be read: {0}")]
    Markup(String),
    #[error("another program receives the messages of this bot")]
    Busy,
    #[error("Telegram refused: {0}")]
    Refused(String),
    #[error("Telegram couldn't be reached")]
    Unreachable,
}

#[derive(Deserialize)]
struct Answer<T> {
    result: Option<T>,
    #[serde(default)]
    description: String,
}

#[derive(Deserialize)]
struct ChatInfo {
    id: i64,
    title: Option<String>,
    first_name: Option<String>,
    username: Option<String>,
}

#[derive(Deserialize)]
struct Post {
    chat: ChatInfo,
    message_thread_id: Option<i64>,
    #[serde(default)]
    is_topic_message: bool,
}

#[derive(Deserialize)]
struct Update {
    message: Option<Post>,
    channel_post: Option<Post>,
    my_chat_member: Option<Post>,
}

impl Chat {
    /// Asks what the chat is called, which only works when the bot may write there.
    pub async fn name(&self) -> Result<String, TelegramError> {
        let chat: ChatInfo = call(&self.token, "getChat", json!({ "chat_id": self.id })).await?;

        Ok(chat.name())
    }

    /// Sends a message, with Telegram's kind of HTML in it if `is_html`.
    pub async fn send(&self, text: &str, is_html: bool) -> Result<(), TelegramError> {
        let mut message = json!({
            "chat_id": self.id,
            "text": text,
            "disable_notification": self.is_silent,
            "link_preview_options": { "is_disabled": true },
        });

        if is_html {
            message["parse_mode"] = json!("HTML");
        }

        if let Some(topic_id) = self.topic_id {
            message["message_thread_id"] = json!(topic_id);
        }

        call::<Value>(&self.token, "sendMessage", message).await?;

        Ok(())
    }
}

/// The chats where someone recently wrote to the bot, or added it, latest first.
pub async fn known_chats(token: &str) -> Result<Vec<KnownChat>, TelegramError> {
    let updates: Vec<Update> = call(token, "getUpdates", json!({})).await?;
    let mut chats: Vec<KnownChat> = Vec::new();
    let posts = updates
        .into_iter()
        .rev()
        .filter_map(|update| update.message.or(update.channel_post).or(update.my_chat_member));

    for post in posts {
        let chat = KnownChat {
            id: post.chat.id,
            name: post.chat.name(),
            topic_id: post.message_thread_id.filter(|_| post.is_topic_message),
        };

        if !chats.contains(&chat) {
            chats.push(chat);
        }
    }

    Ok(chats)
}

async fn call<T: DeserializeOwned>(token: &str, method: &str, input: Value) -> Result<T, TelegramError> {
    let response = client::post(format!("https://api.telegram.org/bot{token}/{method}"))
        .redact_url()
        .json(input)
        .timeout(15.seconds())
        .retry(3, 2.seconds())
        .retry_when(|error, _| is_temporary(error))
        .total_timeout(40.seconds())
        .await;
    let response = match response {
        Ok(response) => response,
        Err(Error::Status(response)) => *response,
        Err(error) => {
            tracing::warn!(%error, "Telegram couldn't be reached");

            return Err(TelegramError::Unreachable);
        }
    };

    read(&response)
}

fn read<T: DeserializeOwned>(response: &Response) -> Result<T, TelegramError> {
    let status = response.status().as_u16();
    let Ok(answer) = response.json::<Answer<T>>() else {
        return Err(TelegramError::Unreachable);
    };

    if let Some(result) = answer.result {
        return Ok(result);
    }

    let reason = answer
        .description
        .trim_start_matches("Bad Request: ")
        .trim_start_matches("Forbidden: ")
        .to_owned();

    Err(match status {
        // It doesn't recognize a token that was cut off as one at all...
        401 | 404 => TelegramError::Token,
        403 => TelegramError::Chat(reason),
        409 => TelegramError::Busy,
        _ if reason.contains("parse entities") => TelegramError::Markup(reason),
        _ if reason.contains("message thread") => TelegramError::Topic,
        _ if reason.contains("chat") || reason.contains("peer_id") => TelegramError::Chat(reason),
        429 | 500.. => TelegramError::Unreachable,
        _ => TelegramError::Refused(reason),
    })
}

fn is_temporary(error: &Error) -> bool {
    match error {
        Error::Connection(_) => true,
        Error::Status(response) => response.status() == 429 || response.server_error(),
        _ => false,
    }
}

impl ChatInfo {
    fn name(&self) -> String {
        [&self.title, &self.first_name, &self.username]
            .into_iter()
            .flatten()
            .next()
            .cloned()
            .unwrap_or_else(|| self.id.to_string())
    }
}

impl TelegramError {
    /// Says what to do about it.
    pub fn explain(&self) -> String {
        match self {
            Self::Token => lang::get!("Telegram doesn't know this token. Copy it again from @BotFather."),
            Self::Chat(_) => lang::get!(
                "The bot can't write there yet. Open the bot in Telegram and press Start, or add it to the group first."
            ),
            Self::Topic => lang::get!("This topic doesn't exist in that group."),
            Self::Markup(reason) => lang::get!("Telegram can't read this message: :reason", reason = reason),
            Self::Busy => {
                lang::get!("Another program already receives the messages of this bot. Enter the chat ID yourself.")
            }
            Self::Refused(reason) => lang::get!("Telegram refused: :reason", reason = reason),
            Self::Unreachable => lang::get!("Telegram couldn't be reached. Try again later."),
        }
    }
}
