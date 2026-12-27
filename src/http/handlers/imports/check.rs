use std::time::Instant;

use laravel::auth::Authenticated;
use laravel::prelude::*;
use laravel::session::Session;

use crate::http::import::{self, WORK_PER_REQUEST};
use crate::models::{ImportDraft, Outcome, User};

#[laravel::input]
#[validate(authenticated)]
pub struct CheckInput {
    /// Whether to check the refused rows once more, such as after another file added what they name.
    #[serde(default)]
    again: bool,
}

/// Checks the rows of a file that aren't checked yet, for as long as one request should take. The page asks
/// again until every row is checked.
pub async fn store(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<u64>,
    session: Session,
    Valid(input): Valid<CheckInput>,
) -> laravel::Result<Redirect> {
    let draft = ImportDraft::of(&user, id).await?;
    if input.again {
        draft
            .change(|sheet| {
                for row in &mut sheet.rows {
                    if row
                        .result
                        .as_ref()
                        .is_some_and(|result| matches!(result.outcome, Outcome::Refused { .. }))
                    {
                        row.result = None;
                    }
                }
            })
            .await?;
    }
    if !draft.take().await? {
        return Ok(Redirect::back());
    }

    let mut sheet = ImportDraft::of(&user, id).await?.contents().await?;
    let columns = sheet.columns.clone();
    let checked = import::check(&session, &mut sheet, Instant::now() + WORK_PER_REQUEST).await;
    draft
        .put_back(|stored| {
            if stored.columns != columns {
                return;
            }
            for (stored, row) in stored.rows.iter_mut().zip(&sheet.rows) {
                if stored.result.is_none() {
                    stored.result.clone_from(&row.result);
                }
            }
        })
        .await?;
    checked?;

    Ok(Redirect::back())
}
