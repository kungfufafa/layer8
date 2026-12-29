pub mod retry;

use laravel::auth::Auth;
use laravel::lang;
use laravel::prelude::*;
use laravel::validation::invalid;

use crate::actions::{Asked, ask_copy, cancel_transfer};
use crate::http::inventory::toast;
use crate::models::{BackupDestination, Clearance, StorageTransfer, TransferStatus, User};
use crate::support::rclone::StoragePath;

/// A file or folder to copy into a folder of another storage, or of the same one.
#[laravel::input]
#[validate(authenticated)]
pub struct TransferInput {
    source_destination_id: u64,
    #[validate(max_length(4000))]
    source_path: Option<String>,
    target_destination_id: u64,
    /// Empty for the start of the storage.
    #[validate(max_length(4000))]
    target_folder: Option<String>,
    #[serde(default)]
    replaces: bool,
}

/// Queues a copy, which someone who may look through the source and manage the target asks for.
pub async fn store(auth: Auth<User>, Valid(input): Valid<TransferInput>) -> laravel::Result<Redirect> {
    let user = auth.user().await?.ok_or_else(|| laravel::abort(403))?;
    let access = Clearance::current()?;
    let source = BackupDestination::find(input.source_destination_id)
        .await?
        .filter(|source| source.may_be_browsed_by(&access))
        .ok_or_else(|| laravel::abort(404))?;
    let Some(target) = BackupDestination::find(input.target_destination_id)
        .await?
        .filter(|target| access.may_view_storage(target.id))
    else {
        invalid!(target_destination_id => lang::get!("This storage isn't there anymore."));
    };
    let (Some(path), Some(folder)) = (
        StoragePath::parse(input.source_path.as_deref().unwrap_or_default()),
        StoragePath::parse(input.target_folder.as_deref().unwrap_or_default()),
    ) else {
        return Err(laravel::abort(404));
    };
    let asked = Asked {
        source,
        path,
        target,
        folder,
        replaces: input.replaces,
    };

    match ask_copy(&access, &user, asked).await? {
        Ok(_) => toast(&lang::get!(
            "The copy is on its way. Its progress is shown on this page."
        )),
        Err((field, told)) => invalid!(field.to_owned() => told),
    }
}

/// Stops a copy. What came along already stays at the target.
pub async fn destroy(auth: Auth<User>, mut storage_transfer: StorageTransfer) -> laravel::Result<Redirect> {
    seen(&auth, &storage_transfer).await?;
    cancel_transfer(&mut storage_transfer).await?;

    match storage_transfer.status {
        TransferStatus::Cancelled => toast(&lang::get!("The copy was stopped.")),
        _ => toast(&lang::get!("The copy stops in a moment.")),
    }
}

/// Lets through only someone who sees the copy where the storage page lists it.
pub(super) async fn seen(auth: &Auth<User>, transfer: &StorageTransfer) -> laravel::Result<User> {
    let user = auth.user().await?.ok_or_else(|| laravel::abort(403))?;

    laravel::abort_unless(transfer.is_seen_by(&Clearance::current()?, user.id), 404)?;

    Ok(user)
}
