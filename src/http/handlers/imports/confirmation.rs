use std::time::Instant;

use laravel::auth::Authenticated;
use laravel::prelude::*;
use laravel::session::Session;
use laravel::validation::invalid;
use laravel::{context, lang};

use crate::http::import::{self, WORK_PER_REQUEST};
use crate::http::inventory::{notify, toast};
use crate::models::{ImportDraft, Sheet, User};
use crate::support::csv;

/// Saves the chosen rows of a file one by one, for as long as one request should take. The page asks again
/// until none is left, also after a reload, unless its reader stops it.
pub async fn store(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<u64>,
    session: Session,
) -> laravel::Result<Redirect> {
    let draft = ImportDraft::of(&user, id).await?;
    let sheet = draft.contents().await?;
    if sheet.rows.iter().any(|row| row.result.is_none()) {
        invalid!(rows => lang::get!("Wait until every row is checked."));
    }
    if !sheet.rows.iter().any(|row| sheet.is_due(row)) {
        if !sheet.is_saving {
            invalid!(rows => lang::get!("Choose the rows to save."));
        }
        // A request that ended before it could tell saved the last of them.
        let stored = draft.change(|sheet| sheet.is_saving = false).await?;
        return finished(draft, &stored).await;
    }
    draft.change(|sheet| sheet.is_saving = true).await?;
    if !draft.take().await? {
        return Ok(Redirect::back());
    }

    let mut sheet = ImportDraft::of(&user, id).await?.contents().await?;
    context::add_hidden("import", draft.name());
    let saved = import::save(&session, &draft, &mut sheet, Instant::now() + WORK_PER_REQUEST).await;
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
        .await;
    let stored = match stored {
        // Another request that saved the file at the same time saved its last row and put it away.
        Err(error) if error.status() == StatusCode::NOT_FOUND => {
            return Ok(Redirect::to(super::list_of(sheet.kind)));
        }
        stored => stored?,
    };
    saved?;

    if stored.is_saving {
        return Ok(Redirect::back());
    }

    finished(draft, &stored).await
}

/// Tells what saving did, and puts the file away once every chosen row is saved.
async fn finished(draft: ImportDraft, stored: &Sheet) -> laravel::Result<Redirect> {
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
