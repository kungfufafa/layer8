use laravel::model::update;
use laravel::prelude::*;
use laravel::{db, lang};

use crate::actions::drop_waiting;
use crate::http::inventory::toast;
use crate::models::{Change, ChangeAction, NotificationChannel};

/// Nothing that waited goes out after it's resumed. What a process is sending at this moment may still arrive.
pub async fn store(mut notification_channel: NotificationChannel) -> laravel::Result<Redirect> {
    let id = notification_channel.id;
    db::transaction(async |_| {
        update!(notification_channel { is_paused: true }).await?;
        drop_waiting(id).await
    })
    .await?;
    let summary = lang::get!("The alert channel :name was paused.", name = notification_channel.name);
    Change::record_about(&notification_channel, ChangeAction::Update, summary).await?;

    toast(&lang::get!(":name was paused.", name = notification_channel.name))
}

pub async fn destroy(mut notification_channel: NotificationChannel) -> laravel::Result<Redirect> {
    update!(notification_channel { is_paused: false }).await?;
    let summary = lang::get!("The alert channel :name was resumed.", name = notification_channel.name);
    Change::record_about(&notification_channel, ChangeAction::Update, summary).await?;

    toast(&lang::get!(":name was resumed.", name = notification_channel.name))
}
