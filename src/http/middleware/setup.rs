use laravel::http::{Next, middleware};
use laravel::prelude::*;

use crate::http::handlers::setup;
use crate::models::User;

/// Sends every visit to setup until the first account exists, then hides that page.
#[middleware]
pub async fn require_setup(request: Request, next: Next) -> laravel::Result<Response> {
    let needs_setup = !User::query().exists().await?;
    let is_setup = request.path() == "/setup";

    if needs_setup && !is_setup {
        return Ok(redirect!(setup::create).into_response());
    }

    if !needs_setup && is_setup {
        laravel::abort!(404);
    }

    Ok(next.run(request).await)
}
