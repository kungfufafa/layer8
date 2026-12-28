//! How a script reads Layer8: with a token of its own in the `Authorization` header, only on the
//! routes that `WITH_A_TOKEN` lists, and never more than the token's owner may at that moment.

use laravel::auth::{Auth, RequestGuard};
use laravel::container::singleton;
use laravel::http::middleware::Throttle;
use laravel::http::{Method, Next, middleware};
use laravel::prelude::*;

use super::roles::WITH_A_TOKEN;
use crate::models::{ApiToken, User};

/// How many requests one token may make in a minute.
const PER_MINUTE: u32 = 120;

#[singleton]
pub struct ApiTokens;

impl RequestGuard for ApiTokens {
    type User = User;

    async fn user(&self, request: &mut Request) -> laravel::Result<Option<User>> {
        let token = match request.bearer_token() {
            Some(value) => ApiToken::opened_by(value).await?,
            None => None,
        };
        let Some(token) = token else {
            return Err(refused());
        };
        let Some(owner) = User::find(token.user_id).await? else {
            return Err(refused());
        };
        token.note_use().await?;
        request.extensions_mut().insert(token);

        Ok(Some(owner))
    }
}

/// Lets the token read what its owner may read now, a limited number of times a minute.
#[middleware]
pub async fn read_with_token(auth: Auth<User>, request: Request, next: Next) -> laravel::Result<Response> {
    let owner = auth.user().await?.ok_or_else(refused)?;
    let token = request.extension::<ApiToken>().cloned().ok_or_else(refused)?;
    let uri = request
        .current_route()
        .map(|route| route.uri().to_owned())
        .unwrap_or_default();
    let is_read = matches!(*request.method(), Method::GET | Method::HEAD);
    laravel::abort_unless(is_read && WITH_A_TOKEN.contains(&uri.as_str()), 403)?;

    token.clearance(&owner).await?.remember();

    Throttle::per_minute(PER_MINUTE)
        .bucket("api")
        .by(format!("api-token:{}", token.id))
        .handle(request, next)
        .await
}

/// One answer for a token that is missing, wrong, expired, or taken back, so that none tells which.
fn refused() -> laravel::Error {
    laravel::abort(401).with_header("WWW-Authenticate", "Bearer")
}
