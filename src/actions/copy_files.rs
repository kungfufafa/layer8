//! Copies of files from one storage to another. A copy goes through the rules of the file manager on both sides,
//! for the person who asked it, when it's asked for, when it starts, and while it runs. It never deletes at the
//! target, and replaces what is there only when the person chose that.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use laravel::crypt;
use laravel::db::Json;
use laravel::lang;
use laravel::model::create;
use laravel::prelude::*;
use laravel::task;
use laravel::time::Timestamp;
use serde::Serialize;

use crate::actions::{Files, Offered, alignment_of, backup_folders, check_lock};
use crate::jobs::CopyFiles;
use crate::models::{
    Access, BackupDestination, Change, ChangeAction, Clearance, Heartbeat, LEFT_OUT_NAMED, LeftOut, LeftOutReason,
    Process, Role, StorageTransfer, TRANSFER_TRIES, TransferFailure, TransferStatus, User,
};
use crate::support::rclone::{self, Alignment, Pair, Place, Said, Side, Stats, StoragePath};

/// The queue that copies wait in, which a worker of its own works, so that a large copy never holds up a backup.
pub const COPY_QUEUE: &str = "copies";

/// How often a running copy writes how far it is, and looks whether it was asked to stop or the person may still do it.
const BEAT: Duration = Duration::from_secs(2);

/// How often a running copy looks again where backups are at both storages.
const RECHECK: Duration = Duration::from_secs(30);

/// How long a copy may wait before the page says that nothing works on copies.
const WAIT_BEFORE_TELLING_MINUTES: i64 = 5;

/// How many of the latest copies of a storage its page shows.
const SHOWN_TRANSFERS: u64 = 20;

/// What someone asks to copy, and where to.
pub struct Asked {
    pub source: BackupDestination,
    pub path: StoragePath,
    pub target: BackupDestination,
    pub folder: StoragePath,
    pub replaces: bool,
}

/// The copies of a storage as its page shows them.
#[derive(Serialize)]
pub struct SeenTransfers {
    pub transfers: Vec<ShownTransfer>,
    pub waits_for_worker: bool,
}

/// A copy in the words of the page. Only an admin reads what the storages answered.
#[derive(Serialize)]
pub struct ShownTransfer {
    pub id: u64,
    pub source: String,
    pub target: String,
    pub source_path: String,
    pub target_folder: String,
    pub is_folder: bool,
    pub replaces: bool,
    pub status: TransferStatus,
    pub bytes_done: u64,
    pub bytes_total: Option<u64>,
    pub files_done: u64,
    pub files_total: Option<u64>,
    pub files_skipped: u64,
    pub speed: u64,
    pub failure: Option<String>,
    pub detail: Option<String>,
    pub left_out: Vec<ShownLeftOut>,
    pub left_out_count: u64,
    pub is_stopping: bool,
    pub may_cancel: bool,
    pub may_retry: bool,
    pub created_at: Timestamp,
    pub finished_at: Option<Timestamp>,
}

#[derive(Serialize)]
pub struct ShownLeftOut {
    pub path: String,
    pub reason: String,
}

