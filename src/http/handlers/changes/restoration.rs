use laravel::prelude::*;

use crate::actions::{restore_entity, revert_edit};
use crate::http::inventory::toast_of;
use crate::models::Change;

/// Undoes a change: brings back what a deletion removed, or puts back what an edit changed.
pub async fn store(change: Change) -> laravel::Result<Redirect> {
    let undone = if change.snapshot.is_some() {
        restore_entity(change).await?
    } else {
        Box::pin(revert_edit(change)).await?
    };

    toast_of(undone).await
}
