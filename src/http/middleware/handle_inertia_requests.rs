use laravel::inertia::{self, Props, props};
use laravel::prelude::*;
use serde_json::json;

use super::access::CLOSED;
use crate::models::{Clearance, User};

pub struct HandleInertiaRequests;

impl inertia::Middleware for HandleInertiaRequests {
    async fn share(&self, request: &Request) -> laravel::Result<Props> {
        let user = request.user::<User>().await?;
        // This runs before `authorize_access`, so the access of the request isn't known yet...
        let sees_every_client = match &user {
            Some(user) => Clearance::of(user).await?.sees_every_client(),
            None => false,
        };

        Ok(props! {
            name => laravel::config().app.name.clone(),
            user => user.map(|user| json!({
                "name": user.name,
                "email": user.email,
                "role": user.role,
                "sees_every_client": sees_every_client,
                "is_new": user.onboarded_at.is_none(),
                "closed": if sees_every_client { &[][..] } else { &CLOSED[..] },
            })),
            status => request.session().ok().and_then(|session| session.get::<String>("status")),
        })
    }

    fn error_page(&self) -> Option<&str> {
        Some("Error")
    }
}