/// Why a copy can't be asked for, by the field that it's about.
pub type Refusal = (&'static str, String);

/// How a try ended.
enum Ended {
    Succeeded,
    Cancelled,
    Failed(TransferFailure, Option<String>),
    /// Something else ended this try meanwhile, such as the sweep after a long silence.
    Taken,
}

/// What a try found and did, as it goes.
#[derive(Default)]
struct Tally {
    /// The files to copy, by their paths below the folder that holds the source.
    planned: BTreeMap<String, Option<u64>>,
    folders: Vec<StoragePath>,
    /// Those that were at the target before the try started.
    existed: BTreeSet<String>,
    left_out: Vec<LeftOut>,
    copied: BTreeSet<String>,
    refused: BTreeSet<String>,
    stats: Stats,
    failure: Option<String>,
}

/// Starts a copy for someone who may read the source and change the target, or says in words why it can't be.
pub async fn ask_copy(
    access: &Clearance,
    user: &User,
    asked: Asked,
) -> laravel::Result<Result<StorageTransfer, Refusal>> {
    let Asked {
        source,
        path,
        target,
        folder,
        replaces,
    } = asked;

    if !target.may_be_browsed_by(access) || !access.may_manage_storage(target.id) {
        return Ok(Err((
            "target_destination_id",
            lang::get!("You can't copy into this storage."),
        )));
    }
    let Some(name) = path.name().map(str::to_owned) else {
        return Ok(Err((
            "source_path",
            lang::get!("Choose a file or a folder in the storage."),
        )));
    };

    let mut from = match Files::open(source.clone(), access).await? {
        Ok(files) => files,
        Err(told) => return Ok(Err(("source_path", told))),
    };
    let is_folder = match from.found(&path).await? {
        Ok(Some(entry)) => entry.is_folder,
        Ok(None) => return Ok(Err(("source_path", lang::get!("This isn't there anymore.")))),
        Err(told) => return Ok(Err(("source_path", told))),
    };
    let mut to = match Files::open(target.clone(), access).await? {
        Ok(files) => files,
        Err(told) => return Ok(Err(("target_folder", told))),
    };
    if let Err(told) = to.refuse_copy_into(&folder).await? {
        return Ok(Err(("target_folder", told)));
    }
    let result = folder.join(&name).unwrap_or_default();
    if !to.may_receive(&result) {
        return Ok(Err(("target_folder", to.refuse_landing())));
    }
    if lands_on_itself(&from, &path, &to, &result).await? {
        return Ok(Err((
            "target_folder",
            lang::get!("A copy can't land on or inside what it copies. Choose another folder."),
        )));
    }

    let busy = StorageTransfer::query()
        .filter(StorageTransfer::source_destination_id.eq(source.id))
        .filter(StorageTransfer::target_destination_id.eq(target.id))
        .filter(StorageTransfer::source_path.eq(path.to_string()))
        .filter(StorageTransfer::target_folder.eq(folder.to_string()))
        .filter(StorageTransfer::status.is_in([TransferStatus::Waiting, TransferStatus::Running]))
        .exists()
        .await?;
    if busy {
        return Ok(Err(("source_path", lang::get!("This copy is already on its way."))));
    }

    let transfer = create!(StorageTransfer {
        user_id: user.id,
        source_destination_id: source.id,
        target_destination_id: target.id,
        source_name: source.name.clone(),
        target_name: target.name.clone(),
        source_path: path.to_string(),
        target_folder: folder.to_string(),
        is_folder,
        replaces,
        status: TransferStatus::Waiting,
        left_out: Json(Vec::new()),
        created_at: laravel::now().timestamp(),
    })
    .await?;
    record_copy(&transfer, &source, &target).await?;
    CopyFiles {
        transfer: transfer.clone(),
    }
    .dispatch()
    .await?;

    Ok(Ok(transfer))
}

/// Stops a copy: one that waits at once, and one that runs within seconds, as its worker sees.
pub async fn cancel_transfer(transfer: &mut StorageTransfer) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    let this = || StorageTransfer::query().filter(StorageTransfer::id.eq(transfer.id));

    this()
        .filter(StorageTransfer::status.eq(TransferStatus::Waiting))
        .update()
        .status(TransferStatus::Cancelled)
        .finished_at(now)
        .await?;
    this()
        .filter(StorageTransfer::status.eq(TransferStatus::Running))
        .filter(StorageTransfer::cancel_requested_at.is_null())
        .update()
        .cancel_requested_at(now)
        .await?;

    transfer.refresh().await
}

/// Starts a copy that failed or was stopped again. It keeps the rights of whoever first asked. Files that came
/// along already are skipped.
pub async fn retry_transfer(
    access: &Clearance,
    _user: &User,
    transfer: &mut StorageTransfer,
) -> laravel::Result<Result<(), String>> {
    let find = async |id: Option<u64>| match id {
        Some(id) => BackupDestination::find(id).await,
        None => Ok(None),
    };
    let (Some(source), Some(target)) = (
        find(transfer.source_destination_id).await?,
        find(transfer.target_destination_id).await?,
    ) else {
        return Ok(Err(TransferFailure::StorageRemoved.sentence(false)));
    };
    if !source.may_be_browsed_by(access) || !target.may_be_browsed_by(access) || !access.may_manage_storage(target.id) {
        return Ok(Err(lang::get!("You can't copy into this storage.")));
    }
    if transfer.user_id.is_none() {
        return Ok(Err(TransferFailure::AccessTaken.sentence(false)));
    }

    let retried = StorageTransfer::query()
        .filter(StorageTransfer::id.eq(transfer.id))
        .filter(StorageTransfer::status.is_in([TransferStatus::Failed, TransferStatus::Cancelled]))
        .update()
        .status(TransferStatus::Waiting)
        .tries(0)
        .cancel_requested_at(None::<laravel::time::Timestamp>)
        .failure_code(None::<TransferFailure>)
        .failure(None::<String>)
        .finished_at(None::<laravel::time::Timestamp>)
        .await?;
    transfer.refresh().await?;

    if retried > 0 {
        record_copy(transfer, &source, &target).await?;
        CopyFiles {
            transfer: transfer.clone(),
        }
        .dispatch()
        .await?;
    }

    Ok(Ok(()))
}

