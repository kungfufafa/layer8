use std::time::Instant;

use laravel::auth::Authenticated;
use laravel::prelude::*;
use laravel::session::Session;
use laravel::validation::invalid;
use laravel::{context, lang};

use crate::http::import::{self, WORK_PER_REQUEST};
use crate::http::inventory::{notify, toast};
use crate::models::{ImportDraft, User};
use crate::support::csv;

/// Saves the chosen rows of a file one by one, for as long as one request should take. The page asks again
/// until none is left, also after a reload, unless its reader stops it.
pub async fn store(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<u64>,
    session: Session,
) -> laravel::Result<Redirect> {
    let draft = ImportDraft::of(&user, id).await?;
    let sheet = draft.contents()?;
    if sheet.rows.iter().any(|row| row.result.is_none()) {
        invalid!(rows => lang::get!("Wait until every row is checked."));
    }
    if !sheet.rows.iter().any(|row| sheet.is_due(row)) {
        invalid!(rows => lang::get!("Choose the rows to save."));
    }
    draft.change(|sheet| sheet.is_saving = true).await?;
    if !draft.take().await? {
        return Ok(Redirect::back());
    }

    let mut sheet = ImportDraft::of(&user, id).await?.contents()?;
    context::add_hidden("import", draft.name());
    let saved = import::save(&session, &mut sheet, Instant::now() + WORK_PER_REQUEST).await;
    let done = saved.as_ref().map(Vec::as_slice).unwrap_or_default();
    let stored = draft
        .put_back(|stored| {
            for (stored, row) in stored.rows.iter_mut().zip(&sheet.rows) {
                if done.contains(&row.line) {
                    stored.result.clone_from(&row.result);
                }
            }
            if !stored.rows.iter().any(|row| stored.is_due(row)) {
                stored.is_saving = false;
            }
        })
        .await?;
    saved?;

    if stored.is_saving {
        return Ok(Redirect::back());
    }
    let count = csv::thousands(stored.saved());
    if stored.unsaved() > 0 {
        return toast(&lang::get!(
            ":count rows were saved, :left not yet.",
            count = count,
            left = csv::thousands(stored.unsaved())
        ));
    }
    draft.delete().await?;
    notify(&lang::get!(":count rows were saved.", count = count))?;

    Ok(Redirect::to(super::list_of(stored.kind)))
}

/// Stops saving once the request that saves now is done.
pub async fn destroy(Authenticated(user): Authenticated<User>, Params(id): Params<u64>) -> laravel::Result<Redirect> {
    let draft = ImportDraft::of(&user, id).await?;
    draft.change(|sheet| sheet.is_saving = false).await?;

    Ok(Redirect::back())
}
