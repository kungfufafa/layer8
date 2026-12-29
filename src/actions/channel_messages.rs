//! What each kind of channel sends for an alert: Telegram the message that people wrote, a webhook a documented
//! JSON body, and email one message for everything that is due at once.

use laravel::mail::{self, Message};
use laravel::prelude::*;
use laravel::{lang, task};
use serde_json::{Value, json};

use crate::models::{Alert, AlertKind, Destination, Mailbox, NotificationChannel, format_time};
use crate::support::smtp::Refusal;
use crate::support::telegram::{Chat, TelegramError};
use crate::support::webhook::Webhook;

/// The version of the body that a webhook gets, which changes only when a field changes its meaning or goes.
pub const WEBHOOK_VERSION: u32 = 1;

/// How long a mail server may take for one message.
const MAIL_TIMEOUT_SECONDS: i64 = 20;

/// Sends one alert, and says in Layer8's own words why it didn't arrive.
pub async fn send_one(
    channel: &NotificationChannel,
    destination: &Destination,
    delivery: &str,
    alert: &Alert,
) -> Result<(), String> {
    let timezone = &channel.timezone;

    match destination {
        Destination::Telegram(chat) => send_telegram(chat, channel.message(alert.kind), timezone, alert).await,
        Destination::Webhook(webhook) => {
            let event = json!(alert.kind).as_str().unwrap_or_default().to_owned();

            send_webhook(webhook, delivery, &event, alert, timezone).await
        }
        Destination::Email(mailbox) => send_email(mailbox, timezone, std::slice::from_ref(alert)).await,
    }
}

pub async fn send_telegram(chat: &Chat, template: &str, timezone: &str, alert: &Alert) -> Result<(), String> {
    let text = |is_html| alert.text(template, timezone, is_html);
    let (Ok(html), Ok(plain)) = (text(true), text(false)) else {
        return Err(lang::get!("The message can't be written in this time zone."));
    };

    match chat.send(&html, true).await {
        // A message that looks odd is better than none...
        Err(TelegramError::Markup(_)) => chat.send(&plain, false).await,
        result => result,
    }
    .map_err(|error| error.explain())
}

pub async fn send_webhook(
    webhook: &Webhook,
    delivery: &str,
    event: &str,
    alert: &Alert,
    timezone: &str,
) -> Result<(), String> {
    let body = webhook_body(delivery, event, alert, timezone);

    webhook
        .post(event, delivery, body.to_string())
        .await
        .map_err(|error| error.explain())
}

/// What a webhook gets, as `docs/notifikasi.md` describes it.
pub fn webhook_body(delivery: &str, event: &str, alert: &Alert, timezone: &str) -> Value {
    json!({
        "version": WEBHOOK_VERSION,
        "id": delivery,
        "event": event,
        "title": alert.name,
        "reason": alert.reason,
        "text": words(alert, timezone),
        "items": alert.items,
        "place": alert.place,
        "since": alert.since,
        "until": alert.until,
        "link": laravel::url::to(&alert.link).to_string(),
    })
}

/// Sends every alert in one email, so that several problems at once make one message.
pub async fn send_email(mailbox: &Mailbox, timezone: &str, alerts: &[Alert]) -> Result<(), String> {
    if laravel::config().mail.default == "log" {
        return Err(lang::get!(
            "Layer8 can't send email yet. Set MAIL_MAILER and the other MAIL_ settings in .env, then start Layer8 again."
        ));
    }

    let subject = match alerts {
        [alert] => lang::get!("Layer8: :name", name = alert.name),
        _ => lang::get!("Layer8: :count alerts", count = alerts.len()),
    };
    let body = alerts
        .iter()
        .map(|alert| words(alert, timezone))
        .collect::<Vec<_>>()
        .join("\n\n――――――――\n\n");
    let message = Message::new().subject(one_line(&subject)).text(body);
    let sending = mail::to(mailbox.addresses.clone()).send(message);

    match task::timeout(MAIL_TIMEOUT_SECONDS.seconds(), sending).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(error)) => Err(explain_mail(&error)),
        Err(_) => Err(lang::get!(
            "The mail server didn't answer within :seconds seconds.",
            seconds = MAIL_TIMEOUT_SECONDS
        )),
    }
}

/// An alert in plain words, for email and the `text` of a webhook, which don't use the messages of Telegram.
pub fn words(alert: &Alert, timezone: &str) -> String {
    let time = |at: laravel::time::Timestamp| at.in_tz(timezone).map(|at| format_time(&at)).unwrap_or_default();
    let headline = match alert.kind {
        AlertKind::Down => lang::get!(":name is down.", name = alert.name),
        AlertKind::Up => match alert.duration() {
            duration if duration.is_empty() => lang::get!(":name is up again.", name = alert.name),
            duration => lang::get!(
                ":name is up again after :duration.",
                name = alert.name,
                duration = duration
            ),
        },
        AlertKind::Certificate | AlertKind::Problem => alert.name.clone(),
    };
    let since = match (alert.kind, alert.since) {
        (AlertKind::Down, Some(since)) => lang::get!("Since :time.", time = time(since)),
        _ => String::new(),
    };
    let place = match &alert.place {
        Some(place) if alert.kind != AlertKind::Problem => lang::get!("On :place.", place = place),
        _ => String::new(),
    };

    [
        headline,
        alert.reason.clone(),
        [since, place].join(" ").trim().to_owned(),
        alert.list(),
        alert.operational_links_text(),
        laravel::url::to(&alert.link).to_string(),
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join("\n\n")
}

/// A subject can't hold a line break, so that no name can add a header of its own.
fn one_line(text: &str) -> String {
    let line: String = text
        .chars()
        .map(|character| if character.is_control() { ' ' } else { character })
        .collect();

    line.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(200)
        .collect()
}

/// Says why an email didn't go out without repeating what the mail server answered.
fn explain_mail(error: &laravel::Error) -> String {
    if let Some(refusal) = error.downcast_ref::<Refusal>() {
        return lang::get!(
            "The mail server refused the email at :command (code :code). Check the addresses and the MAIL_ settings.",
            command = refusal.command,
            code = refusal.code.map_or_else(|| "?".to_owned(), |code| code.to_string())
        );
    }

    if error.downcast_ref::<std::io::Error>().is_some() {
        return lang::get!("The mail server couldn't be reached. Check MAIL_HOST and MAIL_PORT.");
    }

    lang::get!("The email couldn't be sent. Check the MAIL_ settings.")
}