/// Runs a waiting copy once, unless another worker took it already.
pub async fn copy_files(transfer: StorageTransfer) -> laravel::Result<()> {
    let Some(mut transfer) = StorageTransfer::find(transfer.id).await? else {
        return Ok(());
    };
    let now = laravel::now().timestamp();
    let taken = StorageTransfer::query()
        .filter(StorageTransfer::id.eq(transfer.id))
        .filter(StorageTransfer::status.eq(TransferStatus::Waiting))
        .filter(StorageTransfer::tries.eq(transfer.tries))
        .update()
        .status(TransferStatus::Running)
        .tries(transfer.tries + 1)
        .started_at(now)
        .beat_at(now)
        .bytes_done(0)
        .bytes_total(None::<u64>)
        .files_done(0)
        .files_total(None::<u64>)
        .files_skipped(0)
        .speed(0)
        .left_out(Json(Vec::<LeftOut>::new()))
        .left_out_count(0)
        .await?;
    transfer.refresh().await?;

    if taken == 0 {
        return Ok(());
    }

    let mut tally = Tally::default();
    let ended = match run(&transfer, &mut tally).await {
        Ok(ended) => ended,
        Err(error) => {
            tracing::warn!(transfer = transfer.id, %error, "a try of a copy between storages broke off");
            return interrupted(&transfer).await;
        }
    };

    finish(&mut transfer, ended, &tally).await
}

/// Ends the try of a copy whose job failed, or starts it again while it has tries left.
pub async fn fail_transfer(transfer: StorageTransfer, error: &laravel::Error) -> laravel::Result<()> {
    tracing::warn!(transfer = transfer.id, %error, "a copy between storages was interrupted");

    match StorageTransfer::find(transfer.id).await? {
        Some(transfer) if transfer.status == TransferStatus::Running => interrupted(&transfer).await,
        _ => Ok(()),
    }
}

/// Ends or starts again the copies whose worker went silent, and queues those that wait. A copy that waits in the
/// queue already isn't queued twice.
pub async fn look_after_transfers() -> laravel::Result<()> {
    let busy = StorageTransfer::query()
        .filter(StorageTransfer::status.is_in([TransferStatus::Waiting, TransferStatus::Running]))
        .order_by(StorageTransfer::id)
        .get()
        .await?;

    for transfer in busy {
        match transfer.status {
            TransferStatus::Running if transfer.is_silent() => interrupted(&transfer).await?,
            TransferStatus::Waiting => {
                CopyFiles { transfer }.dispatch().await?;
            }
            _ => {}
        }
    }

    Ok(())
}

/// Ends the waiting copies of a storage that is removed. A running one sees that within seconds.
pub async fn end_transfers_of(destination: &BackupDestination) -> laravel::Result<()> {
    StorageTransfer::query()
        .filter(
            StorageTransfer::source_destination_id.eq(destination.id)
                | StorageTransfer::target_destination_id.eq(destination.id),
        )
        .filter(StorageTransfer::status.eq(TransferStatus::Waiting))
        .update()
        .status(TransferStatus::Failed)
        .failure_code(TransferFailure::StorageRemoved)
        .finished_at(laravel::now().timestamp())
        .await?;

    Ok(())
}

