use laravel::prelude::*;

use crate::http::handlers::notification_channels::{reject, token_of};
use crate::models::NotificationChannel;
use crate::support::telegram::{KnownChat, known_chats};

#[laravel::input]
#[validate(authenticated)]
pub struct BotInput {
    #[validate(max_length(200), regex(r"\A\d+:[A-Za-z0-9_-]+\z"), label = "token")]
    token: Option<String>,
    /// The channel whose token is used if none was entered.
    #[validate(exists(NotificationChannel::id))]
    notification_channel_id: Option<u64>,
}

/// Lists the chats that a bot knows, so that nobody has to look up an ID.
pub async fn store(Valid(input): Valid<BotInput>) -> laravel::Result<Json<Vec<KnownChat>>> {
    let token = token_of(input.token.as_deref(), input.notification_channel_id).await?;

    Ok(Json(known_chats(&token).await.or_else(reject)?))
}
