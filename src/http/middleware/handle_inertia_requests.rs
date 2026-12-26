use laravel::inertia::{self, Props, props};
use laravel::prelude::*;
use serde_json::json;

use super::access::CLOSED;
use crate::models::{Access, User};

pub struct HandleInertiaRequests;

impl inertia::Middleware for HandleInertiaRequests {
    async fn share(&self, request: &Request) -> laravel::Result<Props> {
        Ok(props! {
            name => laravel::config().app.name.clone(),
            user => request
                .user::<User>()
                .await?
                .map(|user| {
                    let sees_every_client = Access::current().is_ok_and(|access| access.sees_every_client());

                    json!({
                        "name": user.name,
                        "email": user.email,
                        "role": user.role,
                        "sees_every_client": sees_every_client,
                        "closed": if sees_every_client { &[][..] } else { &CLOSED[..] },
                    })
                }),
            status => request.session().ok().and_then(|session| session.get::<String>("status")),
        })
    }

    fn error_page(&self) -> Option<&str> {
        Some("Error")
    }
}