/// The latest copies from or to a storage that someone sees, as its page shows them, and whether they wait
/// because no worker works on copies.
pub async fn transfers_seen(access: &Clearance, user: &User, storage: u64) -> laravel::Result<SeenTransfers> {
    let mut query = StorageTransfer::query().filter(
        StorageTransfer::source_destination_id.eq(storage) | StorageTransfer::target_destination_id.eq(storage),
    );
    if access.role != Role::Admin {
        query = query.filter(StorageTransfer::user_id.eq(user.id));
    }
    let transfers: Vec<StorageTransfer> = query
        .latest(StorageTransfer::id)
        .limit(SHOWN_TRANSFERS)
        .get()
        .await?
        .into_iter()
        .filter(|transfer| transfer.is_seen_by(access, user.id))
        .collect();
    let storages: BTreeMap<u64, BackupDestination> = BackupDestination::query()
        .get()
        .await?
        .into_iter()
        .map(|storage| (storage.id, storage))
        .collect();
    let name_of = |id: Option<u64>, kept: &str| {
        id.and_then(|id| storages.get(&id).map(|storage| storage.name.clone()))
            .unwrap_or_else(|| kept.to_owned())
    };
    let may_browse = |id: Option<u64>| {
        id.and_then(|id| storages.get(&id))
            .is_some_and(|storage| storage.may_be_browsed_by(access))
    };
    let is_admin = access.role == Role::Admin;

    Ok(SeenTransfers {
        waits_for_worker: copies_are_stuck(&transfers).await?,
        transfers: transfers
            .iter()
            .map(|transfer| ShownTransfer {
                id: transfer.id,
                source: name_of(transfer.source_destination_id, &transfer.source_name),
                target: name_of(transfer.target_destination_id, &transfer.target_name),
                source_path: transfer.source_path.clone(),
                target_folder: transfer.target_folder.clone(),
                is_folder: transfer.is_folder,
                replaces: transfer.replaces,
                status: transfer.status,
                bytes_done: transfer.bytes_done,
                bytes_total: transfer.bytes_total,
                files_done: transfer.files_done,
                files_total: transfer.files_total,
                files_skipped: transfer.files_skipped,
                speed: transfer.speed,
                failure: transfer.failure_code.map(|code| code.sentence(is_admin)),
                detail: transfer.told_failure().filter(|_| is_admin),
                left_out: transfer
                    .left_out
                    .0
                    .iter()
                    .map(|left| ShownLeftOut {
                        path: left.path.clone(),
                        reason: left.reason.sentence(is_admin),
                    })
                    .collect(),
                left_out_count: transfer.left_out_count,
                is_stopping: transfer.is_busy() && transfer.cancel_requested_at.is_some(),
                may_cancel: transfer.is_busy() && access.role != Role::Viewer,
                may_retry: transfer.may_be_retried()
                    && transfer.user_id.is_some()
                    && may_browse(transfer.source_destination_id)
                    && may_browse(transfer.target_destination_id)
                    && transfer
                        .target_destination_id
                        .is_some_and(|id| access.may_manage_storage(id)),
                created_at: transfer.created_at,
                finished_at: transfer.finished_at,
            })
            .collect(),
    })
}

/// Whether copies wait because no worker works on them, which the page says once one waited for a while.
async fn copies_are_stuck(transfers: &[StorageTransfer]) -> laravel::Result<bool> {
    let waited_since = (laravel::now() - WAIT_BEFORE_TELLING_MINUTES.minutes()).timestamp();
    let has_waited = transfers
        .iter()
        .any(|transfer| transfer.status == TransferStatus::Waiting && transfer.created_at < waited_since);

    if !has_waited {
        return Ok(false);
    }

    let copier = Heartbeat::query()
        .filter(Heartbeat::process.eq(Process::Copier))
        .first()
        .await?;

    Ok(!copier.is_some_and(|heartbeat| heartbeat.is_recent()))
}

