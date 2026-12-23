use laravel::prelude::*;

use crate::actions::restore_entity;
use crate::http::inventory::toast;
use crate::models::Change;

pub async fn store(change: Change) -> laravel::Result<Redirect> {
    let restored = restore_entity(change).await?;

    toast(&restored.summary)
}
