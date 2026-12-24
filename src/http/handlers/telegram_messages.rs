use laravel::lang;
use laravel::prelude::*;

use crate::http::handlers::notification_channels::{reject, token_of};
use crate::http::inventory::toast;
use crate::models::{Alert, AlertKind, NotificationChannel};
use crate::rules::KnownTimezone;
use crate::support::telegram::Chat;

#[laravel::input]
#[validate(authenticated)]
pub struct MessageInput {
    kind: AlertKind,
    #[validate(max_length(2000), label = "message")]
    message: String,
    #[validate(max_length(200), regex(r"\A\d+:[A-Za-z0-9_-]+\z"), label = "token")]
    token: Option<String>,
    /// The channel whose token is used if none was entered.
    #[validate(exists(NotificationChannel::id))]
    notification_channel_id: Option<u64>,
    #[validate(max_length(100), regex(r"\A(-?\d+|@\w+)\z"), label = "chat ID")]
    chat_id: String,
    #[validate(min_value(1), label = "topic")]
    topic_id: Option<i64>,
    is_silent: bool,
    #[validate(max_length(64), KnownTimezone)]
    timezone: String,
}

/// Sends an example of a message, which doesn't have to be saved yet.
pub async fn store(Valid(input): Valid<MessageInput>) -> laravel::Result<Redirect> {
    let chat = Chat {
        token: token_of(input.token.as_deref(), input.notification_channel_id).await?,
        id: input.chat_id,
        topic_id: input.topic_id,
        is_silent: input.is_silent,
    };
    let example = Alert::example(input.kind).text(&input.message, &input.timezone, true)?;
    let text = format!("{}\n\n{example}", lang::get!("This is only a test."));

    chat.send(&text, true).await.or_else(reject)?;

    toast(&lang::get!("The message was sent."))
}