async fn run(transfer: &StorageTransfer, tally: &mut Tally) -> laravel::Result<Ended> {
    let (user, source, target) = match parties(transfer).await? {
        Ok(parties) => parties,
        Err(failure) => return Ok(Ended::Failed(failure, None)),
    };
    let access = Clearance::of(&user).await?;
    let (Some(path), Some(folder)) = (
        StoragePath::parse(&transfer.source_path),
        StoragePath::parse(&transfer.target_folder),
    ) else {
        return Ok(Ended::Failed(TransferFailure::Failed, None));
    };
    let mut from = match Files::open(source, &access).await? {
        Ok(files) => files,
        Err(told) => return Ok(Ended::Failed(TransferFailure::Unreachable, Some(told))),
    };
    let mut to = match Files::open(target, &access).await? {
        Ok(files) => files,
        Err(told) => return Ok(Ended::Failed(TransferFailure::Unreachable, Some(told))),
    };

    let offered = match alive(transfer, from.offered(&path)).await?? {
        Ok(Some(offered)) => offered,
        Ok(None) => return Ok(Ended::Failed(TransferFailure::SourceGone, None)),
        Err(told) => return Ok(Ended::Failed(TransferFailure::Unreachable, Some(told))),
    };
    let above = path.parent();
    let result = folder.join(path.name().unwrap_or_default()).unwrap_or_default();
    if lands_on_itself(&from, &path, &to, &result).await? {
        return Ok(Ended::Failed(TransferFailure::Failed, None));
    }
    let to_list = if transfer.is_folder { &result } else { &folder };
    let standing = match alive(transfer, to.present(to_list, transfer.is_folder)).await? {
        Ok(standing) => standing,
        Err(told) => return Ok(Ended::Failed(TransferFailure::Unreachable, Some(told))),
    };
    plan(tally, &offered, &path, &folder, &to);
    tally.existed = standing
        .iter()
        .filter_map(|path| relative(path, &folder))
        .filter(|path| tally.planned.contains_key(path))
        .collect();
    to.forget(&left_parts(
        &standing,
        &folder,
        &tally.planned,
        &to,
        transfer.id,
        1..=TRANSFER_TRIES,
    ))
    .await;
    if let Err(told) = make_folders(&mut to, &tally.folders, &tally.planned, &folder).await? {
        return Ok(Ended::Failed(TransferFailure::Unreachable, Some(told)));
    }

    let list: Vec<String> = tally
        .planned
        .keys()
        .filter(|path| transfer.replaces || !tally.existed.contains(*path))
        .cloned()
        .collect();
    let bytes_total: u64 = list.iter().filter_map(|path| tally.planned[path]).sum();
    StorageTransfer::query()
        .filter(StorageTransfer::id.eq(transfer.id))
        .filter(StorageTransfer::status.eq(TransferStatus::Running))
        .filter(StorageTransfer::tries.eq(transfer.tries))
        .update()
        .bytes_total(bytes_total)
        .files_total(list.len() as u64)
        .await?;

    if list.is_empty() {
        return Ok(Ended::Succeeded);
    }

    let ((source_config, source_root), (target_config, target_root)) = (from.reach()?, to.reach()?);
    let pair = Pair::open(&source_config, &target_config)?;
    let source_side = Side {
        config: &source_config,
        root: &source_root,
        folder: &above,
    };
    let target_side = Side {
        config: &target_config,
        root: &target_root,
        folder: &folder,
    };
    let suffix = partial_suffix(transfer.id, transfer.tries);
    let copying = match pair.copy(source_side, target_side, &list, transfer.replaces, &suffix) {
        Ok(copying) => copying,
        Err(error) => return Ok(Ended::Failed(TransferFailure::Failed, Some(error.to_string()))),
    };
    let ended = watch(transfer, copying, tally).await?;

    let (source_config, target_config) = pair.configs()?;
    keep_settings(&mut from, &source_config).await?;
    keep_settings(&mut to, &target_config).await?;

    if !matches!(ended, Ended::Succeeded | Ended::Taken)
        && let Ok(standing) = to.present(to_list, transfer.is_folder).await
    {
        to.forget(&left_parts(
            &standing,
            &folder,
            &tally.planned,
            &to,
            transfer.id,
            transfer.tries..=transfer.tries,
        ))
        .await;
    }

    Ok(ended)
}

/// Follows `rclone` until it ends, and ends it when the copy is stopped, taken over, or no longer allowed.
async fn watch(transfer: &StorageTransfer, mut copying: rclone::Copying, tally: &mut Tally) -> laravel::Result<Ended> {
    let mut beats = tokio::time::interval(BEAT);
    let mut checks = tokio::time::interval(RECHECK);
    checks.reset();

    let stopped = loop {
        task::select! {
            said = copying.next() => match said {
                Some(said) => tally.hear(said),
                None => break None,
            },
            _ = beats.tick() => match beat(transfer, tally).await {
                Ok(Some(ended)) => break Some(ended),
                Ok(None) => {}
                Err(error) => tracing::warn!(transfer = transfer.id, %error, "a copy couldn't write how far it is"),
            },
            _ = checks.tick() => {
                if let Some(failure) = still_allowed(transfer, tally).await? {
                    break Some(Ended::Failed(failure, None));
                }
            }
        }
    };

    if let Some(ended) = stopped {
        copying.stop().await?;
        return Ok(ended);
    }

    let ended = copying.ended().await?;
    if ended.successful() {
        return Ok(Ended::Succeeded);
    }

    let failure = tally
        .failure
        .clone()
        .unwrap_or_else(|| ended.error_output().into_owned());
    let code = match rclone::says_full(&failure) {
        true => TransferFailure::TargetFull,
        false => TransferFailure::Failed,
    };

    Ok(Ended::Failed(code, Some(failure)))
}

/// Waits for a step before `rclone` starts, such as listing a large folder, while telling the sweep that the try
/// is alive.
async fn alive<T>(transfer: &StorageTransfer, step: impl Future<Output = T>) -> laravel::Result<T> {
    let mut beats = tokio::time::interval(BEAT);
    let mut step = std::pin::pin!(step);

    loop {
        task::select! {
            done = &mut step => return Ok(done),
            _ = beats.tick() => {
                StorageTransfer::query()
                    .filter(StorageTransfer::id.eq(transfer.id))
                    .filter(StorageTransfer::status.eq(TransferStatus::Running))
                    .filter(StorageTransfer::tries.eq(transfer.tries))
                    .update()
                    .beat_at(laravel::now().timestamp())
                    .await?;
            }
        }
    }
}

