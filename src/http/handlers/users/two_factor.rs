use laravel::lang;
use laravel::prelude::*;

use crate::actions::turn_off_two_factor;
use crate::http::inventory::toast;
use crate::models::User;

/// For someone who lost their authenticator app and their recovery codes. Admins turn their own
/// off with their password, like everyone else.
pub async fn destroy(Authenticated(me): Authenticated<User>, user: User) -> laravel::Result<Redirect> {
    laravel::abort_unless(user.id != me.id, 403)?;
    turn_off_two_factor(&user).await?;

    toast(&lang::get!(
        ":name can log in with their password alone now.",
        name = user.name
    ))
}
