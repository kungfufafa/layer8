use laravel::http::Json;
use laravel::prelude::*;
use laravel::validation::invalid;
use serde_json::{Value, json};

use super::files;
use crate::models::BackupDestination;
use crate::support::rclone::StoragePath;

#[laravel::query]
pub struct SizeQuery {
    #[default]
    #[validate(max_length(4000))]
    path: String,
}

/// How much a copy of a file or folder would be, asked before it starts, so that a target without room is told.
pub async fn show(
    backup_destination: BackupDestination,
    Query(query): Query<SizeQuery>,
) -> laravel::Result<Json<Value>> {
    let path = StoragePath::parse(&query.path).ok_or_else(|| laravel::abort(404))?;
    let mut files = files::open(backup_destination).await?;

    match files.measure(&path).await? {
        Ok(Some(measured)) => Ok(Json(json!(measured))),
        Ok(None) => Err(laravel::abort(404)),
        Err(failure) => invalid!(path => failure),
    }
}