/// Writes how far the copy is, unless it was asked to stop, taken over, or may no longer go on, and then says how it
/// ends.
async fn beat(transfer: &StorageTransfer, tally: &Tally) -> laravel::Result<Option<Ended>> {
    let Some(now) = StorageTransfer::find(transfer.id).await? else {
        return Ok(Some(Ended::Taken));
    };
    if let Err(failure) = parties(&now).await? {
        return Ok(Some(Ended::Failed(failure, None)));
    }
    if now.cancel_requested_at.is_some() {
        return Ok(Some(Ended::Cancelled));
    }

    let written = StorageTransfer::query()
        .filter(StorageTransfer::id.eq(transfer.id))
        .filter(StorageTransfer::status.eq(TransferStatus::Running))
        .filter(StorageTransfer::tries.eq(transfer.tries))
        .update()
        .bytes_done(tally.stats.bytes)
        .files_done(tally.copied.len() as u64)
        .speed(tally.stats.speed as u64)
        .beat_at(laravel::now().timestamp())
        .await?;

    Ok((written == 0).then_some(Ended::Taken))
}

/// Why the copy may not go on, as the rights of the person and the backups at both storages are now.
async fn still_allowed(transfer: &StorageTransfer, tally: &Tally) -> laravel::Result<Option<TransferFailure>> {
    let (user, source, target) = match parties(transfer).await? {
        Ok(parties) => parties,
        Err(failure) => return Ok(Some(failure)),
    };
    let (Ok(source_config), Ok(target_config)) = (source.decrypted(), target.decrypted()) else {
        return Ok(Some(TransferFailure::Failed));
    };
    let source_backups = backup_folders(&source, &source_config).await?;
    let target_backups = backup_folders(&target, &target_config).await?;
    let is_admin = user.role == Role::Admin;
    let path = StoragePath::parse(&transfer.source_path).unwrap_or_default();
    let (above, folder) = (
        path.parent(),
        StoragePath::parse(&transfer.target_folder).unwrap_or_default(),
    );
    let became_backups = tally.planned.keys().any(|relative| {
        let at = |base: &StoragePath| base.below(relative);

        at(&folder).is_none_or(|landing| target_backups.hold(&landing))
            || (!is_admin && at(&above).is_none_or(|copied| source_backups.hold(&copied)))
    });

    Ok(became_backups.then_some(TransferFailure::BecameBackups))
}

/// The person who asked for a copy and both storages, as long as that person may still copy between them.
async fn parties(
    transfer: &StorageTransfer,
) -> laravel::Result<Result<(User, BackupDestination, BackupDestination), TransferFailure>> {
    let find = async |id: Option<u64>| match id {
        Some(id) => BackupDestination::find(id).await,
        None => Ok(None),
    };
    let (Some(source), Some(target)) = (
        find(transfer.source_destination_id).await?,
        find(transfer.target_destination_id).await?,
    ) else {
        return Ok(Err(TransferFailure::StorageRemoved));
    };
    let user = match transfer.user_id {
        Some(id) => User::find(id).await?,
        None => None,
    };
    let Some(user) = user else {
        return Ok(Err(TransferFailure::AccessTaken));
    };
    let access = Clearance::of(&user).await?;

    if source.access == Access::BackupsOnly || target.access == Access::BackupsOnly {
        return Ok(Err(TransferFailure::BackupsOnly));
    }
    if !source.may_be_browsed_by(&access) || !target.may_be_browsed_by(&access) || !access.may_manage_storage(target.id)
    {
        return Ok(Err(TransferFailure::AccessTaken));
    }

    Ok(Ok((user, source, target)))
}

/// Decides which files go and which stay, and why.
fn plan(tally: &mut Tally, offered: &Offered, copied: &StoragePath, folder: &StoragePath, to: &Files) {
    let (above, name) = (copied.parent(), copied.name().unwrap_or_default());
    let mut seen = BTreeSet::new();

    for path in &offered.unnamed {
        tally.left_out.push(LeftOut {
            path: format!("{name}/{path}"),
            reason: LeftOutReason::Name,
        });
    }
    for path in &offered.folders {
        let Some(relative) = relative(path, &above) else {
            continue;
        };
        if let Some(landing) = folder.below(&relative)
            && to.may_receive(&landing)
        {
            tally.folders.push(landing);
        }
    }
    for (path, size) in &offered.files {
        let Some(relative) = relative(path, &above) else {
            continue;
        };

        if !seen.insert(relative.clone()) {
            tally.left_out.push(LeftOut {
                path: relative,
                reason: LeftOutReason::Duplicate,
            });
            continue;
        }
        match folder.below(&relative) {
            Some(landing) if to.may_receive(&landing) => {
                tally.planned.insert(relative, *size);
            }
            _ => tally.left_out.push(LeftOut {
                path: relative,
                reason: LeftOutReason::Backups,
            }),
        }
    }
}

