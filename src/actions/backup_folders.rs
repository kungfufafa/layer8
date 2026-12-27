//! Which folders of a storage hold Layer8's backups. One storage keeps the backups of several clients, so the
//! file manager shows them to admins only, and nobody changes them there, because backups have their own
//! retention.

use std::collections::BTreeSet;

use crate::actions::SELF_BACKUP_FOLDER;
use crate::actions::back_up::file_name;
use crate::models::{Backup, BackupDestination, BackupPlan, ComputeNode, DestinationKind};
use crate::support::rclone::StoragePath;

/// The folders that hold backups, by their names in lower case below where the storage is looked through,
/// because Drive and OneDrive find `WEB-1` at `web-1` too.
#[derive(Clone, Debug, Default)]
pub struct BackupFolders(BTreeSet<Vec<String>>);

/// Where a storage is looked through, for `rclone` after the name of the place, and where its own folder is
/// below that. That's its whole bucket at S3, whose keys often may not list the others, the root of the server
/// when its folder starts there, and else wherever its login starts.
pub fn start_folder(destination: &BackupDestination) -> (String, Vec<String>) {
    let mut names: Vec<String> = destination
        .folder
        .split('/')
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect();

    match destination.kind {
        DestinationKind::S3 if !names.is_empty() => (names.remove(0), names),
        _ if destination.folder.starts_with('/') => ("/".to_owned(), names),
        _ => (String::new(), names),
    }
}

/// The backups in sight where a storage is looked through. Every storage that starts at the same place counts,
/// such as a second login to the same Drive for the team's files, whose page would show the other's backups.
pub async fn backup_folders(destination: &BackupDestination) -> laravel::Result<BackupFolders> {
    let (start, _) = start_folder(destination);
    let mut folders = BTreeSet::new();

    for storage in BackupDestination::query()
        .filter(BackupDestination::kind.eq(destination.kind))
        .get()
        .await?
    {
        let (other_start, folder) = start_folder(&storage);

        if other_start == start {
            folders.extend(kept_in(&storage, &folder).await?);
        }
    }

    Ok(BackupFolders(folders))
}

/// The folder of Layer8's own backups in a storage, one for each server whose databases are backed up there,
/// and the folder of every backup that's kept there, whose server may have been renamed or removed since.
async fn kept_in(destination: &BackupDestination, folder: &[String]) -> laravel::Result<Vec<Vec<String>>> {
    let servers: Vec<u64> = BackupPlan::query()
        .filter(BackupPlan::backup_destination_id.eq(destination.id))
        .pluck(BackupPlan::compute_node_id)
        .await?;
    let server_names: Vec<String> = ComputeNode::query()
        .filter(ComputeNode::id.is_in(servers))
        .pluck(ComputeNode::name)
        .await?;
    let backups = Backup::query()
        .filter(Backup::backup_destination_id.eq(destination.id))
        .get()
        .await?;
    let kept = backups
        .iter()
        .flat_map(|backup| &backup.files.0)
        .filter_map(|file| file.path.split('/').next().map(str::to_owned));

    Ok([SELF_BACKUP_FOLDER.to_owned()]
        .into_iter()
        .chain(server_names.iter().map(|name| file_name(name)))
        .chain(kept)
        .filter(|name| !name.is_empty())
        .map(|name| lowercase([folder, &[name]].concat().iter()))
        .collect())
}

impl BackupFolders {
    /// Whether a path is one of them, or inside one.
    pub fn hold(&self, path: &StoragePath) -> bool {
        let names = lowercase(path.names().iter());

        self.0.iter().any(|folder| names.starts_with(folder))
    }

    /// Whether one of them is inside this folder.
    pub fn are_below(&self, path: &StoragePath) -> bool {
        let names = lowercase(path.names().iter());

        self.0
            .iter()
            .any(|folder| folder.len() > names.len() && folder.starts_with(&names))
    }
}

fn lowercase<'a>(names: impl Iterator<Item = &'a String>) -> Vec<String> {
    names.map(|name| name.to_lowercase()).collect()
}
