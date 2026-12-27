use laravel::http::Json;
use laravel::prelude::*;
use laravel::validation::invalid;
use serde_json::{Value, json};

use super::files;
use crate::models::BackupDestination;
use crate::support::rclone::StoragePath;

#[laravel::query]
pub struct FoldersQuery {
    #[default]
    #[validate(max_length(4000))]
    path: String,
}

/// The folders in a folder, for choosing where a copy goes.
pub async fn show(
    backup_destination: BackupDestination,
    Query(query): Query<FoldersQuery>,
) -> laravel::Result<Json<Value>> {
    let folder = StoragePath::parse(&query.path).ok_or_else(|| laravel::abort(404))?;
    let mut files = files::open(backup_destination).await?;

    match files.list(&folder).await? {
        Ok(Some(entries)) => {
            let folders: Vec<_> = entries.into_iter().filter(|entry| entry.is_folder).collect();

            Ok(Json(json!({ "folders": folders })))
        }
        Ok(None) => Err(laravel::abort(404)),
        Err(failure) => invalid!(path => failure),
    }
}