/// rclone refuses a `--partial-suffix` longer than 16...
fn partial_suffix(transfer: u64, tries: i32) -> String {
    format!(
        ".{}{}",
        base36(transfer, 13),
        base36(u64::try_from(tries.max(0)).unwrap_or(0), 2)
    )
}

fn left_parts(
    present: &[StoragePath],
    folder: &StoragePath,
    planned: &BTreeMap<String, Option<u64>>,
    to: &Files,
    transfer_id: u64,
    tries: std::ops::RangeInclusive<i32>,
) -> Vec<StoragePath> {
    let suffixes: Vec<_> = tries
        .map(|try_number| partial_suffix(transfer_id, try_number))
        .collect();

    present
        .iter()
        .filter_map(|path| {
            let relative = relative(path, folder)?;
            let stem = suffixes.iter().find_map(|suffix| relative.strip_suffix(suffix))?;
            let (file, mark) = stem.rsplit_once('.')?;
            (mark.len() == 8
                && mark.bytes().all(|byte| byte.is_ascii_hexdigit())
                && planned.contains_key(file)
                && !planned.contains_key(&relative)
                && to.may_receive(path))
            .then(|| path.clone())
        })
        .collect()
}

fn base36(mut value: u64, width: usize) -> String {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut chars = vec![b'0'; width];
    for slot in chars.iter_mut().rev() {
        *slot = DIGITS[(value % 36) as usize];
        value /= 36;
    }

    String::from_utf8(chars).unwrap_or_default()
}

async fn make_folders(
    to: &mut Files,
    folders: &[StoragePath],
    planned: &BTreeMap<String, Option<u64>>,
    folder: &StoragePath,
) -> laravel::Result<Result<(), String>> {
    let mut covered = BTreeSet::new();
    for path in planned
        .keys()
        .filter_map(|path| folder.below(path))
        .chain(folders.iter().cloned())
    {
        covered.extend(path.folders_in(folder));
    }
    for folder in folders
        .iter()
        .filter(|path| !covered.contains(*path))
        .collect::<BTreeSet<_>>()
    {
        if let Err(told) = to.make_folder(folder).await? {
            return Ok(Err(told));
        }
    }

    Ok(Ok(()))
}

/// The path below a folder as `rclone` writes it, with slashes.
fn relative(path: &StoragePath, folder: &StoragePath) -> Option<String> {
    path.is_inside(folder)
        .then(|| path.names()[folder.names().len()..].join("/"))
}

async fn lands_on_itself(from: &Files, path: &StoragePath, to: &Files, result: &StoragePath) -> laravel::Result<bool> {
    let overlap = |one: &[String], other: &[String]| one.starts_with(other) || other.starts_with(one);

    if from.destination().id == to.destination().id {
        return Ok(overlap(path.names(), result.names()));
    }

    let (place, other) = (from.place()?, to.place()?);
    if place.has_unnamed_root() && other.has_unnamed_root() {
        let root_settings = |files: &Files| -> laravel::Result<_> {
            let (config, _) = files.reach()?;

            Ok(rclone::remote_name(&config).and_then(|name| rclone::sections(&config).remove(&name)))
        };
        if root_settings(from)? != root_settings(to)? {
            return Ok(false);
        }
    }
    let same_start = match alignment_of(&place, &other).await {
        Some(Alignment::Same) => true,
        Some(Alignment::Above | Alignment::Below) => place.may_share_root(&other),
        _ => false,
    };
    if same_start && place.reads_like(&other) {
        let full = |place: &Place, path: &StoragePath| -> Vec<String> {
            let start = place.through.as_ref().map_or(&place.names, |through| &through.names);

            start
                .iter()
                .cloned()
                .chain(path.names().iter().map(|name| name.to_lowercase()))
                .collect()
        };

        return Ok(overlap(&full(&place, path), &full(&other, result)));
    }

    Ok(false)
}

