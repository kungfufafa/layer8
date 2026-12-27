pub mod pause;

use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::validation::{DatabaseRules, Rule, Rules, invalid};
use laravel::{crypt, lang};

use crate::actions::try_again_now;
use crate::http::inventory::toast;
use crate::models::{Change, ChangeAction, ChannelKind, Mailbox, NotificationChannel};
use crate::rules::KnownTimezone;
use crate::support::telegram::{Chat, TelegramError};
use crate::support::webhook::{self, Webhook};

/// Where messages go, and what they say. Which fields count depends on the kind of channel.
#[laravel::input]
#[validate(authenticated, rules = Self::rules)]
pub struct ChannelInput {
    #[validate(max_length(100), label = "name")]
    name: String,
    /// Can't change once the channel is there.
    #[serde(default)]
    kind: ChannelKind,
    #[validate(max_length(64), KnownTimezone)]
    timezone: String,
    /// Left out to keep the current one.
    #[validate(max_length(200), regex(r"\A\d+:[A-Za-z0-9_-]+\z"), label = "token")]
    token: Option<String>,
    #[validate(max_length(100), regex(r"\A(-?\d+|@\w+)\z"), label = "chat ID")]
    chat_id: Option<String>,
    #[validate(min_value(1), label = "topic")]
    topic_id: Option<i64>,
    #[serde(default)]
    is_silent: bool,
    #[validate(max_length(2000), label = "message")]
    down_message: Option<String>,
    #[validate(max_length(2000), label = "message")]
    up_message: Option<String>,
    #[validate(max_length(2000), label = "message")]
    certificate_message: Option<String>,
    #[validate(max_length(2000), label = "message")]
    problem_message: Option<String>,
    #[validate(max_length(2000), label = "address")]
    url: Option<String>,
    #[validate(max_length(200), label = "secret")]
    secret: Option<String>,
    #[serde(default)]
    remove_secret: bool,
    #[validate(
        max_items(10),
        distinct.message("Write each email address only once."),
        each(
            email.message("Address :position isn't an email address."),
            max_length(254).message("An email address has at most :max characters."),
            regex(r"\A[^\s,;<>]+\z").message("Address :position isn't an email address."),
        ),
        label = "addresses"
    )]
    addresses: Option<Vec<String>>,
}

/// Where a webhook or an email channel sends to, as a form gave it. What is left out stays as the channel has
/// it, because its address and secret are never shown again.
pub(super) struct Elsewhere<'a> {
    pub url: Option<&'a str>,
    pub secret: Option<&'a str>,
    pub remove_secret: bool,
    pub addresses: Option<&'a [String]>,
}

pub async fn store(Valid(input): Valid<ChannelInput>) -> laravel::Result<Redirect> {
    let channel = match input.kind {
        ChannelKind::Telegram => {
            let chat = input.chat(None).await?;
            let chat_name = chat.name().await.or_else(reject)?;

            create!(NotificationChannel {
                name: &input.name,
                token: crypt::encrypt_string(&chat.token)?,
                chat_id: &chat.id,
                chat_name,
                topic_id: input.topic_id,
                is_silent: input.is_silent,
                timezone: &input.timezone,
                down_message: input.down_message.as_deref().unwrap_or_default(),
                up_message: input.up_message.as_deref().unwrap_or_default(),
                certificate_message: input.certificate_message.as_deref().unwrap_or_default(),
                problem_message: input.problem_message.as_deref().unwrap_or_default(),
            })
            .await?
        }
        kind => {
            let (chat_name, settings) = input.elsewhere().settings(kind, None)?;

            create!(NotificationChannel {
                name: &input.name,
                kind,
                token: crypt::encrypt_string("")?,
                chat_id: "",
                chat_name,
                timezone: &input.timezone,
                down_message: "",
                up_message: "",
                certificate_message: "",
                problem_message: "",
                settings: crypt::encrypt_string(&settings)?,
            })
            .await?
        }
    };

    let summary = lang::get!("The alert channel :name was added.", name = channel.name);
    Change::record_about(&channel, ChangeAction::Create, summary).await?;

    toast(&lang::get!(":name was added.", name = channel.name))
}

