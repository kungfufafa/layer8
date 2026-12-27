use laravel::lang;
use laravel::model::update;
use laravel::prelude::*;

use crate::http::handlers::notification_channels::forget_waiting;
use crate::http::inventory::toast;
use crate::models::NotificationChannel;

pub async fn store(mut notification_channel: NotificationChannel) -> laravel::Result<Redirect> {
    update!(notification_channel { is_paused: true }).await?;
    forget_waiting(notification_channel.id).await?;

    toast(&lang::get!(":name was paused.", name = notification_channel.name))
}

pub async fn destroy(mut notification_channel: NotificationChannel) -> laravel::Result<Redirect> {
    update!(notification_channel { is_paused: false }).await?;

    toast(&lang::get!(":name was resumed.", name = notification_channel.name))
}
