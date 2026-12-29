use laravel::http::Json;
use laravel::prelude::*;
use laravel::validation::invalid;
use serde_json::{Value, json};

use super::files;
use crate::models::BackupDestination;
use crate::support::rclone::StoragePath;

/// Names that someone is about to upload into a folder.
#[laravel::query]
pub struct NamesQuery {
    #[default]
    #[validate(max_length(4000))]
    path: String,
    #[default]
    #[validate(max_items(1000), each(max_length(255)))]
    names: Vec<String>,
}

/// Which of the names are taken in the folder, asked before the first byte is sent, so that someone may choose to
/// replace a file that no filter or page they have open shows.
pub async fn show(
    backup_destination: BackupDestination,
    Query(query): Query<NamesQuery>,
) -> laravel::Result<Json<Value>> {
    let folder = StoragePath::parse(&query.path).ok_or_else(|| laravel::abort(404))?;
    let mut files = files::open(backup_destination).await?;

    match files.taken(&folder, &query.names).await? {
        Ok(taken) => Ok(Json(json!({ "taken": taken }))),
        Err(failure) => invalid!(path => failure),
    }
}