pub async fn update(
    mut notification_channel: NotificationChannel,
    Valid(input): Valid<ChannelInput>,
) -> laravel::Result<Redirect> {
    if notification_channel.kind != ChannelKind::Telegram {
        let (chat_name, settings) = input
            .elsewhere()
            .settings(notification_channel.kind, Some(&notification_channel))?;

        update!(notification_channel {
            name: &input.name,
            timezone: &input.timezone,
            chat_name,
            settings: crypt::encrypt_string(&settings)?,
            failure: None,
            failed_at: None,
            failing_since: None,
        })
        .await?;
        try_again_now(notification_channel.id).await?;
        record_update(&notification_channel).await?;

        return toast(&lang::get!(":name was updated.", name = notification_channel.name));
    }

    let chat = input.chat(Some(notification_channel.id)).await?;
    let is_elsewhere = input.token.is_some()
        || chat.id != notification_channel.chat_id
        || input.topic_id != notification_channel.topic_id;

    if is_elsewhere {
        update!(notification_channel {
            token: crypt::encrypt_string(&chat.token)?,
            chat_id: &chat.id,
            chat_name: chat.name().await.or_else(reject)?,
            topic_id: input.topic_id,
            failure: None,
            failed_at: None,
            failing_since: None,
        })
        .await?;
        try_again_now(notification_channel.id).await?;
    }

    update!(notification_channel {
        name: &input.name,
        is_silent: input.is_silent,
        timezone: &input.timezone,
        down_message: input.down_message.as_deref().unwrap_or_default(),
        up_message: input.up_message.as_deref().unwrap_or_default(),
        certificate_message: input.certificate_message.as_deref().unwrap_or_default(),
        problem_message: input.problem_message.as_deref().unwrap_or_default(),
    })
    .await?;
    record_update(&notification_channel).await?;

    toast(&lang::get!(":name was updated.", name = notification_channel.name))
}

async fn record_update(channel: &NotificationChannel) -> laravel::Result<()> {
    let summary = lang::get!("The alert channel :name was changed.", name = channel.name);
    Change::record_about(channel, ChangeAction::Update, summary).await?;

    Ok(())
}

pub async fn destroy(notification_channel: NotificationChannel) -> laravel::Result<Redirect> {
    let name = notification_channel.name.clone();
    let summary = lang::get!("The alert channel :name was removed.", name = name);
    Change::record_about(&notification_channel, ChangeAction::Delete, summary).await?;
    notification_channel.delete().await?;

    toast(&lang::get!(":name was removed.", name = name))
}

impl ChannelInput {
    async fn rules(&self, request: &Request, rules: Rules) -> laravel::Result<Rules> {
        let unique = Rule::unique(NotificationChannel::name);
        let is_new = !request.route_is(update);
        let rules = match is_new {
            true => rules.field("name", [unique]),
            false => rules.field(
                "name",
                [unique.ignore_route::<NotificationChannel>("notification_channel")],
            ),
        };
        let kind = match is_new {
            true => self.kind,
            false => request.model::<NotificationChannel>("notification_channel").await?.kind,
        };

        Ok(match kind {
            ChannelKind::Telegram => {
                let rules = rules.field("chat_id", [Rule::required()]);
                let rules = ["down_message", "up_message", "certificate_message", "problem_message"]
                    .into_iter()
                    .fold(rules, |rules, field| rules.field(field, [Rule::required()]));

                match is_new {
                    true => rules.field("token", [Rule::required()]),
                    false => rules,
                }
            }
            ChannelKind::Webhook if is_new => rules.field("url", [Rule::required()]),
            ChannelKind::Webhook => rules,
            ChannelKind::Email => rules.field("addresses", [Rule::required()]),
        })
    }

    fn elsewhere(&self) -> Elsewhere<'_> {
        Elsewhere {
            url: self.url.as_deref(),
            secret: self.secret.as_deref(),
            remove_secret: self.remove_secret,
            addresses: self.addresses.as_deref(),
        }
    }

    async fn chat(&self, channel_id: Option<u64>) -> laravel::Result<Chat> {
        Ok(Chat {
            token: token_of(self.token.as_deref(), channel_id).await?,
            id: self.chat_id.clone().unwrap_or_default(),
            topic_id: self.topic_id,
            is_silent: self.is_silent,
        })
    }
}

