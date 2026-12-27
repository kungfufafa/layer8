use std::collections::BTreeMap;

use laravel::auth::Authenticated;
use laravel::prelude::*;
use laravel::session::Session;
use laravel::validation::invalid;
use laravel::{db, lang};

use crate::http::import::{self, Mode, Outcome, RowResult};
use crate::http::inventory::{notify, toast};
use crate::models::{ImportDraft, User};

#[laravel::input]
#[validate(authenticated)]
pub struct ConfirmationInput {
    /// The lines to save, each with what the preview found of its item, which has to be the same still.
    #[serde(default)]
    #[validate(max_items(1000))]
    seen: BTreeMap<usize, String>,
}

/// Saves the chosen rows of a file together, or none of them.
pub async fn store(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<u64>,
    session: Session,
    Valid(input): Valid<ConfirmationInput>,
) -> laravel::Result<Redirect> {
    let draft = ImportDraft::of(&user, id).await?;
    let mut sheet = draft.contents()?;
    if input.seen.is_empty() {
        invalid!(seen => lang::get!("Choose the rows to save."));
    }
    sheet.left_out = sheet
        .rows
        .iter()
        .map(|row| row.line)
        .filter(|line| !input.seen.contains_key(line))
        .collect();
    let mut results = Vec::new();
    let kept = db::transaction(async |_| {
        draft.take().await?;
        results = import::run(&session, &sheet, &input.seen, Mode::Save).await?;
        if results.iter().any(RowResult::is_refused) {
            return Err(laravel::abort(409));
        }

        Ok(())
    })
    .await;

    if results.iter().any(RowResult::is_refused) {
        return toast(&lang::get!(
            "Nothing was saved, because some rows changed or can't be saved. Check them again."
        ));
    }
    kept?;

    let saved = results
        .iter()
        .filter(|result| matches!(result.outcome, Outcome::New | Outcome::Changes { .. }))
        .count();
    notify(&lang::get!(":count rows were saved.", count = saved.to_string()))?;

    Ok(Redirect::to(super::list_of(sheet.kind)))
}