/// Keeps a login that a copy renewed, once no check of the storage runs. Settings saved meanwhile are newer, and
/// stay.
async fn keep_settings(files: &mut Files, config: &str) -> laravel::Result<()> {
    let lock = check_lock(files.destination())?;

    match lock.block(1.minutes()).get(|| files.continue_with(config)).await {
        Err(error) if error.is::<laravel::cache::LockTimeout>() => Ok(()),
        done => done,
    }
}

/// Ends the try of a worker that stopped, or puts the copy back into the queue while it has tries left.
async fn interrupted(transfer: &StorageTransfer) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    let this_try = || {
        StorageTransfer::query()
            .filter(StorageTransfer::id.eq(transfer.id))
            .filter(StorageTransfer::status.eq(TransferStatus::Running))
            .filter(StorageTransfer::tries.eq(transfer.tries))
    };

    match (transfer.cancel_requested_at, transfer.tries < TRANSFER_TRIES) {
        (Some(_), _) => {
            this_try()
                .update()
                .status(TransferStatus::Cancelled)
                .speed(0)
                .finished_at(now)
                .await?;
        }
        (None, true) => {
            if this_try().update().status(TransferStatus::Waiting).speed(0).await? > 0 {
                let mut transfer = transfer.clone();
                transfer.refresh().await?;
                CopyFiles { transfer }.dispatch().await?;
            }
        }
        (None, false) => {
            this_try()
                .update()
                .status(TransferStatus::Failed)
                .failure_code(TransferFailure::Interrupted)
                .speed(0)
                .finished_at(now)
                .await?;
        }
    }

    Ok(())
}

/// Writes down how a try ended, unless something else ended it meanwhile.
async fn finish(transfer: &mut StorageTransfer, ended: Ended, tally: &Tally) -> laravel::Result<()> {
    let (status, failure_code, failure) = match ended {
        Ended::Taken => return Ok(()),
        Ended::Succeeded => (TransferStatus::Succeeded, None, None),
        Ended::Cancelled => (TransferStatus::Cancelled, None, None),
        Ended::Failed(code, failure) => (TransferStatus::Failed, Some(code), failure),
    };
    let mut left_out = tally.left_out.clone();
    for path in &tally.refused {
        left_out.push(LeftOut {
            path: path.clone(),
            reason: LeftOutReason::Refused,
        });
    }
    let skipped = tally
        .existed
        .iter()
        .filter(|path| !tally.copied.contains(*path))
        .count();
    if status == TransferStatus::Succeeded {
        let is_accounted =
            |path: &String| tally.copied.contains(path) || tally.refused.contains(path) || tally.existed.contains(path);
        for path in tally.planned.keys().filter(|path| !is_accounted(path)) {
            left_out.push(LeftOut {
                path: path.clone(),
                reason: LeftOutReason::Gone,
            });
        }
    }
    let left_out_count = left_out.len() as u64;
    left_out.truncate(LEFT_OUT_NAMED);
    let failure = failure.map(|failure| crypt::encrypt_string(&failure)).transpose()?;

    StorageTransfer::query()
        .filter(StorageTransfer::id.eq(transfer.id))
        .filter(StorageTransfer::status.eq(TransferStatus::Running))
        .filter(StorageTransfer::tries.eq(transfer.tries))
        .update()
        .status(status)
        .failure_code(failure_code)
        .failure(failure)
        .bytes_done(tally.stats.bytes)
        .files_done(tally.copied.len() as u64)
        .files_skipped(skipped as u64)
        .speed(0)
        .left_out(Json(left_out))
        .left_out_count(left_out_count)
        .finished_at(laravel::now().timestamp())
        .await?;

    transfer.refresh().await
}

/// Writes down at the target that someone copies into it.
async fn record_copy(
    transfer: &StorageTransfer,
    source: &BackupDestination,
    target: &BackupDestination,
) -> laravel::Result<()> {
    let folder = match transfer.target_folder.is_empty() {
        true => "/".to_owned(),
        false => transfer.target_folder.clone(),
    };
    let summary = lang::get!(
        ":path from :source is copied into :folder at :target.",
        path = transfer.source_path.clone(),
        source = source.name.clone(),
        folder = folder,
        target = target.name.clone()
    );
    Change::record_about(target, ChangeAction::Copy, summary).await?;

    Ok(())
}

impl Tally {
    fn hear(&mut self, said: Said) {
        match said {
            Said::Progress(stats) => self.stats = stats,
            Said::Copied(path) => {
                self.copied.insert(path);
            }
            Said::Failed {
                file: Some(path),
                message,
            } if self.planned.contains_key(&path) => {
                self.refused.insert(path);
                self.failure.get_or_insert(message);
            }
            Said::Failed { message, .. } => self.failure = Some(message),
        }
    }
}