impl Elsewhere<'_> {
    /// What a channel of this kind keeps, as JSON, with where it sends to in words.
    pub(super) fn settings(
        &self,
        kind: ChannelKind,
        channel: Option<&NotificationChannel>,
    ) -> laravel::Result<(String, String)> {
        match kind {
            ChannelKind::Email => {
                let mailbox = self.mailbox(channel)?;

                Ok((mailbox.addresses.join(", "), serde_json::to_string(&mailbox)?))
            }
            _ => {
                let webhook = self.webhook(channel)?;
                let shown = webhook::parse(&webhook.url)
                    .map(|url| webhook::shown(&url))
                    .unwrap_or_default();

                Ok((shown, serde_json::to_string(&webhook)?))
            }
        }
    }

    /// The address and secret that were entered, or those that the channel has already. Settings that this
    /// APP_KEY can't read are entered again as a whole.
    pub(super) fn webhook(&self, channel: Option<&NotificationChannel>) -> laravel::Result<Webhook> {
        let channel = channel.filter(|channel| channel.kind == ChannelKind::Webhook);
        let kept: Option<Webhook> = channel.and_then(|channel| channel.read_settings().ok());
        let is_unreadable = channel.is_some() && kept.is_none();
        let url = match (self.url.map(str::trim).filter(|url| !url.is_empty()), &kept) {
            (Some(url), _) => url.to_owned(),
            (None, Some(kept)) => kept.url.clone(),
            (None, None) if is_unreadable => {
                invalid!(url => lang::get!("Its settings can't be read with this APP_KEY. Enter them again."))
            }
            (None, None) => {
                invalid!(url => lang::get!("The :attribute field is required.", attribute = lang::get!("address")))
            }
        };

        if webhook::parse(&url).is_none() {
            invalid!(url => lang::get!("Enter an address that starts with http:// or https://."));
        }

        let secret = match self.secret.map(str::trim).filter(|secret| !secret.is_empty()) {
            _ if self.remove_secret => None,
            Some(secret) => Some(secret.to_owned()),
            None if is_unreadable => invalid!(secret => lang::get!(
                "The secret can't be read with this APP_KEY. Enter it again, or send without a signature."
            )),
            None => kept.and_then(|kept| kept.secret),
        };

        Ok(Webhook { url, secret })
    }

    /// The addresses that were entered, or those that the channel has already, once Layer8 can send email.
    pub(super) fn mailbox(&self, channel: Option<&NotificationChannel>) -> laravel::Result<Mailbox> {
        if laravel::config().mail.default == "log" {
            invalid!(addresses => lang::get!(
                "Layer8 can't send email yet. Set MAIL_MAILER and the other MAIL_ settings in .env, then start Layer8 again."
            ));
        }

        let addresses: Vec<String> = match self.addresses {
            Some(addresses) => addresses.iter().map(|address| address.trim().to_lowercase()).collect(),
            None => channel
                .filter(|channel| channel.kind == ChannelKind::Email)
                .and_then(|channel| channel.read_settings::<Mailbox>().ok())
                .map(|mailbox| mailbox.addresses)
                .unwrap_or_default(),
        };

        if addresses.is_empty() {
            invalid!(addresses => lang::get!("The :attribute field is required.", attribute = lang::get!("addresses")));
        }

        Ok(Mailbox { addresses })
    }
}

/// The token that was entered, or the one that a channel has already.
pub(super) async fn token_of(token: Option<&str>, channel_id: Option<u64>) -> laravel::Result<String> {
    match (token, channel_id) {
        (Some(token), _) => Ok(token.to_owned()),
        (None, Some(id)) => match NotificationChannel::find_or_fail(id).await?.chat() {
            Ok(chat) => Ok(chat.token),
            Err(_) => invalid!(token => lang::get!("The token can't be read with this APP_KEY. Enter it again.")),
        },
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
