use laravel::axum::body::Body;
use laravel::axum::http::{HeaderMap, HeaderValue, header};
use laravel::http::{Download, IntoResponse, Json, Response};
use laravel::prelude::*;
use laravel::validation::invalid;
use laravel::{lang, task};
use serde_json::{Value, json};

use crate::actions::{Files, upload_limit};
use crate::http::inventory::toast;
use crate::models::{BackupDestination, Clearance};
use crate::support::rclone::{StoragePath, too_large};

/// A file or folder of a storage, by where it is in there.
#[laravel::query]
pub struct FileQuery {
    #[default]
    #[validate(max_length(4000))]
    path: String,
    /// Whether an upload may replace a file of the same name.
    #[default]
    replace: bool,
}

/// Downloads a file, always as one to keep and never to open in the browser, whatever it holds.
pub async fn show(backup_destination: BackupDestination, Query(file): Query<FileQuery>) -> laravel::Result<Response> {
    let path = StoragePath::parse(&file.path).ok_or_else(|| laravel::abort(404))?;
    let mut files = open(backup_destination).await?;
    let entry = match files.file(&path).await? {
        Ok(Some(entry)) => entry,
        Ok(None) => return Err(laravel::abort(404)),
        Err(failure) => invalid!(path => failure),
    };
    let size = entry.size();
    let contents = files.fetch(&path, size).map_err(laravel::Error::msg)?;
    let mut response = Download::try_stream(entry.name, contents)
        .content_type("application/octet-stream")
        .into_response();
    let headers = response.headers_mut();
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    if let Some(size) = size {
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from(size));
    }

    Ok(response)
}

/// Keeps a file as it arrives, so that no copy of it is ever whole on this computer.
pub async fn store(
    backup_destination: BackupDestination,
    Query(file): Query<FileQuery>,
    headers: HeaderMap,
    body: Body,
) -> laravel::Result<Json<Value>> {
    let Some(path) = StoragePath::parse(&file.path).filter(|path| !path.is_root()) else {
        invalid!(path => lang::get!("This name can't be used. Choose another one."));
    };
    let declared = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|length| length.to_str().ok()?.parse::<u64>().ok());

    if declared.is_some_and(|size| size > upload_limit()) {
        invalid!(path => too_large(upload_limit()));
    }

    let mut files = open(backup_destination).await?;
    // It finishes, and leaves no half file, also when the browser goes away halfway...
    let uploaded =
        task::spawn(async move { files.upload(&path, body.into_data_stream(), file.replace).await }).await??;

    match uploaded {
        Ok(size) => Ok(Json(json!({ "size": size }))),
        Err(failure) => invalid!(path => failure),
    }
}

/// Deletes a file, or a folder with what is in it.
pub async fn destroy(
    backup_destination: BackupDestination,
    Query(file): Query<FileQuery>,
) -> laravel::Result<Redirect> {
    let path = StoragePath::parse(&file.path).ok_or_else(|| laravel::abort(404))?;
    let name = path.name().unwrap_or_default().to_owned();
    let mut files = open(backup_destination).await?;

    match files.delete(&path).await? {
        Ok(()) => toast(&lang::get!(":name was deleted.", name = name)),
        Err(failure) => invalid!(path => failure),
    }
}

/// The files of a storage, which answers like nothing is there for someone who may not look through them.
pub(super) async fn open(destination: BackupDestination) -> laravel::Result<Files> {
    let access = Clearance::current()?;
    laravel::abort_unless(destination.may_be_browsed_by(&access), 404)?;

    match Files::open(destination, &access).await? {
        Ok(files) => Ok(files),
        Err(failure) => invalid!(path => failure),
    }
}
