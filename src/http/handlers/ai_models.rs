use laravel::prelude::*;

use crate::ai::AiModel;
use crate::http::handlers::ai_connections::{access_to, reject};
use crate::models::{AiConnection, AiProvider};

#[laravel::input]
#[validate(authenticated)]
pub struct AiServiceInput {
    provider: AiProvider,
    #[validate(max_length(255), label = "address")]
    base_url: Option<String>,
    #[validate(max_length(1000), label = "API key")]
    api_key: Option<String>,
    /// The connection whose key is used if none was entered.
    #[validate(exists(AiConnection::id))]
    ai_connection_id: Option<u64>,
}

/// Lists the models that a key can use, so that nobody has to look up a name.
pub async fn store(Valid(input): Valid<AiServiceInput>) -> laravel::Result<Json<Vec<AiModel>>> {
    let current = match input.ai_connection_id {
        Some(id) => Some(AiConnection::find_or_fail(id).await?),
        None => None,
    };
    let access = access_to(
        input.provider,
        input.base_url.as_deref(),
        "",
        input.api_key.as_deref(),
        current.as_ref(),
    )?;

    Ok(Json(access.models().await.or_else(reject)?))
}
