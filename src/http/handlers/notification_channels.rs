pub mod pause;

use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::validation::{DatabaseRules, Rule, Rules, invalid};
use laravel::{crypt, lang};

use crate::http::inventory::toast;
use crate::models::NotificationChannel;
use crate::rules::KnownTimezone;
use crate::support::telegram::{Chat, TelegramError};

/// Where messages go, and what they say.
#[laravel::input]
#[validate(authenticated, rules = Self::rules)]
pub struct ChannelInput {
    #[validate(max_length(100), label = "name")]
    name: String,
    /// Left out to keep the current one.
    #[validate(max_length(200), regex(r"\A\d+:[A-Za-z0-9_-]+\z"), label = "token")]
    token: Option<String>,
    #[validate(max_length(100), regex(r"\A(-?\d+|@\w+)\z"), label = "chat ID")]
    chat_id: String,
    #[validate(min_value(1), label = "topic")]
    topic_id: Option<i64>,
    is_silent: bool,
    #[validate(max_length(64), KnownTimezone)]
    timezone: String,
    #[validate(max_length(2000), label = "message")]
    down_message: String,
    #[validate(max_length(2000), label = "message")]
    up_message: String,
    #[validate(max_length(2000), label = "message")]
    certificate_message: String,
    #[validate(max_length(2000), label = "message")]
    problem_message: String,
}

pub async fn store(Valid(input): Valid<ChannelInput>) -> laravel::Result<Redirect> {
    let chat = input.chat(None).await?;
    let chat_name = chat.name().await.or_else(reject)?;
    let channel = create!(NotificationChannel {
        name: &input.name,
        token: crypt::encrypt_string(&chat.token)?,
        chat_id: &input.chat_id,
        chat_name,
        topic_id: input.topic_id,
        is_silent: input.is_silent,
        timezone: &input.timezone,
        down_message: &input.down_message,
        up_message: &input.up_message,
        certificate_message: &input.certificate_message,
        problem_message: &input.problem_message,
    })
    .await?;

    toast(&lang::get!(":name was added.", name = channel.name))
}

pub async fn update(
    mut notification_channel: NotificationChannel,
    Valid(input): Valid<ChannelInput>,
) -> laravel::Result<Redirect> {
    let chat = input.chat(Some(notification_channel.id)).await?;
    let is_elsewhere = input.token.is_some()
        || input.chat_id != notification_channel.chat_id
        || input.topic_id != notification_channel.topic_id;

    if is_elsewhere {
        update!(notification_channel {
            token: crypt::encrypt_string(&chat.token)?,
            chat_id: &input.chat_id,
            chat_name: chat.name().await.or_else(reject)?,
            topic_id: input.topic_id,
            failure: None,
        })
        .await?;
    }

    update!(notification_channel {
        name: &input.name,
        is_silent: input.is_silent,
        timezone: &input.timezone,
        down_message: &input.down_message,
        up_message: &input.up_message,
        certificate_message: &input.certificate_message,
        problem_message: &input.problem_message,
    })
    .await?;

    toast(&lang::get!(":name was updated.", name = notification_channel.name))
}

pub async fn destroy(notification_channel: NotificationChannel) -> laravel::Result<Redirect> {
    let name = notification_channel.name.clone();
    notification_channel.delete().await?;

    toast(&lang::get!(":name was removed.", name = name))
}

impl ChannelInput {
    async fn rules(&self, request: &Request, rules: Rules) -> laravel::Result<Rules> {
        let unique = Rule::unique(NotificationChannel::name);

        Ok(if request.route_is(update) {
            rules.field(
                "name",
                [unique.ignore_route::<NotificationChannel>("notification_channel")],
            )
        } else {
            rules.field("name", [unique]).field("token", [Rule::required()])
        })
    }

    async fn chat(&self, channel_id: Option<u64>) -> laravel::Result<Chat> {
        Ok(Chat {
            token: token_of(self.token.as_deref(), channel_id).await?,
            id: self.chat_id.clone(),
            topic_id: self.topic_id,
            is_silent: self.is_silent,
        })
    }
}

/// The token that was entered, or the one that a channel has already.
pub(super) async fn token_of(token: Option<&str>, channel_id: Option<u64>) -> laravel::Result<String> {
    match (token, channel_id) {
        (Some(token), _) => Ok(token.to_owned()),
        (None, Some(id)) => Ok(NotificationChannel::find_or_fail(id).await?.chat()?.token),
        (None, None) => {
            invalid!(token => lang::get!("The :attribute field is required.", attribute = lang::get!("token")))
        }
    }
}

/// Shows what's wrong at the field that it's about.
pub(super) fn reject<T>(error: TelegramError) -> laravel::Result<T> {
    let field = match error {
        TelegramError::Topic => "topic_id",
        TelegramError::Chat(_) | TelegramError::Busy => "chat_id",
        TelegramError::Markup(_) | TelegramError::Refused(_) => "message",
        TelegramError::Token | TelegramError::Unreachable => "token",
    };

    invalid!(field.to_string() => error.explain())
}
