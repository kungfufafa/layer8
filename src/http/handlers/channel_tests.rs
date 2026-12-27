use laravel::lang;
use laravel::prelude::*;
use laravel::validation::invalid;

use crate::actions::{record_success, send_email, send_telegram, send_webhook};
use crate::http::handlers::notification_channels::Elsewhere;
use crate::http::inventory::toast;
use crate::models::{Alert, AlertKind, ChannelKind, NotificationChannel};
use crate::rules::KnownTimezone;

/// A channel to try out: a saved one as it is, or what a form holds before it's saved, with what it leaves out
/// taken from the saved channel.
#[laravel::input]
#[validate(authenticated)]
pub struct TestInput {
    #[validate(exists(NotificationChannel::id))]
    notification_channel_id: Option<u64>,
    /// Left out to try the saved channel as it is.
    kind: Option<ChannelKind>,
    #[validate(max_length(64), KnownTimezone)]
    timezone: Option<String>,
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

/// Sends an example of a problem, which says that it's only a test. A saved channel that takes it works again.
pub async fn store(Valid(input): Valid<TestInput>) -> laravel::Result<Redirect> {
    let channel = match input.notification_channel_id {
        Some(id) => Some(NotificationChannel::find_or_fail(id).await?),
        None => None,
    };
    let Some(kind) = input.kind.or(channel.as_ref().map(|channel| channel.kind)) else {
        invalid!(test => lang::get!("Choose a channel to try."));
    };
    let timezone = input
        .timezone
        .clone()
        .or_else(|| channel.as_ref().map(|channel| channel.timezone.clone()))
        .unwrap_or_else(|| "UTC".to_owned());
    let elsewhere = Elsewhere {
        url: input.url.as_deref(),
        secret: input.secret.as_deref(),
        remove_secret: input.remove_secret,
        addresses: input.addresses.as_deref(),
    };
    let mut alert = Alert::example(AlertKind::Problem);
    alert.reason = lang::get!("This is only a test.");

    let outcome = match (kind, &channel) {
        (ChannelKind::Telegram, Some(channel)) => {
            send_telegram(&channel.chat()?, &channel.problem_message, &timezone, &alert).await
        }
        (ChannelKind::Telegram, None) => invalid!(test => lang::get!("Choose a channel to try.")),
        (ChannelKind::Webhook, _) => {
            send_webhook(&elsewhere.webhook(channel.as_ref())?, "test", "test", &alert, &timezone).await
        }
        (ChannelKind::Email, _) => send_email(&elsewhere.mailbox(channel.as_ref())?, &timezone, &[alert]).await,
    };

    if let Err(reason) = outcome {
        invalid!(test => reason);
    }

    if let Some(channel) = channel.filter(|_| input.kind.is_none()) {
        record_success(channel.id).await?;
    }

    toast(&lang::get!("The message was sent."))
}
