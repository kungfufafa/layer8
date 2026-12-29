use laravel::lang;
use laravel::model::update;
use laravel::prelude::*;

use crate::actions::send_soon;
use crate::http::inventory::toast;
use crate::models::{Change, ChangeAction, NotificationChannel};

/// Nothing goes out while it's paused, and what is still true when it's resumed goes out then. What a process is
/// sending at this moment may still arrive.
pub async fn store(mut notification_channel: NotificationChannel) -> laravel::Result<Redirect> {
    update!(notification_channel { is_paused: true }).await?;
    let summary = lang::get!("The alert channel :name was paused.", name = notification_channel.name);
    Change::record_about(&notification_channel, ChangeAction::Update, summary).await?;

    toast(&lang::get!(":name was paused.", name = notification_channel.name))
}

pub async fn destroy(mut notification_channel: NotificationChannel) -> laravel::Result<Redirect> {
    update!(notification_channel { is_paused: false }).await?;
    send_soon(notification_channel.clone()).await?;
    let summary = lang::get!("The alert channel :name was resumed.", name = notification_channel.name);
    Change::record_about(&notification_channel, ChangeAction::Update, summary).await?;

    toast(&lang::get!(":name was resumed.", name = notification_channel.name))
}
